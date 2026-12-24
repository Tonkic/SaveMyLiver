"""Check explicit Rust module references, not a compiler or a roadmap dependency graph."""
from __future__ import annotations

import argparse
from pathlib import Path
import re

# Existing reciprocal references only. Delete an entry when either direction disappears.
EXISTING = {
    ('admin', 'window'), ('channel', 'window'),
    ('community', 'plugins'), ('event', 'modules'),
    ('guides', 'packs'), ('modules', 'packs'), ('monitor', 'repair'),
    ('monitor', 'vision'), ('packs', 'plugins'),
    ('packs', 'repair'), ('plugins', 'repair'), ('repair', 'window'),
}
# Keep offsets for diagnostics. Ignore examples embedded in comments and literals.
NON_CODE = re.compile(r'//[^\n]*|/\*.*?\*/|(?:br|r)(\#*)".*?"\1|"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\\n])\'', re.S)
TOKENS = re.compile(r'\w+|[{},;]')
PATH = re.compile(r'\b(crate|(?:super\s*::\s*)*super)\s*::\s*(?:r#)?(\w+|\{)')


def references(text, depth=1):
    code = NON_CODE.sub(lambda m: ' ' * len(m[0]), text)
    for match in PATH.finditer(code):
        if match[1] != 'crate' and match[1].count('super') != depth:
            continue  # The path still refers to a parent inside this module.
        if match[2] != '{':
            yield match[2], text.count('\n', 0, match.start()) + 1
            continue
        # Only the top-level items in use crate::{a::{b, c}, d as alias}.
        nesting, first = 1, True
        for item in TOKENS.finditer(code, match.end()):
            token = item[0]
            if token == '{':
                nesting += 1
            elif token == '}':
                nesting -= 1
                if not nesting:
                    break
            elif token == ';':
                break
            elif nesting == 1:
                if first and token != ',':
                    yield token, text.count('\n', 0, item.start()) + 1
                first = token == ','


def scan(src, *, paths=None):
    edges = {}
    paths = sorted(src.rglob('*.rs') if paths is None else paths)
    modules = {p.relative_to(src).with_suffix('').parts[0] for p in paths}
    for path in paths:
        rel = path.relative_to(src)
        owner = rel.with_suffix('').parts[0]
        depth = len(rel.parts) - int(path.name == 'mod.rs')
        for target, line in references(path.read_text(encoding='utf-8'), depth):
            if owner != target and target in modules:
                edges.setdefault((owner, target), f'src/{rel.as_posix()}:{line}')
    return edges


def violations(edges, existing=EXISTING):
    pairs = {(a, b) for a, b in edges if a < b and (b, a) in edges}
    for a, b in sorted(pairs - existing):
        yield f'new reciprocal dependency {a} <-> {b}: {edges[a, b]}, {edges[b, a]}'
    for a, b in sorted(existing - pairs):
        yield f'remove obsolete exception: {a} <-> {b}'
    for (a, b), where in edges.items():
        if ((b == 'desktop' and a != 'main') or (a == 'update_gate' and b != 'packs')
                or (b == 'window' and a in {'analysis', 'frames', 'vision'})
                or (a == 'ocr_onnx' and b == 'recognition')
                or a in {'anchors', 'ocr_text'}):
            yield f'{where}: forbidden dependency {a} -> {b}'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--show', action='store_true', help='list references with the first source location')
    args = parser.parse_args()
    edges = scan(Path(__file__).resolve().parents[1] / 'src')
    if args.show:
        for (a, b), where in sorted(edges.items()):
            print(f'{a} -> {b}  {where}')
    errors = list(violations(edges))
    if errors:
        raise SystemExit('\n'.join(errors))
    print(f'Architecture OK: {len(edges)} explicit edges; {len(EXISTING)} known reciprocal pairs.')


if __name__ == '__main__':
    main()
