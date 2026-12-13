import hashlib
import json
import os
import time
from pathlib import Path

import pytest
from PIL import Image

from savemyliver.knowledge.evidence import EvidenceStore, atomic_write, json_bytes


def observation(root, name="before", fmt="PNG", color=(10, 20, 30), size=(8, 6), backend="sra"):
    directory = root / "runs" / ("onedragon" if backend == "onedragon" else "observations") / name
    directory.mkdir(parents=True, exist_ok=True)
    image = directory / "screen.data"  # Trust decoded format, not extension.
    Image.new("RGB", size, color).save(image, format=fmt)
    record = {"captured_at": time.time(), "simulation": True}
    if backend == "sra":
        record.update(source="sra", images=[{"path": str(image), "size": list(size)}],
                      window_identity_verified=False)
    else:
        record.update(backend="onedragon", screenshot=str(image), analysis={"screens": []},
                      window={"win_title": "test"}, session_id=2)
    path = directory / "observation.json"
    atomic_write(path, json_bytes(record))
    return path, image


@pytest.mark.parametrize("fmt,suffix", [("PNG", ".png"), ("JPEG", ".jpg")])
def test_original_bytes_history_and_inspection(tmp_path, fmt, suffix):
    source, image = observation(tmp_path, fmt=fmt)
    store = EvidenceStore(tmp_path)
    frame = store.import_observation(source, "run1")[0]
    record, _, copied = store.frame(frame["ref"])
    assert copied.suffix == suffix
    assert copied.read_bytes() == image.read_bytes()
    assert record["sha256"] == hashlib.sha256(image.read_bytes()).hexdigest()
    assert record["context"]["event_id"] is None
    assert record["window_identity_verified"] is False
    assert record["captured_at_utc"].endswith("+00:00")
    assert store.history("run1")["records"][0]["sequence"] == 1
    assert store.inspect(frame["ref"])["derived"] is False
    crop = store.inspect(frame["ref"], [1, 1, 4, 3])
    with Image.open(crop["path"]) as picture:
        assert picture.size == (3, 2)
    assert store.pixels(frame["ref"], [0, 0, 1, 1])["size"] == [1, 1]
    assert source.exists() and image.exists()


def test_comparison_and_step_do_not_assert_success(tmp_path):
    store = EvidenceStore(tmp_path)
    first = store.import_observation(observation(tmp_path)[0], "run1")[0]
    second = store.import_observation(observation(tmp_path, "after", color=(20, 40, 60))[0],
                                      "run1")[0]
    delta = store.compare(first["ref"], second["ref"])
    assert delta["mean_absolute_rgb"] == [10, 20, 30]
    assert delta["goal_status"] == "not_evaluated"
    assert store.pixels(first["ref"], [0, 0, 1, 1])["pixels"] == [(10, 20, 30)]
    step = store.start_step("run1", first["ref"], "key_tap", {"key": "d"})
    assert step["expected_status"] == "not_provided"
    result = store.update_step("run1", step["step_id"], after=second["ref"], status="observed")
    assert result["goal_status"] == "not_evaluated"
    assert [r["sequence"] for r in store.history("run1")["records"]] == [1, 2, 3]
    assert store.cleanup_preview()["delete_enabled"] is False


@pytest.mark.parametrize("bad", ["../escape", "con", "a/b", "A", "x:y", "a\\b"])
def test_bad_run_ids_rejected(tmp_path, bad):
    with pytest.raises(ValueError):
        EvidenceStore(tmp_path).import_observation(observation(tmp_path)[0], bad)


def test_invalid_images_paths_roi_limits_and_hash(tmp_path, monkeypatch):
    store = EvidenceStore(tmp_path)
    source, image = observation(tmp_path, size=(80, 80))
    frame = store.import_observation(source, "run1")[0]
    with pytest.raises(ValueError, match="ROI"):
        store.inspect(frame["ref"], [-1, 0, 1, 1])
    with pytest.raises(ValueError, match="pixel output"):
        store.pixels(frame["ref"])
    with pytest.raises(ValueError, match="capacity"):
        EvidenceStore(tmp_path, 1).import_observation(source)
    other = store.import_observation(observation(tmp_path, "small")[0])[0]
    with pytest.raises(ValueError, match="same dimensions"):
        store.compare(frame["ref"], other["ref"])
    with pytest.raises(ValueError, match="inside runs"):
        store.import_observation(tmp_path / "outside.json")
    record = json.loads(source.read_text())
    record["images"][0]["path"] = str(tmp_path / "elsewhere.png")
    atomic_write(source, json_bytes(record))
    with pytest.raises(ValueError, match="outside"):
        store.import_observation(source)
    _, _, copy = store.frame(frame["ref"])
    copy.write_bytes(b"changed")
    with pytest.raises(ValueError, match="hash"):
        store.frame(frame["ref"])
    source, image = observation(tmp_path, "corrupt")
    image.write_bytes(b"not an image")
    with pytest.raises(OSError):
        store.import_observation(source)
    source, image = observation(tmp_path, "gif", fmt="GIF")
    with pytest.raises(ValueError, match="PNG/JPEG"):
        store.import_observation(source)
    source, _ = observation(tmp_path, "large")
    monkeypatch.setattr("savemyliver.knowledge.evidence.MAX_PIXELS", 2)
    with pytest.raises(ValueError, match="pixel limit"):
        store.import_observation(source)


def test_atomic_failure_preserves_old_record(tmp_path, monkeypatch):
    path = tmp_path / "record.json"
    atomic_write(path, b"old")
    def fail(*_):
        raise OSError("disk fault")
    monkeypatch.setattr("savemyliver.knowledge.evidence.os.replace", fail)
    with pytest.raises(OSError):
        atomic_write(path, b"new")
    assert path.read_bytes() == b"old"
    assert list(tmp_path.iterdir()) == [path]


@pytest.mark.parametrize("cleanup_fails", [False, True])
def test_failed_frame_metadata_cleans_or_reports_uncommitted_image(
    tmp_path, monkeypatch, cleanup_fails,
):
    store = EvidenceStore(tmp_path)
    source, image = observation(tmp_path)
    published = store.import_observation(source, "published")[0]
    _, _, old_image = store.frame(published["ref"])
    old_bytes = old_image.read_bytes()
    original_unlink = Path.unlink
    def fail_metadata(path, raw):
        if path.suffix == ".json" and path.parent.name == "frames":
            raise OSError("metadata fault")
        atomic_write(path, raw)
    def fail_cleanup(path, *args, **kwargs):
        if cleanup_fails and path.parent.name == "frames" and path.suffix == ".png":
            raise OSError("cleanup fault")
        return original_unlink(path, *args, **kwargs)
    monkeypatch.setattr("savemyliver.knowledge.evidence.atomic_write", fail_metadata)
    monkeypatch.setattr(Path, "unlink", fail_cleanup)
    with pytest.raises(OSError, match="metadata fault") as error:
        store.import_observation(source, "failed")
    preview = store.cleanup_preview()
    assert len(preview["incomplete_files"]) == int(cleanup_fails)
    assert "failed" in preview["unreferenced_runs"]
    if cleanup_fails:
        assert "incomplete image retained" in " ".join(error.value.__notes__)
        assert Path(preview["incomplete_files"][0]).read_bytes() == image.read_bytes()
    assert store.history("failed")["records"] == []
    assert old_image.read_bytes() == old_bytes
    assert store.frame(published["ref"])[0] == published
    assert source.exists() and image.exists()


def test_history_index_observes_external_changes_and_quota(tmp_path):
    store = EvidenceStore(tmp_path)
    frame = store.import_observation(observation(tmp_path)[0], 'run1')[0]
    meta = store.path('run1', frame['image']).with_suffix('.json')
    result = store.history(limit=1)
    result['records'][0]['kind'] = 'caller mutation'
    assert store.history()['records'][0]['kind'] == 'frame'
    before = meta.stat()
    meta.write_bytes(meta.read_bytes().replace(b'"sra"', b'"alt"'))
    os.utime(meta, ns=(before.st_atime_ns, before.st_mtime_ns))
    assert store.history()['records'][0]['backend'] == 'alt'
    meta.write_bytes(b'{')
    with pytest.raises(json.JSONDecodeError):
        store.history()
    meta.unlink()
    assert store.history()['total'] == 0
    initial = store.stats()
    store.capacity = initial['bytes'] + 1
    (store.root / 'run1' / 'extra').write_bytes(b'xx')
    assert store.stats()['over_capacity']
    with pytest.raises(ValueError, match='capacity'):
        store._reserve(1)
