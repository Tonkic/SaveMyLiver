"""Maintainer-only Lanzou upload contract. This PoC has no live provider or credential input."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import stat
import tempfile
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import BinaryIO, Protocol
from urllib.parse import urlsplit

HOST = "savemyliver.lanzoul.com"
LIMIT = 100_000_000
CHUNK = 256 * 1024
VERSION = r"v[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}(?:-preview\.[1-9][0-9]{0,5})?"
SHA = r"[a-f0-9]{64}"


class ReleaseError(Exception):
    """Approved diagnostic codes only; never relay provider payloads."""

    def __init__(self, code: str):
        super().__init__(code)
        self.code = code


class ProviderAuthorizationError(Exception):
    """A provider may raise this for rejected credentials or a challenge; never bypass it."""


@dataclass(frozen=True)
class Asset:
    filename: str
    size: int
    sha256: str


@dataclass(frozen=True)
class Remote:
    identifier: str  # provider-private; never emitted
    filename: str
    size: int


class Provider(Protocol):
    def check_authorization(self) -> None: ...
    def find(self, folder: str, filename: str) -> list[Remote]: ...
    def upload(self, folder: str, asset: Asset, source: BinaryIO) -> Remote: ...
    def share(self, remote: Remote) -> str: ...
    def stream_public(self, url: str) -> BinaryIO: ...


def get_asset(manifest: Path, version: str) -> Asset:
    if not re.fullmatch(VERSION, version):
        raise ReleaseError("exact_version_required")
    try:
        with manifest.open("rb") as source:
            raw = source.read(1_000_001)
        root = json.loads(raw) if len(raw) <= 1_000_000 else None
        if root["schema_version"] != 1:
            raise ValueError
        row, = (item for item in root["releases"] if item["version"] == version)
        fields = row["offline_package"]
        asset = Asset(fields["filename"], fields["size"], fields["sha256"])
        if (asset.filename != f"SaveMyLiver-{version}-offline-x64.zip"
                or type(asset.size) is not int or not 1 <= asset.size <= LIMIT
                or not re.fullmatch(SHA, asset.sha256)):
            raise ValueError
    except (OSError, TypeError, KeyError, ValueError):
        raise ReleaseError("invalid_trusted_manifest") from None
    return asset


def _sha(stream: BinaryIO, asset: Asset, copy: BinaryIO | None = None) -> str:
    size, digest = 0, hashlib.sha256()
    while data := stream.read(min(CHUNK, asset.size - size + 1)):
        size += len(data)
        if size > asset.size:
            raise ReleaseError("size_mismatch")
        digest.update(data)
        if copy is not None:
            copy.write(data)
    if size != asset.size:
        raise ReleaseError("size_mismatch")
    result = digest.hexdigest()
    if result != asset.sha256:
        raise ReleaseError("sha256_mismatch")
    return result


@contextmanager
def verified_snapshot(path: Path, asset: Asset):
    try:
        info = path.lstat()
        if path.name != asset.filename or not stat.S_ISREG(info.st_mode) or info.st_size != asset.size:
            raise ReleaseError("wrong_local_release_asset")
        with path.open("rb") as source, tempfile.TemporaryFile(mode="w+b") as snapshot:
            _sha(source, asset, snapshot)
            snapshot.seek(0)
            yield snapshot
    except OSError:
        raise ReleaseError("local_io_failed") from None


def _verified_url(value: str) -> str:
    if not isinstance(value, str) or len(value) > 512 or not re.fullmatch(
        rf"https://{re.escape(HOST)}/[a-zA-Z0-9_-]+(?:/[a-zA-Z0-9_-]+)*/?", value
    ) or urlsplit(value).netloc != HOST:
        raise ReleaseError("untrusted_share_url")
    return value


def _call(code: str, method, *args):
    try:
        return method(*args)
    except ProviderAuthorizationError:
        raise ReleaseError("authorization_denied_or_challenged") from None
    except Exception:
        raise ReleaseError(code) from None


class Publisher:
    """The future live provider must enforce TLS/allowlisted redirects and never use bypasses."""

    def __init__(self, provider: Provider, folder: str):
        if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", folder):
            raise ReleaseError("invalid_folder_id")
        self.provider, self.folder = provider, folder

    def probe(self) -> dict:
        _call("authorization_unavailable", self.provider.check_authorization)
        # An exact-name query also checks that the configured folder is accessible.
        _call("folder_query_failed", self.provider.find, self.folder, "SaveMyLiver-probe.zip")
        return {"status": "authorized"}

    def _find(self, asset: Asset) -> Remote | None:
        rows = _call("folder_query_failed", self.provider.find, self.folder, asset.filename)
        if not isinstance(rows, list) or len(rows) > 1:
            raise ReleaseError("ambiguous_remote_name")
        return rows[0] if rows else None

    def _verify(self, entry: Remote, asset: Asset) -> dict:
        if not isinstance(entry, Remote) or entry.filename != asset.filename or entry.size != asset.size:
            raise ReleaseError("remote_metadata_mismatch")
        url = _verified_url(_call("share_lookup_failed", self.provider.share, entry))
        try:
            with _call("public_download_unavailable", self.provider.stream_public, url) as source:
                _sha(source, asset)
        except ReleaseError:
            raise
        except Exception:
            raise ReleaseError("public_verification_failed") from None
        return {"status": "verified", "page": url, "size": asset.size, "sha256": asset.sha256}

    def verify(self, asset: Asset) -> dict:
        self.probe()
        entry = self._find(asset)
        if entry is None:
            raise ReleaseError("remote_not_found")
        return self._verify(entry, asset)

    def publish(self, path: Path, asset: Asset) -> dict:
        with verified_snapshot(path, asset) as source:
            self.probe()
            existing = self._find(asset)
            if existing is not None:
                return {**self._verify(existing, asset), "reused": True}
            # Never retry a write blindly. If it may have succeeded, rerun the
            # flow and query first; a live workflow must serialize by release.
            _call("upload_uncertain_requery_before_retry", self.provider.upload, self.folder, asset, source)
            uploaded = self._find(asset)
            if uploaded is None:
                raise ReleaseError("upload_not_visible")
            return {**self._verify(uploaded, asset), "reused": False}


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["dry-run"])
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--artifact", type=Path, required=True)
    parser.add_argument("--version", required=True)
    args = parser.parse_args(argv)
    try:
        asset = get_asset(args.manifest, args.version)
        with verified_snapshot(args.artifact, asset):
            result = {"status": "local_verified", "version": args.version,
                      "filename": asset.filename, "size": asset.size, "sha256": asset.sha256,
                      "live_provider_enabled": False}
    except ReleaseError as exc:
        parser.exit(1, json.dumps({"status": "stopped", "code": exc.code}) + "\n")
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
