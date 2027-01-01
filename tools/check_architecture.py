"""Check explicit Rust module references, not a compiler or a roadmap dependency graph."""
from __future__ import annotations

import argparse
from collections import defaultdict, deque
from pathlib import Path
import re

# Existing reciprocal references only. Delete an entry when either direction disappears.
EXISTING = {
    ('community', 'plugins'), ('guides', 'packs'), ('monitor', 'repair'),
    ('monitor', 'vision'), ('packs', 'plugins'),
    ('packs', 'repair'), ('plugins', 'repair'),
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


def _graph(edges):
    graph = defaultdict(list)
    for source, target in sorted(edges):
        graph[source].append(target)
    return graph


def _path(graph, start, targets, *, skip_direct=False):
    """Shortest explicit path, with deterministic tie breaking."""
    pending = deque([(start,)])
    seen = {start}
    while pending:
        path = pending.popleft()
        for nxt in graph.get(path[-1], ()):
            if nxt in seen or (skip_direct and len(path) == 1 and nxt in targets):
                continue
            if nxt in targets:
                return path + (nxt,)
            seen.add(nxt)
            pending.append(path + (nxt,))
    return None


def cycles(edges):
    """One shortest return per edge, not an exponential list of all simple cycles."""
    graph = _graph(edges)
    witnesses = set()
    for source, target in edges:
        path = _path(graph, target, {source}, skip_direct=True)
        if path:
            pivot = path.index(min(path))
            ring = path[pivot:] + path[:pivot]
            witnesses.add(ring + ring[:1])
    return sorted(witnesses)


def describe_path(path, edges):
    return ' -> '.join(path) + ': ' + ', '.join(edges[a, b] for a, b in zip(path, path[1:]))


# Do not grandfather indirect routes through a new adapter.
MODEL_BOUNDARY = {'packs', 'bundle', 'plugins', 'window', 'yomori', 'dispatch', 'targets',
                  'admin', 'channel', 'scripts', 'repair', 'service', 'desktop', 'frames', 'gpu', 'exploration'}
NO_WINDOW = {'admin', 'channel', 'repair', 'targets', 'frames', 'vision', 'analysis'}
LEAVES = {'anchors', 'ocr_text', 'window_identity', 'queue', 'dispatch', 'local_paths',
          'exploration_evidence', 'input_control'}


def violations(edges, existing=EXISTING):
    pairs = {(a, b) for a, b in edges if a < b and (b, a) in edges}
    for a, b in sorted(pairs - existing):
        yield f'new reciprocal dependency {a} <-> {b}: {edges[a, b]}, {edges[b, a]}'
    for a, b in sorted(existing - pairs):
        yield f'remove obsolete exception: {a} <-> {b}'
    for (a, b), where in edges.items():
        if ((b == 'desktop' and a != 'main') or (a == 'update_gate' and b != 'local_paths')
                or (a in {'window', 'scripts', 'frames'} and b == 'exploration')
                or (a == 'targets' and b not in {'frames', 'local_paths', 'queue'})
                or (a == 'ocr_onnx' and b not in {'ocr_text', 'local_paths'})
                or (a == 'window_delivery' and b != 'input_control')
                or (b == 'window_delivery' and a != 'native_host')
                or a in LEAVES):
            yield f'{where}: forbidden dependency {a} -> {b}'
    graph = _graph(edges)
    for owner in sorted(NO_WINDOW | {'event', 'modules', 'demonstration'}):
        blocked = {'window'} if owner in NO_WINDOW else MODEL_BOUNDARY
        path = _path(graph, owner, blocked | ({'modules'} if owner == 'event' else set()))
        if path:
            yield 'forbidden dependency ' + describe_path(path, edges)
    # Known reciprocal edges are already checked above. Removing them must leave a DAG.
    for path in cycles({edge: loc for edge, loc in edges.items() if edge[::-1] not in edges}):
        yield 'multi-hop cycle ' + describe_path(path, edges)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--show', action='store_true', help='list references with the first source location')
    args = parser.parse_args()
    edges = scan(Path(__file__).resolve().parents[1] / 'src')
    if args.show:
        for (a, b), where in sorted(edges.items()):
            print(f'{a} -> {b}  {where}')
        for path in cycles(edges):
            print('cycle: ' + describe_path(path, edges))
    errors = list(violations(edges))
    if errors:
        raise SystemExit('\n'.join(errors))
    print(f'Architecture OK: {len(edges)} explicit edges; {len(EXISTING)} known reciprocal pairs; '
          f'{len(cycles(edges))} multi-hop witnesses.')


if __name__ == '__main__':
    main()
