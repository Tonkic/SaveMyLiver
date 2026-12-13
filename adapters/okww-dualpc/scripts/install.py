"""Prepare a new, unshared local trial. Never start a task or update an installation."""
import argparse
import hashlib
import json
import re
import shutil

from stage import OUT, PIN, ROOT


def sha(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--channel', required=True)
    p.add_argument('--name', required=True)
    p.add_argument('--copy-teams', action='store_true', help='Import readable local custom teams')
    p.add_argument('--port', type=int, default=23100)
    args = p.parse_args()
    if not re.fullmatch('[a-f0-9]{8}', args.channel) or not args.name.strip() or not 0 < args.port <= 65535:
        p.error('Expected exact channel ID, display name and port')
    official = ROOT / 'third_party/OKWW-DualPC-beta175'
    if sha(official / 'OKWW-DualPC-Native-Dev.exe') != PIN['officialExeSha256']:
        raise ValueError('Wrong official runtime')
    exe = OUT / 'build/OKWW-DualPC-Yomori.exe'
    digest = sha(exe)
    trial = OUT / 'dist' / f'beta175-{digest[:12]}'
    trial.mkdir(parents=True, exist_ok=False)
    for dll in official.glob('*.dll'):
        shutil.copy2(dll, trial)
    for name in ('LICENSE.txt', 'THIRD-PARTY-DUALPC.md', 'ENVIRONMENT.json'):
        shutil.copy2(official / name, trial)
    for name in ('assets', 'generic', 'icons', 'imageformats', 'licenses', 'native', 'networkinformation',
                 'platforms', 'styles', 'tls', 'workshop-engine',
                 'native-full-data/workshop-library'):
        shutil.copytree(official / name, trial / name, ignore=shutil.ignore_patterns('__pycache__', '*.pyc'))
    data = trial / 'native-full-data'
    if args.copy_teams:
        teams = 'native-full-data/configs-dualpc/custom_teams'
        shutil.copytree(official / teams, trial / teams)
    catalog = official / 'native-full-data/native-script-catalog.json'
    if catalog.exists():
        shutil.copy2(catalog, data)
    target = {'port': args.port, 'name': args.name, 'channel': args.channel, 'process': 'Client-Win64-Shipping.exe'}
    (data / 'yomori.json').write_text(json.dumps(target, indent=2), encoding='utf-8')
    (trial / 'trial.json').write_text(json.dumps({'commit': PIN['commit'], 'sha256': digest}, indent=2))
    shutil.copy2(exe, trial)
    if sha(trial / exe.name) != digest:
        raise ValueError('Copy failed')
    print(trial / exe.name)


if __name__ == '__main__':
    main()
