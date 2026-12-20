"""Publish only reviewed refs from the canonical main workflow to Gitee."""

import base64
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

MIRROR = "https://gitee.com/savemyliver/SaveMyLiver.git"
MAIN = "refs/heads/main"
OWNER_ID = 68762263
GIT_COMMAND_SECONDS = 30
REF_READ_SECONDS = 45
PUSH_SECONDS = 420
# The official Smart HTTP route may stall with chunked bodies. Buffer small release
# updates only, not arbitrary remotes or attachment uploads (see git-config).
GITEE_POST_BUFFER = 8 * 1024 * 1024
RELEASE_TAG = re.compile(
    r"v((?:0|[1-9][0-9]{0,5})(?:\.(?:0|[1-9][0-9]{0,5})){2})(?:-preview\.[1-9][0-9]{0,5})?"
)
OID = re.compile(r"[0-9a-f]{40}")
TAG = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?")


class MirrorError(Exception):
    """A safe diagnostic; never contains transport output or credentials."""


class GitTimeout(MirrorError):
    """The server may have applied a write; inspect refs, never resend blindly."""


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def probe_https(username, token):
    url = MIRROR + "/info/refs?service=git-receive-pack"
    opener = urllib.request.build_opener(
        NoRedirect(), urllib.request.ProxyHandler({})
    )

    def advertises_write(response):
        return (
            response.headers.get_content_type()
            == "application/x-git-receive-pack-advertisement"
            and response.read(31) == b"001f# service=git-receive-pack\n"
        )

    for attempt in range(3):
        try:
            with opener.open(urllib.request.Request(url), timeout=30) as response:
                if advertises_write(response):
                    raise MirrorError("Receive-pack is anonymous; this cannot verify the token.")
                raise MirrorError("Unexpected response from unauthenticated receive-pack.")
        except urllib.error.HTTPError as error:
            if error.code not in (401, 403):
                raise MirrorError(f"Anonymous HTTPS check returned HTTP {error.code}.") from None
            break
        except OSError:
            if attempt == 2:
                raise MirrorError("Anonymous HTTPS check could not connect.") from None
            time.sleep(3 * (attempt + 1))

    auth = base64.b64encode(f"{username}:{token}".encode()).decode("ascii")
    for attempt in range(3):
        request = urllib.request.Request(url)
        request.add_header("Authorization", f"Basic {auth}")
        try:
            with opener.open(request, timeout=30) as response:
                if not advertises_write(response):
                    raise MirrorError("Authenticated response is not a Git receive-pack advertisement.")
            return
        except urllib.error.HTTPError as error:
            raise MirrorError(f"Authenticated receive-pack returned HTTP {error.code}.") from None
        except OSError:
            if attempt == 2:
                raise MirrorError("Authenticated HTTPS check could not connect.") from None
            time.sleep(3 * (attempt + 1))


def approved_tags(path):
    items = set()
    for raw in path.read_text(encoding="utf-8").splitlines():
        tag = raw.strip()
        if not tag or tag.startswith("#"):
            continue
        if not TAG.fullmatch(tag) or tag in items:
            raise MirrorError("Invalid or duplicate release tag in the exact allowlist.")
        items.add(tag)
    if len(items) > 128:
        raise MirrorError("Too many release tags in the allowlist (max 128).")
    return sorted(items)


def git(env, args, error, *, timeout=GIT_COMMAND_SECONDS, operation="Git command"):
    options = [
        "-c", "credential.helper=", "-c", "http.followRedirects=false",
        "-c", "push.followTags=false", "-c", "http.sslVerify=true",
    ]
    started = time.monotonic()
    try:
        result = subprocess.run(
            ["git", *options, *args], env=env, capture_output=True,
            encoding="utf-8", errors="replace", timeout=timeout, check=False,
        )
    except subprocess.TimeoutExpired:
        raise GitTimeout(f"{operation} timed out after {timeout}s; Git output withheld.") from None
    except OSError:
        raise MirrorError(f"{operation} could not start; Git output withheld.") from None
    if result.returncode != 0:
        elapsed = time.monotonic() - started
        raise MirrorError(f"{error} (Git exit {result.returncode}, elapsed {elapsed:.1f}s).")
    return result.stdout.strip()


def ancestry(env, old, new, error):
    git(env, ["merge-base", "--is-ancestor", old, new], error)


def remote_refs(env, remote, refs):
    listing = ""
    for attempt in range(3):
        try:
            listing = git(
                env, ["ls-remote", "--refs", remote, *refs], "Could not list mirror refs",
                timeout=REF_READ_SECONDS, operation="Mirror ref readback",
            )
            break
        except MirrorError:
            if attempt == 2:
                raise
            time.sleep(3 * (attempt + 1))
    found = {}
    for line in listing.splitlines():
        fields = line.split("\t")
        if (
            len(fields) != 2 or not OID.fullmatch(fields[0])
            or fields[1] not in refs or fields[1] in found
        ):
            raise MirrorError("Unexpected response while reading mirror refs.")
        found[fields[1]] = fields[0]
    return found


def release_version(tag):
    match = RELEASE_TAG.fullmatch(tag)
    if match is None:
        raise MirrorError("Use a stable or explicitly published preview tag, never a development tag.")
    return match[1]


def embedded_project_version(env, commit):
    for manifest, table in (("Cargo.toml", "package"), ("pyproject.toml", "project")):
        try:
            raw = git(env, ["show", f"{commit}:{manifest}"], "Published version metadata is missing.")
        except MirrorError:
            continue
        try:
            version = tomllib.loads(raw)[table]["version"]
        except (KeyError, TypeError, tomllib.TOMLDecodeError):
            raise MirrorError(f"Published version metadata in {manifest} is invalid.") from None
        if isinstance(version, str) and version:
            return version
        raise MirrorError(f"Published version metadata in {manifest} is invalid.")
    raise MirrorError("Published version metadata is missing (expected Cargo.toml or pyproject.toml).")


def published_release_commit(env, tag, release):
    version = release_version(tag)
    if (
        not isinstance(release, dict)
        or release.get("tag_name") != tag
        or release.get("draft") is not False
        or not isinstance(release.get("published_at"), str)
        or not release["published_at"]
        or not isinstance(release.get("author"), dict)
        or release["author"].get("id") != OWNER_ID
    ):
        raise MirrorError("GitHub Release must be published by the repository owner account.")
    commit = git(
        env, ["rev-parse", "--verify", f"refs/tags/{tag}^{{commit}}"],
        "Published tag was not fetched.",
    )
    if not OID.fullmatch(commit):
        raise MirrorError("Invalid published commit object ID.")
    ancestry(env, commit, "HEAD", "Published tag is not on reviewed main.")
    embedded_version = embedded_project_version(env, commit)
    if embedded_version != version:
        raise MirrorError("Published tag does not match the project version at that commit.")
    return commit


def select_release():
    tag = os.environ.get("MIRROR_RELEASE_TAG", "")
    release_version(tag)
    expected = os.environ.get("MIRROR_EVENT_COMMIT", "")
    if not OID.fullmatch(expected):
        raise MirrorError("A valid commit SHA from the release event is required.")
    try:
        result = subprocess.run(
            ["gh", "api", f"repos/Tonkic/SaveMyLiver/releases/tags/{tag}"],
            capture_output=True, timeout=30, check=False,
        )
        if result.returncode:
            raise MirrorError("Cannot verify a published GitHub Release for the requested tag.")
        release = json.loads(result.stdout)
    except (OSError, subprocess.TimeoutExpired, ValueError):
        raise MirrorError("Cannot read trusted GitHub Release metadata.") from None
    commit = published_release_commit(os.environ, tag, release)
    if commit != expected:
        raise MirrorError("Published tag differs from the commit that triggered synchronization.")
    if output_path := os.environ.get("GITHUB_OUTPUT"):
        with Path(output_path).open("a", encoding="utf-8") as output:
            output.write(f"commit={commit}\n")
    print(f"Verified owner release {tag} at {commit}.")


def synchronize(env, remote, tags, *, dry_run, release_commit=None):
    if release_commit is not None:
        if not OID.fullmatch(release_commit):
            raise MirrorError("Invalid published commit object ID.")
        ancestry(env, release_commit, "HEAD", "Published target is not on reviewed main.")
        for tag in tags:
            actual = git(
                env, ["rev-parse", "--verify", f"refs/tags/{tag}^{{commit}}"],
                "Published tag was not fetched.",
            )
            if actual != release_commit:
                raise MirrorError("Published tag no longer matches the verified commit.")
    head = release_commit or git(
        env, ["rev-parse", "--verify", "HEAD^{commit}"], "Cannot resolve reviewed main."
    )
    if not OID.fullmatch(head):
        raise MirrorError("Invalid main object ID.")
    expected = {MAIN: head}
    for tag in tags:
        ref = f"refs/tags/{tag}"
        oid = git(env, ["rev-parse", "--verify", ref], f"Missing approved GitHub tag: {tag}.")
        if not OID.fullmatch(oid):
            raise MirrorError(f"Invalid object ID for approved tag {tag}.")
        ancestry(env, f"{oid}^{{commit}}", head, f"Approved tag {tag} is not on main history.")
        expected[ref] = oid

    # Never bootstrap or restore a missing main automatically.
    observed = remote_refs(env, remote, expected)
    if MAIN not in observed:
        raise MirrorError("Mirror main is missing; investigate before syncing.")
    ancestry(
        env, observed[MAIN], head,
        f"Mirror main is ahead, divergent or unknown: Gitee {observed[MAIN]}, GitHub {head}.",
    )
    for ref, oid in expected.items():
        if ref != MAIN and ref in observed and observed[ref] != oid:
            raise MirrorError(f"Mirror tag mismatch at {ref}: Gitee {observed[ref]}, GitHub {oid}.")
    if not dry_run and observed == expected:
        return observed

    # No force, deletion, wildcard, tracking refs, or auto-follow tags.
    args = ["-c", f"http.{MIRROR}.postBuffer={GITEE_POST_BUFFER}"] if remote == MIRROR else []
    args.extend(["push", "--porcelain", "--no-verify", "--atomic", "--no-follow-tags"])
    if dry_run:
        args.append("--dry-run")
    try:
        git(
            env, [*args, remote, *(f"{oid}:{ref}" for ref, oid in expected.items())],
            "Git rejected the atomic push (check HTTPS permission, ref protection, divergence or atomic support)",
            timeout=REF_READ_SECONDS if dry_run else PUSH_SECONDS,
            operation="Mirror dry run" if dry_run else "Gitee atomic push",
        )
    except GitTimeout as error:
        if dry_run:
            raise
        try:
            verified = remote_refs(env, remote, expected)
        except MirrorError:
            raise GitTimeout(f"{error} Remote refs could not be verified; no retry performed.") from None
        if verified != expected:
            raise GitTimeout(f"{error} Remote refs did not match; no retry performed.") from None
        print("Gitee push timed out, but the exact approved refs were verified; no retry performed.")
        return verified
    verified = remote_refs(env, remote, expected)
    if verified != (observed if dry_run else expected):
        raise MirrorError("Remote SHA verification failed: mirror refs changed unexpectedly.")
    return verified


def main():
    try:
        if sys.argv[1:] == ["select-release"]:
            select_release()
            return 0
        mode = os.environ.get("MIRROR_MODE")
        if mode not in ("probe", "sync"):
            raise MirrorError("Invalid mirror mode.")
        username = os.environ.get("GITEE_USERNAME", "")
        token = os.environ.get("GITEE_TOKEN", "")
        if not re.fullmatch(r"[A-Za-z0-9_.@+-]+", username) or not token:
            raise MirrorError("Configure mirror username and the Environment secret GITEE_TOKEN.")
        commit = None
        if mode == "sync":
            tag = os.environ.get("MIRROR_RELEASE_TAG", "")
            release_version(tag)
            commit = os.environ.get("MIRROR_RELEASE_COMMIT", "")
            if not OID.fullmatch(commit):
                raise MirrorError("Sync requires a verified published release commit.")
            tags = [tag]
        else:
            tags = approved_tags(Path(".github/gitee-release-tags.txt"))
        probe_https(username, token)
        with tempfile.TemporaryDirectory(prefix="sml-gitee-") as directory:
            askpass = Path(directory, "askpass")
            askpass.write_text(
                '#!/bin/sh\ncase "$1" in\n'
                '  Username*) printf "%s\\n" "$GITEE_USERNAME";;\n'
                '  Password*) printf "%s\\n" "$GITEE_TOKEN";;\n'
                '  *) exit 1;;\nesac\n',
                encoding="utf-8",
            )
            askpass.chmod(0o700)
            env = {
                "PATH": os.environ["PATH"], "HOME": directory, "LC_ALL": "C",
                "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_TERMINAL_PROMPT": "0", "GIT_ASKPASS": str(askpass),
                "GITEE_USERNAME": username, "GITEE_TOKEN": token,
            }
            verified = synchronize(
                env, MIRROR, tags, dry_run=(mode == "probe"), release_commit=commit
            )
        summary = (
            "HTTPS receive-pack authenticated; Git dry run passed; no refs changed. "
            "Actual ref-write permissions and server hooks are not proven."
            if mode == "probe" else "Gitee mirror refs match the verified release."
        )
        report = summary + "\n\n" + "\n".join(
            f"{ref} {oid}" for ref, oid in verified.items()
        )
        print(report)
        if summary_path := os.environ.get("GITHUB_STEP_SUMMARY"):
            with Path(summary_path).open("a", encoding="utf-8") as output:
                output.write(report + "\n")
    except (MirrorError, OSError, KeyError) as error:
        print(str(error) if isinstance(error, MirrorError) else "Mirror runner setup failed.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
