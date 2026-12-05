"""Shared, transport-independent live dispatch gates for OKWW."""


def require_no_safety_stop(root):
    marker = root / "runs/services/okww/safety-stop.json"
    try:
        marker.lstat()
    except FileNotFoundError:
        return
    raise RuntimeError(
        f"OKWW safety stop is active: {marker}. No run_task will be dispatched. "
        "Preserve the warning and resolve the incident manually; do not auto-retry."
    )


def require_okww_package(root, *, working_dir=None):
    _ = (root, working_dir)
