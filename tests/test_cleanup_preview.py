"""A cleanup preview must not classify runs when its inputs cannot be trusted."""

import pytest

from savemyliver.knowledge.evidence import EvidenceStore


@pytest.mark.parametrize(
    ("relative", "raw", "error"),
    [
        ("data/event_memory/hsr/demo/digest/memory.json", b"{", "Expecting"),
        ("runs/evidence/run1/frames/frame1.json", b'{"schema_version":2}', "unsupported evidence schema"),
    ],
)
def test_cleanup_preview_rejects_unreadable_records(tmp_path, relative, raw, error):
    record = tmp_path / relative
    record.parent.mkdir(parents=True)
    record.write_bytes(raw)

    with pytest.raises(ValueError, match=error):
        EvidenceStore(tmp_path).cleanup_preview()

    assert record.read_bytes() == raw


def test_pack_reference_protects_historical_directory(tmp_path):
    (tmp_path / "runs/evidence/artwork").mkdir(parents=True)
    references = tmp_path / "event_packs/zzz/example/references"
    references.mkdir(parents=True)
    (references / "evidence.md").write_text("`runs/evidence/artwork/date/`", encoding="utf-8")
    result = EvidenceStore(tmp_path).cleanup_preview()
    assert result["protected_runs"] == ["artwork"]
    assert result["unreferenced_runs"] == []
