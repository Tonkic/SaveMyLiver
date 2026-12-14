import hashlib
import io
import json
import runpy
from pathlib import Path

import pytest

tool = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/release/lanzou_release_poc.py"))
Asset, Remote, Publisher, ReleaseError, AuthorizationError = (
    tool[x] for x in ("Asset", "Remote", "Publisher", "ReleaseError", "ProviderAuthorizationError")
)
VERSION = "v0.1.0-preview.99"
FILENAME = f"SaveMyLiver-{VERSION}-offline-x64.zip"
PAGE = "https://savemyliver.lanzoul.com/i_fixture"


class FakeProvider:
    data = None
    uploads = 0
    bad_auth = False
    leaves_response_unknown = False
    duplicate = False
    page = PAGE

    def check_authorization(self):
        if self.bad_auth:
            raise AuthorizationError("opaque-code-never-echo-this")

    def find(self, folder, filename):
        assert folder == "poc_folder"
        if self.data is None or filename != FILENAME:
            return []
        item = Remote("fixture-private-id", FILENAME, len(self.data))
        return [item, item] if self.duplicate else [item]

    def upload(self, folder, asset, payload):
        assert self.data is None and folder == "poc_folder" and asset.filename == FILENAME
        self.data = payload.read()
        self.uploads += 1
        if self.leaves_response_unknown:
            raise TimeoutError("opaque-code-never-echo-this")
        return self.find(folder, asset.filename)[0]

    def share(self, entry):
        assert entry.identifier == "fixture-private-id"
        return self.page

    def stream_public(self, url):
        assert url == PAGE
        return io.BytesIO(self.data)


@pytest.fixture
def fixture(tmp_path):
    data = b"synthetic test contents"
    path = tmp_path / FILENAME
    path.write_bytes(data)
    return path, Asset(FILENAME, len(data), hashlib.sha256(data).hexdigest())


def test_probe_publish_download_and_identical_repeat(fixture):
    path, asset = fixture
    backend = FakeProvider()
    pub = Publisher(backend, "poc_folder")
    assert pub.probe() == {"status": "authorized"}
    first = pub.publish(path, asset)
    assert first == {"status": "verified", "page": PAGE, "size": asset.size,
                     "sha256": asset.sha256, "reused": False}
    assert pub.publish(path, asset)["reused"]
    assert pub.verify(asset) == {k: v for k, v in first.items() if k != "reused"}
    assert backend.uploads == 1


def test_uncertain_response_is_not_retried_until_requery(fixture):
    path, asset = fixture
    backend = FakeProvider()
    backend.leaves_response_unknown = True
    pub = Publisher(backend, "poc_folder")
    with pytest.raises(ReleaseError, match="upload_uncertain_requery_before_retry"):
        pub.publish(path, asset)
    assert backend.uploads == 1
    assert pub.publish(path, asset)["reused"] and backend.uploads == 1


def test_conflicting_existing_content_and_duplicate_are_not_replaced(fixture):
    path, asset = fixture
    backend = FakeProvider()
    backend.data = b"w" * asset.size
    pub = Publisher(backend, "poc_folder")
    with pytest.raises(ReleaseError, match="sha256_mismatch"):
        pub.publish(path, asset)
    backend.duplicate = True
    with pytest.raises(ReleaseError, match="ambiguous_remote_name"):
        pub.publish(path, asset)
    assert backend.uploads == 0


def test_expired_authorization_stops_before_mutations(fixture):
    path, asset = fixture
    backend = FakeProvider()
    backend.bad_auth = True
    with pytest.raises(ReleaseError, match="authorization_denied_or_challenged"):
        Publisher(backend, "poc_folder").publish(path, asset)
    assert backend.data is None


@pytest.mark.parametrize("url", [PAGE + "?pwd=x", PAGE.replace(".com", ".com.evil.invalid"),
                                PAGE.replace("https:", "http:"), PAGE.replace(".com", ".com:443")])
def test_rejects_untrusted_share_before_reading(fixture, url):
    path, asset = fixture
    backend = FakeProvider()
    backend.data = path.read_bytes()
    backend.page = url
    with pytest.raises(ReleaseError, match="untrusted_share_url"):
        Publisher(backend, "poc_folder").verify(asset)


def test_cli_dry_run_uses_candidate_manifest_and_no_provider(fixture, capsys):
    path, asset = fixture
    manifest = path.with_name("manifest.json")
    manifest.write_text(json.dumps({"schema_version": 1, "releases": [{
        "version": VERSION, "offline_package": vars(asset),
    }]}))
    assert tool["main"](["dry-run", "--manifest", str(manifest), "--artifact", str(path),
                         "--version", VERSION]) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["sha256"] == asset.sha256
    assert result["live_provider_enabled"] is False
