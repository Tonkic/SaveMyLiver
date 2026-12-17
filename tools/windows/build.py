"""Wrap a locally reviewed Windows bundle with Inno Setup; never fetch or publish."""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path
from zipfile import ZipFile


def build(bundle, digest, iscc, destination):
    bundle = bundle.resolve(strict=True)
    with bundle.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != digest:
            raise ValueError('ZIP SHA-256 mismatch')
    with ZipFile(bundle) as archive:
        manifest = json.loads(archive.read('bundle-manifest.json'))
    version = manifest['version']
    if (manifest['product'] != 'SaveMyLiver' or manifest['platform'] != 'windows-x64'
            or not re.fullmatch(r'\d+\.\d+\.\d+', version)):
        raise ValueError('unexpected Windows bundle')
    destination = destination.resolve()
    destination.mkdir(parents=True, exist_ok=True)
    target = destination / 'SaveMyLiver-Setup.exe'
    if target.exists():
        raise FileExistsError(target)
    subprocess.run([str(iscc.resolve(strict=True)), f'/DBundle={bundle}', f'/DDigest={digest}',
                    f'/DProductVersion={version}', f'/DDestination={destination}',
                    str(Path(__file__).with_name('setup.iss'))], check=True)
    return target.resolve(strict=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bundle', type=Path, required=True)
    parser.add_argument('--sha256', required=True)
    parser.add_argument('--iscc', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    print(build(args.bundle, args.sha256, args.iscc, args.output))
