"""Install reviewed, pinned releases without importing or executing package code."""

import argparse
import hashlib
import json
import os
import re
import shutil
import ssl
import stat
import sys
import tempfile
from contextlib import nullcontext
from http.client import HTTPException
from importlib.metadata import PackageNotFoundError
from importlib.metadata import version as installed_version
from pathlib import Path
from typing import Literal
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qs, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener
from uuid import uuid4
from zipfile import BadZipFile, ZipFile

from pydantic import Field, ValidationError, model_validator

from savemyliver.catalog.layout import event_pack_dir, resource_root
from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.catalog.manifest import Compatibility, Status, StrictModel, load_package
from savemyliver.knowledge.evidence import atomic_write, json_bytes, store_lock
from savemyliver.knowledge.storage import MAX_JSON, read_json, safe_path

EVENT = r"^(zzz|ww|ef|hsr)\.[a-z0-9][a-z0-9-]{0,79}$"
SEMVER = r"^[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}$"
SHA = r"^[0-9a-f]{64}$"
MAX_ARCHIVE = DEFAULT_TRANSFER_BYTES
MAX_CONTENT = 128 * 1024**2
MAX_MEMBER = 24 * 1024**2
MAX_FILES = 1024
CHUNK = 128 * 1024
GITHUB = "https://github.com/Tonkic/SaveMyLiver/releases/download/"
GITEE = "https://gitee.com/savemyliver/SaveMyLiver"
ASSET = r"(?!\.{1,2}/)[A-Za-z0-9._-]+/[A-Za-z0-9._-]+\.zip"
SOURCE_ORDER = {
    "auto": ("github", "gitee"),
    "gitee-first": ("gitee", "github"),
    "github-only": ("github",),
    "gitee-only": ("gitee",),
}
CDN = {"release-assets.githubusercontent.com", "objects.githubusercontent.com"}
RESERVED = {"CON", "PRN", "AUX", "NUL", *[f"COM{i}" for i in range(10)],
            *[f"LPT{i}" for i in range(10)],
            *[prefix + digit for prefix in ("COM", "LPT") for digit in "¹²³"]}


def _version(value):
    if not isinstance(value, str) or not re.fullmatch(SEMVER, value):
        raise ValueError("expected a numeric version in major.minor.patch format")
    return tuple(int(part) for part in value.split("."))


def _release_url(url, *, redirected=False):
    # Compare the original bytes. urlsplit alone silently strips some control characters.
    if not url.startswith("https://") or any(ord(c) <= 32 or c in "\\#" for c in url):
        raise ValueError("release URL must be official HTTPS")
    if not redirected and url.startswith(GITHUB) and re.fullmatch(ASSET, url[len(GITHUB):]):
        return url
    if redirected and urlsplit(url).netloc in CDN:
        return url
    raise ValueError("release URL not on the trusted repository or asset CDN")


class Release(StrictModel):
    event_id: str = Field(pattern=EVENT)
    name: str = Field(min_length=1, max_length=160)
    version: str = Field(pattern=SEMVER)
    status: Status
    compatibility: Compatibility
    min_runtime: str = Field(pattern=SEMVER)
    max_runtime: str | None = Field(default=None, pattern=SEMVER)
    url: str = Field(max_length=1024)
    size: int = Field(ge=1, le=MAX_ARCHIVE)
    sha256: str = Field(pattern=SHA)
    mirrors: list[Literal["gitee", "lanzou"]] = Field(default_factory=list, max_length=2)
    gitee_attachment_id: int | None = Field(default=None, ge=1, le=10**19 - 1)

    @model_validator(mode="after")
    def boundaries(self):
        _release_url(self.url)
        if len(set(self.mirrors)) != len(self.mirrors):
            raise ValueError("duplicate release mirror")
        if self.gitee_attachment_id is not None and "gitee" not in self.mirrors:
            raise ValueError("Gitee attachment requires an approved Gitee mirror")
        if self.max_runtime and _version(self.max_runtime) < _version(self.min_runtime):
            raise ValueError("invalid runtime compatibility range")
        return self

    @property
    def filename(self):
        return self.url.rsplit("/", 1)[-1]

    def sources(self, preference):
        if preference not in SOURCE_ORDER:
            raise ValueError("unknown activity pack source preference")
        available = {"github": _release_url(self.url)}
        if "gitee" in self.mirrors:
            if self.gitee_attachment_id is not None:
                available["gitee"] = f"{GITEE}/attach_files/{self.gitee_attachment_id}/download/{self.filename}"
            else:
                available["gitee"] = f"{GITEE}/releases/download/{self.url[len(GITHUB):]}"
        return {key: available[key] for key in SOURCE_ORDER[preference] if key in available}


class Catalog(StrictModel):
    schema_version: int = Field(ge=1, le=1)
    releases: list[Release] = Field(max_length=512)

    @model_validator(mode="after")
    def distinct_releases(self):
        identifiers = set()
        digests = set()
        for item in self.releases:
            key = (item.event_id, _version(item.version))
            if key in identifiers or item.sha256 in digests:
                raise ValueError("duplicate catalog release")
            identifiers.add(key)
            digests.add(item.sha256)
        return self


def load_catalog(path: Path, trusted_sha256: str):
    """The expected hash must come from a trusted distributor, never from a downloaded catalog."""
    if not isinstance(trusted_sha256, str) or not re.fullmatch(SHA, trusted_sha256):
        raise ValueError("an explicit trusted catalog SHA-256 is required")
    with path.open("rb") as stream:
        raw = stream.read(MAX_JSON + 1)
    if len(raw) > MAX_JSON or hashlib.sha256(raw).hexdigest() != trusted_sha256:
        raise ValueError("trusted catalog digest mismatch")
    try:
        return Catalog.model_validate_json(raw)
    except ValidationError as exc:
        # Never echo untrusted input such as an accidentally pasted temporary download URL.
        reason = exc.errors(include_input=False, include_context=False, include_url=False)[0]["msg"]
        raise ValueError(f"invalid activity catalog: {reason}") from None


class _ReleaseRedirect(HTTPRedirectHandler):
    """A signed CDN URL is valid only within this one official asset request."""

    def __init__(self, provider, origin, item):
        super().__init__()
        self.provider = provider
        self.origin = origin
        self.item = item

    def check(self, url):
        if url == self.origin:
            return
        if self.provider == "github":
            _release_url(url, redirected=True)
            return
        if self.provider == "gitee":
            if (self.item.gitee_attachment_id is None
                    and re.fullmatch(re.escape(GITEE) + r"/attach_files/[1-9][0-9]{0,18}/download/"
                                     + re.escape(self.item.filename), url)):
                return
            if url.startswith("https://foruda.gitee.com/") and not any(ord(c) <= 32 or c in "\\#" for c in url):
                parsed = urlsplit(url)
                values = parse_qs(parsed.query, keep_blank_values=True, max_num_fields=3)
                if (re.fullmatch(r"/attach_file/[0-9]+/" + re.escape(self.item.filename), parsed.path)
                        and set(values) == {"token", "ts", "attname"} and values["token"][0]
                        and values["ts"][0].isdigit() and values["attname"] == [self.item.filename]):
                    return
        raise ValueError("untrusted activity asset redirect")

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        self.check(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _verified_stream(stream, sink, release):
    digest = hashlib.sha256()
    remaining = release.size
    while remaining:
        data = stream.read(min(CHUNK, remaining))
        if not data:
            raise ValueError("archive shorter than catalog size")
        digest.update(data)
        sink.write(data)
        remaining -= len(data)
    if stream.read(1) or digest.hexdigest() != release.sha256:
        raise ValueError("archive size or SHA-256 mismatch")


def _download(item, preference, directory):
    sources = item.sources(preference)
    if not sources:
        raise ValueError("no approved Gitee mirror for this release; use --offline --archive")
    # Each attempt uses a fresh file. Never retry trust, byte-integrity or filesystem errors.
    unavailable = []
    for provider, url in sources.items():
        redirect = _ReleaseRedirect(provider, url, item)
        opener = build_opener(redirect)
        temporary = directory / f"{provider}.zip"
        try:
            request = Request(url, headers={"Accept": "application/zip"})
            with opener.open(request, timeout=20) as stream:
                redirect.check(stream.geturl())
                with temporary.open("xb") as sink:
                    _verified_stream(stream, sink, item)
        except HTTPError as exc:
            exc.close()
            if exc.code not in {404, 408, 429} and not 500 <= exc.code < 600:
                raise ValueError(f"{provider} rejected the download (HTTP {exc.code})") from None
        except URLError as exc:
            if isinstance(exc.reason, ssl.SSLError) or not isinstance(exc.reason, OSError):
                raise ValueError(f"{provider} secure download failed") from None
        except (TimeoutError, ConnectionError):
            pass
        except (ssl.SSLError, HTTPException):
            raise ValueError(f"{provider} secure download failed") from None
        else:
            return temporary, provider, unavailable
        unavailable.append(provider)
    raise ValueError(f"activity sources unavailable: {', '.join(unavailable)}; use --offline --archive")


def _member_parts(name):
    pieces = name.removesuffix("/").split("/")
    if (
        len(pieces) > 20 or len(name) > 240
        or any(not part or part in {".", ".."} or len(part) > 128
               or part[-1] in " ." or part.split(".")[0].upper() in RESERVED
               or any(ord(ch) < 32 or ch in '<>:"\\|?*' for ch in part) for part in pieces)
    ):
        raise ValueError("unsafe archive member path")
    return pieces


def _extract(archive, destination):
    with ZipFile(archive) as package:
        files = package.infolist()
        if len(files) > MAX_FILES:
            raise ValueError("too many files in activity archive")
        names, prefixes = set(), {}
        total = 0
        for info in files:
            if info.orig_filename != info.filename:
                raise ValueError("unsafe archive member name")
            parts = _member_parts(info.filename)
            mode = stat.S_IFMT(info.external_attr >> 16)
            if mode not in (0, stat.S_IFDIR if info.is_dir() else stat.S_IFREG):
                raise ValueError("archive must contain only regular files and directories")
            if info.flag_bits & 1:
                raise ValueError("encrypted activity members are not supported")
            for end in range(1, len(parts) + 1):
                name = "/".join(parts[:end])
                previous = prefixes.setdefault(name.casefold(), name)
                if previous != name:
                    raise ValueError("case-colliding archive member paths")
            if name.casefold() in names:
                raise ValueError("duplicate archive member")
            names.add(name.casefold())
            total += info.file_size
            if info.file_size > MAX_MEMBER or total > MAX_CONTENT:
                raise ValueError("activity archive exceeds extraction size limits")
            target = safe_path(destination, *parts)
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            with package.open(info) as source, target.open("xb") as out:
                remaining = info.file_size
                while remaining:
                    data = source.read(min(CHUNK, remaining))
                    if not data:
                        raise ValueError("short archive member")
                    out.write(data)
                    remaining -= len(data)
                if source.read(1):
                    raise ValueError("archive member exceeds declared size")


def _valid_digest(digest):
    return isinstance(digest, str) and re.fullmatch(SHA, digest)


def _runtime_receipt(home: Path, event_id: str) -> Path:
    if not re.fullmatch(r"[a-z0-9_-]+\.[a-z0-9_-]+", event_id):
        raise ValueError("invalid activity ID")
    return safe_path(home, ".pack-store", "entries", event_id, "state.json")


def runtime_pack_lease(home: Path, event_id: str):
    """Prevent a managed update from replacing executable activity files mid-run."""
    if resource_root(home) is None:
        return nullcontext()
    state_path = _runtime_receipt(home, event_id)
    return store_lock(state_path.parent, "running-or-updating")


def ensure_execution_trusted(home: Path, event_id: str, package: Path, digest: str) -> None:
    """Enforce the installed distribution boundary; local source remains author mode."""
    bundled = resource_root(home)
    if bundled is None or package.is_relative_to(bundled / "event_packs"):
        return
    state_path = _runtime_receipt(home, event_id)
    if safe_path(state_path.parent, "transaction.json").exists():
        raise ValueError("Activity package update is incomplete; repair it before running.")
    if state_path.is_file():
        receipt = read_json(state_path).get("current")
        if isinstance(receipt, dict) and receipt.get("digest") == digest and _valid_digest(receipt.get("sha256")):
            return
        raise ValueError("Managed activity does not match its installed receipt; reinstall the reviewed version.")
    approval = safe_path(home, "local", "activity-approvals", event_id + ".json")
    if approval.is_file() and read_json(approval).get("digest") == digest:
        return
    raise ValueError("Unreviewed local activity. Audit it, then explicitly approve this exact digest in the local CLI.")


def approve_local_pack(home: Path, event_id: str, digest: str) -> dict:
    if not _valid_digest(digest):
        raise ValueError("Approval requires a reviewed, exact SHA-256 digest.")
    state_path = _runtime_receipt(home, event_id)
    if state_path.exists():
        raise ValueError("Managed activity cannot be overridden by local draft approval.")
    game, slug = event_id.split(".", 1)
    package = event_pack_dir(home, game, slug)
    if not package.is_relative_to(home / "event_packs"):
        raise ValueError("Only local authored content can be approved here.")
    manifest, actual = load_package(package)
    if manifest.id != event_id or actual != digest:
        raise ValueError("Activity contents changed; re-audit before approving.")
    path = safe_path(home, "local", "activity-approvals", event_id + ".json")
    path.parent.mkdir(parents=True, exist_ok=True)
    atomic_write(path, json_bytes({"event_id": event_id, "digest": actual}))
    return {"status": "approved_local", "event_id": event_id, "digest": actual, "replay_allowed": False}


class PackStore:
    """One writer per home. Managed packages never replace edited or unowned drafts."""

    def __init__(self, home, catalog_path, trusted_catalog_sha256, *, runtime=None):
        self.home = Path(home).absolute()
        self.meta = safe_path(self.home, ".pack-store")
        self.catalog = load_catalog(Path(catalog_path), trusted_catalog_sha256)
        if runtime is None:
            try:
                runtime = installed_version("savemyliver")
            except PackageNotFoundError as exc:
                raise ValueError("cannot check installed SaveMyLiver version") from exc
        self.runtime = _version(runtime)

    def _paths(self, event_id):
        if not isinstance(event_id, str) or not re.fullmatch(EVENT, event_id):
            raise ValueError("invalid event id")
        game, slug = event_id.split(".")
        _member_parts(slug)
        return (safe_path(self.home, "event_packs", game, slug),
                safe_path(self.meta, "entries", event_id))

    def _release(self, event_id, version=None):
        requested = _version(version) if version is not None else None
        versions = [item for item in self.catalog.releases if item.event_id == event_id
                    and (requested is None or _version(item.version) == requested)]
        if not versions:
            raise ValueError("activity release not present in trusted catalog")
        eligible = [item for item in versions if self._compatible(item)] if version is None else []
        return max(eligible or versions, key=lambda item: _version(item.version))

    def _compatible(self, item):
        return (
            self.runtime >= _version(item.min_runtime)
            and (item.max_runtime is None or self.runtime <= _version(item.max_runtime))
        )

    def list(self, query="", *, game=None):
        query = query.casefold()
        results = []
        with store_lock(self.meta, "activity-packs"):
            for item in sorted(self.catalog.releases, key=lambda row: (row.event_id, _version(row.version))):
                project = item.event_id.split(".")[0]
                if (game is not None and game != project) or query not in (
                    item.event_id + " " + item.name
                ).casefold():
                    continue
                target, entry = self._paths(item.event_id)
                if safe_path(entry, "transaction.json").exists():
                    with store_lock(entry, "running-or-updating"):
                        self._recover(target, entry)
                elif safe_path(entry, "backup").exists():
                    raise ValueError("unexpected activity backup; refusing to overwrite")
                receipt = self._state(entry).get("current")
                compatible = self._compatible(item)
                results.append({
                    "event_id": item.event_id, "game": project, "name": item.name,
                    "version": item.version, "status": "candidate" if item.status == "verified" else item.status,
                    "compatible": compatible, "compatibility": item.compatibility.model_dump(),
                    "installed": bool(receipt and receipt["version"] == item.version and target.is_dir()),
                    "installed_version": receipt["version"] if receipt else None,
                    "archive_cached": self._cache(item).is_file(),
                    "download_sources": list(item.sources("auto")),
                    "manual_download": "lanzou" if "lanzou" in item.mirrors else None,
                    "filename": item.filename, "size": item.size, "sha256": item.sha256,
                    "replay_allowed": False,
                })
        return results

    def _cache(self, release):
        return safe_path(self.meta, "archives", release.sha256 + ".zip")

    def _archive(self, item, offline, source, directory, preference):
        cache = self._cache(item)
        if source is not None or cache.is_file():
            archive = Path(source) if source is not None else cache
            if str(archive).startswith(("\\\\", "//")) or not archive.is_file():
                raise ValueError("expected a local activity archive file")
            temporary = directory / "package.zip"
            with archive.open("rb") as stream, temporary.open("xb") as sink:
                _verified_stream(stream, sink, item)
            provider, unavailable = ("archive" if source is not None else "cache"), []
        elif offline:
            raise ValueError("no cached activity release; offline installation cannot download")
        else:
            temporary, provider, unavailable = _download(item, preference, directory)
        if not cache.exists() or source is not None:
            cache.parent.mkdir(parents=True, exist_ok=True)
            # Rename rather than copying a validated payload into a concurrently visible path.
            duplicate = directory / "cache.zip"
            shutil.copyfile(temporary, duplicate)
            os.replace(duplicate, cache)
        return temporary, provider, unavailable

    def _state(self, entry):
        path = safe_path(entry, "state.json")
        if not path.exists():
            return {"current": None, "previous": None}
        state = read_json(path)
        if set(state) != {"current", "previous"}:
            raise ValueError("invalid activity receipt structure")
        for slot in ("current", "previous"):
            self._validate_receipt(state[slot])
        return state

    @staticmethod
    def _validate_receipt(value):
        if value is None:
            return
        if not isinstance(value, dict) or set(value) != {"version", "digest", "sha256"}:
            raise ValueError("invalid activity receipt")
        _version(value["version"])
        if not _valid_digest(value["digest"]) or not _valid_digest(value["sha256"]):
            raise ValueError("invalid activity receipt digest")

    def _recover(self, target, entry):
        journal, backup = safe_path(entry, "transaction.json"), safe_path(entry, "backup")
        if not journal.exists():
            if backup.exists():
                raise ValueError("unexpected activity backup; refusing to overwrite")
            return
        record = read_json(journal)
        if set(record) not in ({"old", "new"}, {"old", "new", "garbage"}):
            raise ValueError("invalid activity transaction")
        old, new = record["old"], record["new"]
        self._validate_receipt(old)
        self._validate_receipt(new)
        if old == new:
            raise ValueError("invalid activity transaction receipts")
        if "garbage" not in record:
            # Older installers might have deleted part of the committed backup.
            # Do not delete now-unverifiable files. Keep them outside the activity
            # tree for manual recovery and let subsequent operations proceed.
            record["garbage"] = f"retired-{uuid4().hex}"
            atomic_write(journal, json_bytes(record))
        name = record["garbage"]
        if not isinstance(name, str) or not re.fullmatch(r"(?:garbage|retired)-[0-9a-f]{32}", name):
            raise ValueError("invalid activity cleanup path")
        garbage = safe_path(entry, name)
        if garbage.exists() and not garbage.is_dir():
            raise ValueError("invalid activity cleanup directory")
        legacy = name.startswith("retired-")
        current = self._state(entry)["current"]
        if current == new:
            self._verify_current(target, new)
            if backup.exists():
                if old is None or garbage.exists():
                    raise ValueError("unexpected activity backup; refusing to overwrite")
                if not legacy:
                    self._verify_current(backup, old)
                os.replace(backup, garbage)
        elif current == old:
            if backup.exists():
                self._verify_current(backup, old)
            if target.exists() and (old is None or backup.exists()):
                if garbage.exists():
                    raise ValueError("unexpected activity cleanup directory")
                self._verify_current(target, new)
                os.replace(target, garbage)
            if backup.exists():
                os.replace(backup, target)
            self._verify_current(target, old)
        else:
            raise ValueError("activity transaction/receipt conflict")
        # Once detached from backup/target, deletion can be resumed based on the
        # journal-owned name. Never require a partial cleanup tree to hash again.
        if garbage.exists() and not legacy:
            shutil.rmtree(garbage)
        journal.unlink()

    def _replace(self, target, entry, staged, old, new, previous):
        journal, backup = safe_path(entry, "transaction.json"), safe_path(entry, "backup")
        garbage = f"garbage-{uuid4().hex}"
        atomic_write(journal, json_bytes({"old": old, "new": new, "garbage": garbage}))
        try:
            if old:
                os.replace(target, backup)
            if staged is not None:
                target.parent.mkdir(parents=True, exist_ok=True)
                os.replace(staged, target)
            atomic_write(safe_path(entry, "state.json"), json_bytes({"current": new, "previous": previous}))
        except Exception:
            self._recover(target, entry)
            raise
        self._recover(target, entry)

    def _verify_current(self, target, receipt):
        if target.exists():
            if not receipt:
                raise ValueError("unmanaged activity directory; keep drafts safe by not overwriting it")
            if load_package(target)[1] != receipt["digest"]:
                raise ValueError("activity directory was edited; refusing to replace user changes")
        elif receipt:
            raise ValueError("managed activity vanished; refusing to change its receipt")

    def _install(self, target, entry, state, item, *, offline, source, preference="auto"):
        if not self._compatible(item):
            raise ValueError("activity release is incompatible with the current runtime")
        old = state["current"]
        self._verify_current(target, old)
        unchanged = old is not None and old["sha256"] == item.sha256
        result = {"event_id": item.event_id, "version": item.version, "changed": not unchanged,
                  "replay_allowed": False}
        if unchanged and source is None:
            return {**result, "source": "installed", "unavailable": []}
        entry.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="stage-", dir=entry) as work:
            directory = Path(work)
            archive, provider, unavailable = self._archive(item, offline, source, directory, preference)
            result.update(source=provider, unavailable=unavailable)
            if unchanged:
                return result
            staged = directory / "activity"
            staged.mkdir()
            _extract(archive, staged)
            manifest, digest = load_package(staged)
            if (manifest.id != item.event_id or manifest.version != item.version
                    or manifest.status != item.status or manifest.compatibility != item.compatibility):
                raise ValueError("activity manifest does not match trusted release metadata")
            new = {"version": item.version, "digest": digest, "sha256": item.sha256}
            self._replace(target, entry, staged, old, new, old)
        return result

    def install(self, event_id, *, version=None, offline=False, source=None, preference="auto"):
        target, entry = self._paths(event_id)
        item = self._release(event_id, version)
        with store_lock(self.meta, "activity-packs"), store_lock(entry, "running-or-updating"):
            self._recover(target, entry)
            return self._install(target, entry, self._state(entry), item, offline=offline,
                                 source=source, preference=preference)

    def rollback(self, event_id):
        target, entry = self._paths(event_id)
        with store_lock(self.meta, "activity-packs"), store_lock(entry, "running-or-updating"):
            self._recover(target, entry)
            state = self._state(entry)
            previous = state["previous"]
            if previous is None:
                raise ValueError("no prior managed activity to restore")
            item = self._release(event_id, previous["version"])
            if item.sha256 != previous["sha256"]:
                raise ValueError("previous archive differs from currently trusted catalog")
            return self._install(target, entry, state, item, offline=True, source=None)

    def remove(self, event_id):
        target, entry = self._paths(event_id)
        with store_lock(self.meta, "activity-packs"), store_lock(entry, "running-or-updating"):
            self._recover(target, entry)
            current = self._state(entry)["current"]
            self._verify_current(target, current)
            if current:
                self._replace(target, entry, None, current, None, current)
            return {"event_id": event_id, "removed": current is not None, "replay_allowed": False}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--home", default=os.environ.get("SAVEMYLIVER_HOME"), type=Path)
    parser.add_argument("--catalog", required=True, type=Path)
    parser.add_argument("--catalog-sha256", required=True)
    actions = parser.add_subparsers(dest="action", required=True)
    listing = actions.add_parser("list")
    listing.add_argument("--query", default="")
    listing.add_argument("--game", choices=("zzz", "ww", "ef", "hsr"))
    install = actions.add_parser("install")
    install.add_argument("event_id")
    install.add_argument("--version")
    install.add_argument("--archive", type=Path)
    install.add_argument("--offline", action="store_true")
    install.add_argument("--source", choices=SOURCE_ORDER, default="auto",
                         help="online source order; --archive and cache take precedence. "
                              "auto prefers GitHub, gitee-only never contacts GitHub")
    for name in ("rollback", "remove"):
        actions.add_parser(name).add_argument("event_id")
    args = parser.parse_args(argv)
    if args.home is None:
        parser.error("provide --home or SAVEMYLIVER_HOME")
    try:
        store = PackStore(args.home, args.catalog, args.catalog_sha256)
        if args.action == "list":
            result = {"releases": store.list(args.query, game=args.game)}
        elif args.action == "install":
            result = store.install(args.event_id, version=args.version, offline=args.offline,
                                   source=args.archive, preference=args.source)
        else:
            result = getattr(store, args.action)(args.event_id)
    except (OSError, BadZipFile, ValueError, RuntimeError) as exc:
        print(f"activity pack operation failed: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
