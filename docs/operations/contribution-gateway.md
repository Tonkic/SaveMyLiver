# Run a private contribution quarantine

The gateway accepts a raw ZIP and applies offline validation. It never extracts a submitted archive into an installed event-pack location, imports its Python, treats it as verified, or publishes a release. Do not point the quarantine directory at the source checkout or at a runtime's activity directory.

Run behind a maintained TLS reverse proxy in production, with its own restricted OS service account, a private data volume, proxy header/body deadlines and OS disk/process limits:

```sh
python -m savemyliver.contributions.gateway --root /srv/private/savemyliver-quarantine --host 127.0.0.1 --port 8780
```

Clients must use the HTTPS URL for any nonlocal connection. Do not log Authorization, idempotency keys, request bodies, or review text at the proxy. The service does not trust `X-Forwarded-For`; when a reverse proxy is used, all traffic from that proxy shares the gateway's IP budget, so also set appropriate client-side rate and upload concurrency limits at the trusted proxy. Proxy request buffering, if enabled, needs its own disk quota. Do not run multiple gateway processes on the same quarantine; a service instance lock prevents that. The maintainer CLI may review records concurrently using the record lock.

- `POST /v1/submissions` accepts raw `application/zip`, Content-Length (at most 100,000,000 bytes), a 43-character URL-safe bearer token produced from 32 random bytes, and a 16–128 character `Idempotency-Key` from `[A-Za-z0-9_.~-]`. No chunked or content-encoded upload. A retry uses the same token and key. Success returns `submission_id`, the current `status`, and `duplicate`; reviewed submissions can also include the public fields described below.
- `GET /v1/submissions/<submission_id>` requires the same bearer. Wrong-token and unknown IDs both return 404. Public status contains no archive path, credentials, or validator details. Optional `reviewed_at_ms` and `review_reason_code` describe a decision. `review_reason` is a fixed public explanation selected by status and code, never free text from the record.
- Only SHA-256 hashes of the high-entropy bearer and the idempotency identifier are stored. Do not display, persist, or share the original bearer outside the submitting client's private storage.
- The gateway stages uploads under `incoming/`, atomically promotes validated bytes to `archives/`, and commits an atomic record in `records/`. Interrupted orphan writes are cleaned at startup. Bounds apply to concurrent connections, per-IP request rates, total disk reservations, stored records, inactivity and upload duration. The default data quota is 2 GB; manage retention outside the gateway under controlled maintenance and restart it after manual maintenance.
- This command is a deployable local service, not a hosted endpoint. No release, public URL, or automated production deployment is implied.

HTTP 网关与邮件接收使用不同的隔离根。首次启动请指定专用空目录；网关会创建 `http-quarantine` 标记。
旧 HTTP 根仅在三个子目录齐全、HTTP 记录和归档一一匹配、没有遗留暂存文件时自动登记。无法识别时先备份并人工检查，不会自动清理旧根。
邮件隔离根、混合目录或无法识别的布局会被拒绝。不要通过删除标记让两个服务共用目录。

To inspect a queue without starting the service or changing records, run
`python -m savemyliver.contributions.queue_health --root /srv/private/savemyliver-quarantine --channel http`.
Use `--channel mail` for the mail quarantine. If the service uses non-default quota or record limits, pass
`--quota-bytes` and `--max-records`. The output contains aggregate counts, the age of the oldest pending item,
and estimated space after reserving metadata for another upload. It does not account for uploads currently
in flight or verify archive contents. Exit code 0 means the snapshot is consistent; 1 means it changed or
has missing/mismatched files; 2 means it could not be read. No identifying data is emitted or repairs performed.

HTTP diagnostics use the gateway's read-only layout checks for marked and unmarked roots. A valid marked root with
`records` and `archives` but no `incoming` reports `layout_warning: incoming_missing_recreated_on_startup`.
If the records and archives are otherwise consistent, the command still exits 0. It does not create that directory;
the gateway creates it on startup. A legacy unmarked root missing required directories is still refused.

Historical HTTP `published` receipts count as published even if the `metadata` field is absent, provided the receipt
and its matching archive are valid. A present but invalid `metadata` field still fails validation. This compatibility
rule applies only to HTTP diagnostics; it does not change the receipt, the review process, or the mail queue.
