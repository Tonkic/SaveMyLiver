import os
import subprocess
import sys

from savemyliver.execution.window_lease import WindowLease


def child_claim(directory, window):
    # Use the existing public entry and skip Python's normal cleanup on success.
    code = (
        "import os, sys; from pathlib import Path; from savemyliver.execution.window_lease import WindowLease; "
        "lease = WindowLease(Path(sys.argv[1]), sys.argv[2]); lease.__enter__(); os._exit(0)"
    )
    return subprocess.run(
        [sys.executable, "-c", code, os.fspath(directory), window],
        capture_output=True, timeout=10, check=False,
    )


def test_window_ownership_is_exclusive_across_processes(tmp_path):
    with WindowLease(tmp_path, "game-window"):
        blocked = child_claim(tmp_path, "game-window")
        assert blocked.returncode != 0 and b"active input owner" in blocked.stderr
        independent = child_claim(tmp_path, "another-window")
        assert independent.returncode == 0, independent.stderr
    acquired = child_claim(tmp_path, "game-window")
    assert acquired.returncode == 0, acquired.stderr
    # The child never called __exit__; the OS still released the lock on exit.
    with WindowLease(tmp_path, "game-window"):
        pass
