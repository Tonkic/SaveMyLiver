"""Check an SRA installation using its query-only CLI, without opening a game."""

import argparse
import json
import os
import re
import subprocess
from pathlib import Path


def inspect_install(main: Path, python: Path) -> dict:
    python = python.absolute()
    if not python.is_file():
        raise ValueError('configured SRA interpreter is missing')
    main = main.resolve(strict=True)
    if main.name != 'main.py' or not (main.parent / 'SRACore' / '__main__.py').is_file():
        raise ValueError('expected an SRA source installation')

    def query(*args):
        result = subprocess.run(
            [str(python), str(main), *args], cwd=main.parent,
            capture_output=True, encoding='utf-8', errors='replace', timeout=10,
            env={**os.environ, 'PYTHONIOENCODING': 'utf-8'}, check=True,
        )
        return result.stdout.strip()

    version = query('--version')
    if not re.fullmatch(r'\d+(?:\.\d+)+(?:[-+\w.]*)', version):
        raise ValueError('SRA did not return a version')
    exe = Path(query('where'))
    if not exe.is_absolute() or not exe.samefile(python):
        raise ValueError('SRA reported a different interpreter')
    directories = {}
    for key in ('configs', 'logs'):
        path = Path(query('where', key))
        if not path.is_absolute():
            raise ValueError(f'SRA returned no absolute {key} path')
        directories[key] = {'path': str(path), 'exists': path.is_dir()}
    return {'version': version, 'python': str(exe), 'directories': directories}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('sra_main', type=Path)
    parser.add_argument('python', type=Path)
    args = parser.parse_args()
    print(json.dumps(inspect_install(args.sra_main, args.python), ensure_ascii=True))
