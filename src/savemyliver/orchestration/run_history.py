"""Persist completed run summaries separately from event eligibility."""


class RunHistory:
    def __init__(self, db):
        self.db = db
        db.execute("""
            CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY, event_id TEXT NOT NULL, digest TEXT NOT NULL,
                mode TEXT NOT NULL, success INTEGER NOT NULL, trace_path TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )
        """)

    def record_run(self, result: dict):
        with self.db:
            self.db.execute(
                "INSERT INTO runs (id,event_id,digest,mode,success,trace_path,created_at) "
                "VALUES(?,?,?,?,?,?,CURRENT_TIMESTAMP)",
                (result["run_id"], result["event_id"], result["digest"], result["mode"],
                 int(result["success"]), result["trace_path"]),
            )

    def history(self, event_id: str):
        return [dict(row) for row in self.db.execute(
            "SELECT * FROM runs WHERE event_id=? ORDER BY created_at,id", (event_id,)
        )]
