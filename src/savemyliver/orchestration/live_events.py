"""Run a prepared event under a verified channel lease, including alias handoff."""

import asyncio
import contextlib
from typing import Any

from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.knowledge.preview import frame_to_pil
from savemyliver.orchestration.graph_runner import run_event_graph
from savemyliver.orchestration.task_status import TaskRun


class TaskStopped(RuntimeError):
    """A per-run stop request was observed without invalidating other game runs."""

    def __init__(self, *, release_failed: bool = False):
        super().__init__("run stopped; verify the game again before issuing input")
        self.release_failed = release_failed


async def run_live(root, manifest, plan, resolved_target, *, start_node, max_steps,
                   session, epoch, capture, dispatch, check_idle, read_epoch,
                   task: TaskRun | None = None, release_input=None):
    event_id = manifest.id
    session.check_stop(epoch)
    generation = session.invalidate()
    lease_window_id = f"yomori:{resolved_target}"

    lock_dir = window_lock_dir(root)
    run_state: dict[str, Any] = {
        "size": None,
        "win_id": None,
        "target": resolved_target,
        "lease_win_id": lease_window_id,
    }
    expected_res = tuple(manifest.compatibility.resolution)
    input_attempted = False
    requested_stop = False

    def _step(step: str) -> None:
        _check_stop()
        if task is not None:
            # UI telemetry should not change the engine's input authorization or outcome.
            with contextlib.suppress(OSError):
                task.update("running", step=step)

    def _check_stop() -> None:
        nonlocal requested_stop
        session.check_stop(epoch)
        # The watcher accelerates cancellation while asleep or in flight. It
        # is not the permission gate: a marker can arrive between watch ticks.
        if requested_stop or (task is not None and task.stop_requested()):
            requested_stop = True
            raise TaskStopped()

    def _admit_input() -> None:
        nonlocal input_attempted
        # Runs in the transport worker, after any executor queueing. Only input
        # admitted here counts as in flight; refused commands need no release.
        _check_stop()
        input_attempted = True

    async def _release_scoped_input() -> bool:
        if not input_attempted or release_input is None:
            return True
        # No broad stop: target was checked against the canonical window lease before dispatch.
        # Release while still holding the lease, after any shielded in-flight input drained.
        cleanup = asyncio.create_task(release_input(run_state["target"]))
        while not cleanup.done():
            try:
                await asyncio.shield(cleanup)
            except asyncio.CancelledError:
                continue
            except Exception:
                return False
        try:
            return cleanup.result().get("stopped") is True
        except (Exception, asyncio.CancelledError):
            return False

    with contextlib.ExitStack() as lease_stack:
        lease_stack.enter_context(WindowLease(lock_dir, lease_window_id))
        # Check Yomori's daily queue AFTER acquiring the WindowLease so a conditional queue start
        # cannot race between the idle check and lease acquisition.
        await check_idle("event_run")
        queue_epoch = read_epoch()
        _check_stop()
        _step("Verify the game window")

        async def _capture_full():
            nonlocal queue_epoch
            _check_stop()
            img_obj, png_bytes, src, _, cur_size, cur_win_id = await capture(
                run_state["target"], None,
            )
            if run_state["size"] is None:
                if cur_win_id != run_state["lease_win_id"]:
                    # Status query did not resolve the canonical window/channel ID before locking
                    # (e.g., alias fallback). Release the alias lease, acquire the canonical lease
                    # BEFORE any input can be dispatched, re-check Yomori queue status inside the
                    # canonical lease, and capture a fresh frame inside it.
                    lease_stack.close()
                    lease_stack.enter_context(WindowLease(lock_dir, cur_win_id))
                    run_state["lease_win_id"] = cur_win_id
                    await check_idle("event_run")
                    queue_epoch = read_epoch()
                    _check_stop()
                    if src.get("channel_id"):
                        run_state["target"] = str(src["channel_id"])
                    img_obj, png_bytes, src, _, cur_size, cur_win_id = await capture(
                        run_state["target"], None,
                    )
                    if cur_win_id != run_state["lease_win_id"]:
                        raise RuntimeError(
                            f"canonical window identity unstable during lease acquisition "
                            f"({run_state['lease_win_id']} -> {cur_win_id})"
                        )
                if manifest.status != "draft" and cur_size != expected_res:
                    raise RuntimeError(
                        f"target resolution {cur_size} does not match manifest compatibility {expected_res}"
                    )
                run_state["size"] = cur_size
                run_state["win_id"] = cur_win_id
                run_state["binding"] = src.get("binding_digest")
                if src.get("channel_id"):
                    run_state["target"] = str(src["channel_id"])
            else:
                if cur_size != run_state["size"] or cur_win_id != run_state["win_id"]:
                    raise RuntimeError(
                        f"target window identity or resolution changed mid-run "
                        f"({run_state['win_id']} {run_state['size']} -> {cur_win_id} {cur_size})"
                    )
                if run_state["binding"] != src.get("binding_digest"):
                    raise RuntimeError("target window or connection changed mid-run")
            _check_stop()
            return frame_to_pil(img_obj), png_bytes

        async def _act_fast(act: str, **kwargs):
            if run_state["size"] is None or run_state["win_id"] != run_state["lease_win_id"]:
                raise RuntimeError("cannot dispatch action without a verified canonical window lease")
            nonlocal generation
            _check_stop()
            if task is not None:
                kwargs["before_input"] = _admit_input
            else:
                _admit_input()
            result = await dispatch(
                run_state["target"], run_state["size"], act, **kwargs,
            )
            _check_stop()
            generation = session.generation
            return result

        async def _run_graph():
            return await run_event_graph(
                root,
                event_id,
                _capture_full,
                _act_fast,
                start_node=start_node,
                max_steps=max_steps,
                plan=plan,
                max_actions=manifest.limits.max_actions,
                timeout_seconds=float(manifest.limits.timeout_seconds),
                on_step=_step if task is not None else None,
            )

        if task is None:
            result, final_img, final_png = await _run_graph()
        else:
            graph_task = asyncio.create_task(_run_graph())

            async def _watch_stop() -> None:
                nonlocal requested_stop
                while not graph_task.done():
                    if session.stop_epoch != epoch:
                        graph_task.cancel()
                        return
                    if task.stop_requested():
                        requested_stop = True
                        with contextlib.suppress(OSError):
                            task.update("stopping", reason="Waiting for in-flight input to finish.")
                        graph_task.cancel()
                        return
                    await asyncio.sleep(0.1)

            watcher = asyncio.create_task(_watch_stop())
            try:
                result, final_img, final_png = await graph_task
                _check_stop()
            except (asyncio.CancelledError, TaskStopped):
                if requested_stop:
                    with contextlib.suppress(OSError):
                        task.update("stopping", reason="Releasing game input.")
                # FrameSession.dispatch shields the local HTTP input call and drains it on
                # cancellation. No other window is stopped, and no input gets retried.
                released = await _release_scoped_input()
                if requested_stop:
                    raise TaskStopped(release_failed=not released) from None
                session.check_stop(epoch)
                raise
            finally:
                watcher.cancel()
                with contextlib.suppress(asyncio.CancelledError):
                    await watcher

    final_target = run_state["target"]
    final_win_id = run_state["win_id"] or lease_window_id
    session.check_stop(epoch)
    return result, final_img, final_png, final_target, final_win_id, generation, queue_epoch, run_state.get("binding")
