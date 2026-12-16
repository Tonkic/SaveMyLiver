"""Wrap an already-built Windows release, without changing or publishing its files."""

import argparse
import hashlib
import json
import re
import shutil
import stat
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, BadZipFile, ZipFile, ZipInfo

LIMIT = 100_000_000
INSTALLER = "Install-SaveMyLiver.ps1"
CHECKSUMS = "SHA256SUMS.txt"
README = "INSTALL.zh-CN.txt"
CATALOG = "windows-x64.candidate.json"
VERSION = re.compile(r"v[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}(?:-preview\.[1-9][0-9]{0,5})?")
COMMIT = re.compile(r"[a-f0-9]{40}")


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def describe(path, maximum):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= maximum:
        raise ValueError(f"not a regular file within the size limit: {path.name}")
    return {"filename": path.name, "size": info.st_size, "sha256": digest(path)}


def write_info(name):
    # Fixed timestamps and permissions make packaging repeatable on the same build tools.
    info = ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
    info.create_system = 3
    info.external_attr = 0o100644 << 16
    info.compress_type = ZIP_DEFLATED
    return info


def _unique_json_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate field in Windows bundle manifest: {key!r}")
        result[key] = value
    return result


def _native_metadata(path, commit, base_version):
    with ZipFile(path) as archive:
        files = archive.infolist()
        # Older trial ZIPs predate the distribution field. Check the actual
        # contents as well so a missing marker cannot publish a private model.
        if any("pets/dafeiyu/" in item.filename.replace("\\", "/").casefold() for item in files):
            raise ValueError("local-only pet assets cannot enter an offline release")
        if len({member.filename for member in files}) != len(files):
            raise ValueError("duplicate members in the Windows runtime ZIP")
        for required in ("bundle-manifest.json", "runtime/python.exe", "savemyliver-hud.exe"):
            item = archive.getinfo(required)
            if item.is_dir() or item.file_size == 0:
                raise ValueError(f"invalid Windows ZIP member: {required}")
        entry = archive.getinfo("bundle-manifest.json")
        if entry.file_size > 2_000_000:
            raise ValueError("Windows bundle manifest is oversized")
        metadata = json.loads(archive.read(entry), object_pairs_hook=_unique_json_object)
    if (not isinstance(metadata, dict) or metadata.get("product") != "SaveMyLiver"
            or type(metadata.get("schema_version")) is not int or metadata["schema_version"] != 1):
        raise ValueError("unsupported SaveMyLiver Windows bundle manifest")
    if metadata.get("distribution", "public") != "public":
        raise ValueError("local-only Windows bundles cannot enter an offline release")
    if metadata.get("version") != base_version:
        raise ValueError("Windows runtime version does not match the requested release")
    if metadata.get("source_revision") != commit or metadata.get("platform") != "windows-x64":
        raise ValueError("Windows runtime platform or build commit does not match")


def _instructions(version, bundle):
    block = f"""护肝酱 {version} | Windows x64 离线安装

1. 从可信的官方发行清单独立取得整个离线包的 SHA-256，并用 Get-FileHash 校验；不要只信包内的 SHA256SUMS.txt。
2. 核对后把外层解压到普通用户的本机空目录。不要解压内层运行 ZIP，不需要联网、Git、全局 Python、CUDA 或开发工具。
3. 用 Get-FileHash 查看安装脚本及运行 ZIP 的 SHA-256，对照 SHA256SUMS.txt，并审阅本地安装脚本。
4. 在同一目录打开普通用户 PowerShell 运行以下命令：

.\\{INSTALLER} -ZipPath '.\\{bundle['filename']}' -Sha256 '{bundle['sha256']}' -LaunchHud

已安装本机 Pi 且同意更新 MCP/技能配置时，才追加 -ConfigurePi。Pi、Yomori、游戏不随包提供。
不必修改全局执行策略。若遇拦截，核对来源和组织策略。不要执行活动中的陌生命令。
"""
    return block.replace("\n", "\r\n").encode("utf-8-sig")


def _same_as_expected(expected, version, commit, installer, bundle):
    if expected.stat().st_size > 1_000_000:
        raise ValueError("trusted input manifest exceeds size limit")
    cat = json.loads(expected.read_bytes())
    if cat.get("schema_version") != 1:
        raise ValueError("unsupported trusted input manifest")
    found = [row for row in cat["releases"] if row["version"] == version]
    if (len(found) != 1 or found[0]["commit"] != commit
            or found[0]["installer"] != installer or found[0]["bundle"] != bundle):
        raise ValueError("input files do not match the trusted release manifest")


def build(runtime, installer, version, commit, output, expected=None):
    if not VERSION.fullmatch(version) or not COMMIT.fullmatch(commit):
        raise ValueError("specify the exact version tag and 40-character build commit")
    if installer.name != INSTALLER:
        raise ValueError("expected the original Install-SaveMyLiver.ps1")
    base_version = version[1:].split("-")[0]
    if runtime.name != f"SaveMyLiver-{base_version}-{commit[:12]}-windows-x64.zip":
        raise ValueError("runtime filename must match the staged version and its build commit")
    script, bundle = describe(installer, 2_000_000), describe(runtime, LIMIT)
    _native_metadata(runtime, commit, base_version)
    if expected:
        _same_as_expected(expected, version, commit, script, bundle)
    dest = f"SaveMyLiver-{version}-offline-x64.zip"
    names = (dest, dest + ".sha256", CATALOG)
    output.mkdir(parents=True, exist_ok=True)
    if any((output / name).exists() or (output / name).is_symlink() for name in names):
        raise ValueError("refusing to replace existing release candidates")
    sums = "".join(f"{asset['sha256']}  {asset['filename']}\n" for asset in (script, bundle))
    with tempfile.TemporaryDirectory(prefix=".sml-offline-", dir=output) as tmp:
        stage = Path(tmp)
        target = stage / dest
        with ZipFile(target, "x", compresslevel=6) as archive:
            for path in (installer, runtime):
                with path.open("rb") as source, archive.open(write_info(path.name), "w") as member:
                    shutil.copyfileobj(source, member, length=256 * 1024)
            archive.writestr(write_info(CHECKSUMS), sums.encode("ascii"))
            archive.writestr(write_info(README), _instructions(version, bundle))
        outer = describe(target, LIMIT)
        with ZipFile(target) as archive:
            for asset in (script, bundle):
                with archive.open(asset["filename"], "r") as f:
                    if hashlib.file_digest(f, "sha256").hexdigest() != asset["sha256"]:
                        raise ValueError("input changed while producing the offline package")
        catalog = {"schema_version": 1, "releases": [{
            "version": version, "channel": "preview" if "-preview." in version else "stable",
            "commit": commit, "installer": script, "bundle": bundle, "offline_package": outer,
            "sources": {"github": None, "gitee": None, "lanzou": None},
        }]}
        (stage / names[1]).write_text(f"{outer['sha256']}  {dest}\n", encoding="ascii", newline="\n")
        (stage / CATALOG).write_text(json.dumps(catalog, indent=2) + "\n", encoding="utf-8", newline="\n")
        # Exclusive creation, including if another producer began after preflight.
        written = []
        try:
            for name in names:
                with (stage / name).open("rb") as source, (output / name).open("xb") as handle:
                    written.append(output / name)
                    shutil.copyfileobj(source, handle, length=256 * 1024)
        except BaseException:
            for path in written:
                path.unlink(missing_ok=True)
            raise
    return output / dest


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--installer", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--expected-manifest", type=Path)
    args = parser.parse_args(argv)
    try:
        result = build(args.runtime, args.installer, args.version, args.commit, args.output_dir,
                       args.expected_manifest)
    except (ValueError, BadZipFile, OSError, KeyError, TypeError) as error:
        parser.exit(1, f"Offline packaging stopped: {error}\n")
    print(result)


if __name__ == "__main__":
    main()
