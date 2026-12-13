"""Run a prepared event under a verified channel lease, including alias handoff."""

import contextlib
from typing import Any

from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.knowledge.preview import frame_to_pil
from savemyliver.orchestration.graph_runner import run_event_graph


async def run_live(root, manifest, plan, resolved_target, *, start_node, max_steps,
                   session, epoch, capture, dispatch, check_idle, read_epoch):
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

    with contextlib.ExitStack() as lease_stack:
        lease_stack.enter_context(WindowLease(lock_dir, lease_window_id))
        # Check Yomori's daily queue AFTER acquiring the WindowLease so daily_tasks(start)
        # cannot race between the idle check and lease acquisition.
        await check_idle("event_run")
        queue_epoch = read_epoch()

        async def _capture_full():
            nonlocal queue_epoch
            session.check_stop(epoch)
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
                if src.get("channel_id"):
                    run_state["target"] = str(src["channel_id"])
            else:
                if cur_size != run_state["size"] or cur_win_id != run_state["win_id"]:
                    raise RuntimeError(
                        f"target window identity or resolution changed mid-run "
                        f"({run_state['win_id']} {run_state['size']} -> {cur_win_id} {cur_size})"
                    )
            return frame_to_pil(img_obj), png_bytes

        async def _act_fast(act: str, **kwargs):
            if run_state["size"] is None or run_state["win_id"] != run_state["lease_win_id"]:
                raise RuntimeError("cannot dispatch action without a verified canonical window lease")
            nonlocal generation
            session.check_stop(epoch)
            result = await dispatch(
                run_state["target"], run_state["size"], act, **kwargs,
            )
            session.check_stop(epoch)
            generation = session.generation
            return result

        result, final_img, final_png = await run_event_graph(
            root,
            event_id,
            _capture_full,
            _act_fast,
            start_node=start_node,
            max_steps=max_steps,
            plan=plan,
            max_actions=manifest.limits.max_actions,
            timeout_seconds=float(manifest.limits.timeout_seconds),
        )

    final_target = run_state["target"]
    final_win_id = run_state["win_id"] or lease_window_id
    session.check_stop(epoch)
    return result, final_img, final_png, final_target, final_win_id, generation, queue_epoch
