"""Run a supervised OKWW task using one Yomori game window (read-only by default)."""
from __future__ import annotations

import argparse
import json
import os
import sys
import threading
import time
from pathlib import Path
from statistics import median, quantiles
from types import SimpleNamespace
from uuid import uuid4

if __name__ == '__main__':
    # Set before NumPy is imported. Keep explicit operator settings and never
    # change the parent panel or the native OKWW installation.
    os.environ.setdefault('OPENBLAS_NUM_THREADS', '1')
    # The bundled Python runs isolated from host PYTHONPATH and user site-packages.
    _root = Path(__file__).resolve().parent.parent
    _modules = (_root.parent / 'runtime/Lib/site-packages' if _root.name == 'okww-tools'
                else _root / 'src')
    sys.path.insert(0, str(_root / 'tools'))
    # Resolve our package without putting another Python ABI's site-packages on sys.path.
    from importlib.util import module_from_spec, spec_from_file_location

    _spec = spec_from_file_location('savemyliver', _modules / 'savemyliver/__init__.py')
    _package = module_from_spec(_spec)
    sys.modules['savemyliver'] = _package
    _spec.loader.exec_module(_package)

from okww_runtime import (
    ENGINE,
    ROOT,
    compact_run_artifacts,
    configure_runtime_screenshots,
    install_headless_dualpc_hooks,
    install_shared_cache_hook,
    preload_feature_set,
    register_daily,
    run_daily,
    run_garden,
    shutdown_runtime,
)
from okww_safety import require_no_safety_stop

from savemyliver.backends.okww.yomori import YomoriOkwwControl, YomoriOkwwDevice
from savemyliver.backends.yomori.observe import DEFAULT_YOMORI_MCP_URL, call_mcp, extract_structured
from savemyliver.execution.window_lease import WindowLease

TASK_TIMEOUTS = {'guide': 90, 'daily': 1800, 'daily-claim': 150, 'garden': 3600, 'garden-resume': 1800}


def require_run_active(directory, stop_file, deadline):
    require_no_safety_stop(ROOT)
    if os.environ.get('SAVEMYLIVER_OKWW_HOME'):
        require_no_safety_stop(Path(os.environ['SAVEMYLIVER_OKWW_HOME']))
    if time.monotonic() >= deadline or (directory / 'STOP').exists() or (stop_file and stop_file.exists()):
        raise RuntimeError('STOP requested or OKWW run exceeded its deadline')


def require_ready_channel(channel_id, url, *, execute):
    status = extract_structured(call_mcp('yomori_status', {'channel': channel_id, 'log_lines': 0}, url=url))
    channels = status.get('channels') or []
    if (len(channels) != 1 or channels[0].get('id') != channel_id or not channels[0].get('mcpReady')
            or (channels[0].get('width'), channels[0].get('height')) != YomoriOkwwControl.expected_size
            or (status.get('queue') or {}).get('isRunning') is not False):
        raise RuntimeError('Exact 1920×1080 Yomori channel must be ready and the Yomori queue idle')
    if channels[0].get('clientMode') != 'direct_gpu':
        raise RuntimeError('OKWW requires a direct_gpu channel; no RDP frame fallback')
    if execute and status.get('controlAllowed') is not True:
        raise RuntimeError('The configured Yomori controller does not allow input')
    return status


def run_guide_check(task, device, checkpoint, report, *, execute):
    """Verify a reversible open/close pair through OKWW, never through local input."""
    report['phase'] = 'verify_world'
    task.next_frame()
    preload_feature_set(task)
    task.next_frame()  # Keep the scene witness fresh after the first template load.
    world = bool(task.in_team_and_world() and not task.book_is_open())
    report['active_team_world'] = world
    checkpoint('before')
    if not execute:
        report['outcome'] = 'observation_only'
        return
    if not world:
        raise RuntimeError('Guide test requires the open world and an active party; no input sent')
    device.permit()
    device.armed = True
    try:
        report['phase'] = 'guide_open'
        if not task.send_key('f2', down_time=0.09):
            raise RuntimeError('OKWW did not dispatch F2; no further input sent')
        task.next_frame()
        if not task.wait_until(task.book_is_open, time_out=7, raise_if_not_found=False):
            raise RuntimeError('Guide did not become visible; no further input sent')
        checkpoint('guide-open')
        report['guide_opened'] = True
        report['phase'] = 'guide_close'
        if not task.send_key('esc', down_time=0.09):
            raise RuntimeError('OKWW did not dispatch Esc; no further input sent')
        task.next_frame()
        if not task.wait_until(task.in_team_and_world, time_out=7, raise_if_not_found=False):
            raise RuntimeError('Could not confirm return to the open world; no further input sent')
        checkpoint('guide-closed')
        report.update(guide_closed=True, outcome='control_verified')
    finally:
        device.armed = False


def run_daily_claim(task, device, checkpoint, report, *, execute):
    """Resume only OKWW's activity collection after a completed farming run."""
    report['phase'] = 'verify_world'
    task.next_frame()
    preload_feature_set(task)
    task.next_frame()
    report['active_team_world'] = bool(task.in_team_and_world() and not task.book_is_open())
    checkpoint('before')
    if not execute:
        report['outcome'] = 'observation_only'
        return
    if not report['active_team_world']:
        raise RuntimeError('Activity collection requires the open world; no inputs sent')
    original = task.config
    device.permit()
    try:
        task.config = {**dict(original), 'Use Stamina Cubes for Daily': False}
        device.armed = True
        report['phase'] = 'check_stamina'
        task.openF2Book('gray_book_boss')
        task.next_frame()
        if not task.book_is_open():
            raise RuntimeError('Guide not confirmed; no claim attempted')
        current, backup, _ = task.get_stamina()
        report.update(stamina=current, backup_stamina=backup)
        checkpoint('stamina')
        report['phase'] = 'claim_activity'
        task.open_daily()
        task.next_frame()
        if not task.book_is_open():
            raise RuntimeError('Activity guide not confirmed; no claim attempted')
        checkpoint('activity-before')
        task.claim_daily()
        report['phase'] = 'verify_activity'
        task.open_daily()
        task.next_frame()
        if not task.book_is_open():
            raise RuntimeError('Activity guide not confirmed after claim')
        points = task.get_total_daily_points()
        checkpoint('daily-verification')
        report.update(daily_points=points, rewards_require_visual_review=True,
                      outcome='reward_review_required' if points >= 100 else 'unconfirmed')
    finally:
        device.armed = False
        task.config = original


def run_garden_without_purchases(task, device, checkpoint, report, *, execute, resume=False):
    if resume:
        from okww.garden_resume import finish_one_round, resume_blessing

        task.next_frame()
        preload_feature_set(task)
        if not execute:
            return resume_blessing(task, device, checkpoint, report, execute=False)
    if not execute:
        return run_garden(task, device, checkpoint, report, execute=False)

    from dualpc import garden, garden_shop

    native_blessing = garden.use_garden_blessing
    report['garden_blessing_opens'] = 0

    def check_blessing(owner, already_open=False):
        if owner is not task:
            raise RuntimeError('Unexpected Garden blessing owner')
        if already_open:
            return native_blessing(owner, already_open=True)
        # beta.175 resets this map each round and increments it before opening.
        # A missing OCR result is not a confirmed use and must not trigger spam.
        attempts = owner._garden_skill_attempts
        if attempts and attempts.get(garden.garden_turn(owner), 0):
            return False
        opened = native_blessing(owner)
        if opened:
            report['garden_blessing_opens'] += 1
        return opened

    # beta.175 imports run_shop inside its remote feature selector. The worker
    # has one task and no triggers. Cover the bound entry point as well.
    def close_shop(owner):
        if owner is not task:
            raise RuntimeError('Unexpected Garden shop owner')
        owner.next_frame()
        close = owner.find_one('garden_shop_close', threshold=0.85)
        if not close:
            raise RuntimeError('Garden shop close not confirmed; no purchase attempted')
        owner.click(close, after_sleep=0.5)
        owner.log_info('Garden: skipped shop without purchases')

    original = garden_shop.run_shop
    if type(task).run_garden_shop is not original or 'run_garden_shop' in vars(task):
        raise RuntimeError('Unexpected OKWW Garden shop hook')
    report['garden_purchases_disabled'] = True
    task.run_garden_shop = lambda: close_shop(task)
    try:
        garden_shop.run_shop = close_shop
        garden.use_garden_blessing = check_blessing
        if resume:
            resume_blessing(task, device, checkpoint, report, execute=True)
            return finish_one_round(task, device, checkpoint, report)
        return run_garden(task, device, checkpoint, report, execute=True)
    finally:
        garden.use_garden_blessing = native_blessing
        garden_shop.run_shop = original
        del task.run_garden_shop


def connect_daily(task, device, report):
    """Only the already authenticated game title screen, never an account or consent dialog."""
    previous = None
    for _ in range(2):
        device.permit()
        task.next_frame()
        if task.in_team_and_world():
            return
        boxes = task.ocr(.32, .65, .68, .99, threshold=.8)
        matches = [b for b in boxes if ''.join(b.name.split()) in ('点击连接', '點擊連接')]
        if len(matches) != 1:
            raise RuntimeError('Daily connect prompt not confirmed; no input sent')
        box = matches[0]
        point = box.x + box.width / 2, box.y + box.height / 2
        if not (.42 <= point[0] / device.width <= .58 and .66 <= point[1] / device.height <= .98) or (
                previous and any(abs(a - b) > 6 for a, b in zip(previous, point, strict=True))):
            raise RuntimeError('Daily connect target moved or outside title area')
        previous = point
    device.permit()
    device.armed = True
    try:
        task.click(box)
        report['connect_clicked'] = True
        report['phase'] = 'wait_daily_world'
        deadline = time.monotonic() + 180
        while time.monotonic() < deadline:
            device.permit()
            task.next_frame()
            if task.in_team_and_world():
                return
            task.sleep(.5)
        raise RuntimeError('Daily connect timed out before team appeared; no repeat click')
    finally:
        device.armed = False


def sample_frames(device, count):
    """Measure the actual OKWW device, including the independent writable BGR copy."""
    if device.armed or device.attempts or not 2 <= count <= 100:
        raise RuntimeError('Frame sampling requires a read-only device and 2–100 samples')
    for _ in range(5):
        device.get_frame()
    samples = []
    began = time.perf_counter()
    for _ in range(count):
        start = time.perf_counter()
        device.get_frame()
        samples.append((time.perf_counter() - start) * 1000)
    elapsed = time.perf_counter() - began
    return {'frames': count, 'warmup': 5, 'fps': round(count / elapsed, 3),
            'p50_ms': round(median(samples), 3),
            'p95_ms': round(quantiles(samples, n=100, method='inclusive')[94], 3)}


def run(task_name, channel_id, *, url, engine, evidence_dir, execute=False, stop_file=None, frame_samples=0):
    if frame_samples and (execute or not 2 <= frame_samples <= 100):
        raise ValueError('Use 2–100 frame samples without --execute')
    engine = engine.resolve()
    if Path(sys.executable).resolve() != (engine / 'runtime/python.exe').resolve():
        raise RuntimeError('Use runtime/python.exe from the selected OKWW-DualPC installation')
    timeout = TASK_TIMEOUTS[task_name]
    deadline = time.monotonic() + timeout
    directory = evidence_dir.resolve() / f'{task_name}-{uuid4().hex}'
    directory.mkdir(parents=True)
    print(f'Evidence: {directory}', flush=True)
    original_directory, original_argv, original_sys_path = Path.cwd(), sys.argv, sys.path[:]
    report = {'backend': 'yomori_window', 'channel_id': channel_id, 'execute': execute,
              'phase': 'initialize_runtime', 'outcome': 'not_started'}
    device = None

    def permit():
        require_run_active(directory, stop_file, deadline)

    try:
        locks = Path(os.environ.get('SAVEMYLIVER_OKWW_HOME', ROOT)) / 'runs/locks'
        with (WindowLease(locks, 'yomori:' + channel_id.casefold()),
              YomoriOkwwControl(channel_id, permit, url=url, execute=execute) as control):
            permit()
            status = require_ready_channel(channel_id, url, execute=execute)
            report['frame_delivery'] = control.configure_frames(status)
            print(f"Frame delivery: {report['frame_delivery']}", flush=True)
            sys.path[:0] = [str(engine / 'vendor/ok-script'), str(engine)]
            sys.argv = [str(engine / 'main_dualpc.py'), '--headless']
            os.chdir(engine)
            install_shared_cache_hook(engine / 'cache')
            recovery = install_headless_dualpc_hooks(engine)
            from config import config
            from ok import OK

            settings = {k: v for k, v in config.items() if k not in {
                'windows', 'adb', 'browser', 'gui', 'blur_area', 'git_update', 'update_pyappify',
            }}
            settings.update(use_gui=False, use_overlay=False, locale='zh_CN', allow_unicode_install_path=True,
                            config_folder=str(directory / 'configs'), trigger_tasks=[], onetime_tasks=[],
                            custom_tasks=False, screenshots_folder=str(directory / '_ok_screenshots'),
                            log_file=str(directory / 'okww.log'), error_log_file=str(directory / 'errors.log'),
                            check_mutex=False, mcp={'enabled': False})
            settings['global_configs'] = [*settings.get('global_configs', ()), recovery]
            settings['supported_resolution'] = dict(settings['supported_resolution'], force_ratio=True)
            settings['template_matching'] = dict(settings['template_matching'],
                                                 coco_feature_json=str(engine / 'assets/coco_annotations.json'))
            runtime = OK(settings)
            try:
                configure_runtime_screenshots(runtime, keep_artifacts=False)
                ex = runtime.task_executor
                if not ex or ex.trigger_tasks or ex.method is not None or ex.interaction is not None:
                    raise RuntimeError('Unexpected existing device or trigger owner')
                device = YomoriOkwwDevice(control, permit, timeout=timeout)
                width, height = control.expected_size
                ex.device_manager.hwnd_window = SimpleNamespace(
                    hwnd=0, top_hwnd=0, pid=0, exists=True, visible=True, pos_valid=True,
                    exe_full_path='', frame_aspect_ratio=width / height, hwnd_title='鸣潮', title='鸣潮',
                    width=width, height=height, window_width=width, window_height=height, stop=lambda: None,
                )
                ex.device_manager.capture_method = ex.device_manager.interaction = device
                ex.device_manager.get_preferred_device = lambda: {'imei': 'pinned-yomori'} if device.connected() else None
                ex.paused = False
                ex.thread = threading.current_thread()
                daily = register_daily(runtime)
                if task_name in ('garden', 'garden-resume'):
                    from src.task.GardenTask import GardenTask

                    task = ex.get_task_by_class(GardenTask)
                else:
                    task = daily
                task._enabled = True
                ex.current_task = task
                if ex.interaction is not device or ex.method is not device:
                    raise RuntimeError('Executor bypassed the Yomori device')
                task.should_check_monthly_card = lambda: False

                def checkpoint(label):
                    permit()
                    from PIL import ImageDraw

                    image, _ = control.capture_image()
                    # Mask the account UID before the screenshot leaves the live adapter.
                    ImageDraw.Draw(image).rectangle((1610, 1039, 1919, 1079), fill='black')
                    image.save(directory / f'{label}.png')
                    report.setdefault('checkpoint_frames', {})[label] = control.frame_generation
                    print(f'Checkpoint: {label} (frame {control.frame_generation})', flush=True)

                if task_name in ('garden', 'garden-resume'):
                    run_garden_without_purchases(task, device, checkpoint, report, execute=execute,
                                                 resume=task_name == 'garden-resume')
                elif task_name == 'guide':
                    run_guide_check(task, device, checkpoint, report, execute=execute)
                elif task_name == 'daily-claim':
                    run_daily_claim(task, device, checkpoint, report, execute=execute)
                else:
                    if execute:
                        from okww.tacet_guard import guard_tacet
                        from src.task.TacetTask import TacetTask

                        guard_tacet(ex.get_task_by_class(TacetTask), checkpoint, report)
                    run_daily(task, device, checkpoint, report, execute=execute, skip_additional_tasks=True,
                              connect=connect_daily)
                if frame_samples:
                    report['phase'] = 'sample_frames'
                    report['frame_sample'] = sample_frames(device, frame_samples)
                if control.fault or device.fault:
                    raise RuntimeError(control.fault or device.fault)
            finally:
                report['capture_retries'] = control.capture_retries
                report['idle_lease_waits'] = control.idle_lease_waits
                active_error = sys.exc_info()[1]
                if device is not None:
                    device.armed = False
                try:
                    control.close()
                except Exception as cleanup:
                    report['lease_cleanup_error'] = str(cleanup) or type(cleanup).__name__
                    if active_error is None:
                        raise
                    active_error.add_note(f'Yomori lease release not confirmed: {cleanup}')
                finally:
                    shutdown_runtime(runtime)
    except Exception as exc:
        report.update(outcome='stopped', error=str(exc) or type(exc).__name__)
        raise
    finally:
        sys.argv, sys.path[:] = original_argv, original_sys_path
        os.chdir(original_directory)
        report['input_attempts'] = device.attempts if device is not None else 0
        report['artifact_cleanup'] = compact_run_artifacts(directory, outcome=report['outcome'], keep_artifacts=False)
        (directory / 'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
        print(json.dumps(report, ensure_ascii=False), flush=True)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('task', choices=TASK_TIMEOUTS)
    parser.add_argument('--channel-id', required=True, help='exact authorized Yomori channel ID')
    parser.add_argument('--url', default=DEFAULT_YOMORI_MCP_URL)
    parser.add_argument('--engine', type=Path, default=ENGINE)
    parser.add_argument('--evidence-dir', type=Path, default=ROOT / 'runs/services/yomori/okww')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--execute', action='store_true', help='enable input for this supervised run')
    mode.add_argument('--sample-frames', type=int,
                        help='measure 2–100 consecutive BGR reads after 5 warmups (without --execute)')
    parser.add_argument('--stop-file', type=Path, help='optional caller-owned file that requests a cooperative stop')
    args = parser.parse_args()
    if args.sample_frames is not None and not 2 <= args.sample_frames <= 100:
        parser.error('Use --sample-frames 2..100 without --execute')
    run(args.task, args.channel_id, url=args.url, engine=args.engine, evidence_dir=args.evidence_dir,
        frame_samples=args.sample_frames,
        execute=args.execute, stop_file=args.stop_file.resolve() if args.stop_file else None)


if __name__ == '__main__':
    main()
