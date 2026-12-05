# 执行控制（Execution）

要让两个 SaveMyLiver 进程不同时操作同一窗口，用 [`WindowLease`](window_lease.py) 并通过 `window_lock_dir(root)` 统一指向 `<root>/runs/locks`；另建目录或换一个窗口标识会得到不同的锁。

```python
from savemyliver.execution.window_lease import WindowLease, window_lock_dir

with WindowLease(window_lock_dir(root), window_id):
    ...
```

进程崩溃时由操作系统自动释放文件锁，但该机制只约束同样遵守约定的客户端，不能阻止用户本人或外部程序操作窗口。
