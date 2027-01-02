"""Check explicit Rust module references, not a compiler or a roadmap dependency graph."""
from __future__ import annotations

import argparse
from collections import defaultdict, deque
from pathlib import Path
import re

# No historical exceptions remain. Tests can pass a synthetic baseline explicitly.
EXISTING: set[tuple[str, str]] = set()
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
NO_WINDOW = {'admin', 'channel', 'binding', 'scripts', 'repair', 'targets', 'frames', 'vision', 'analysis'}
LEAVES = {'anchors', 'ocr_text', 'window_identity', 'queue', 'dispatch', 'local_paths',
          'exploration_evidence', 'input_control', 'daily', 'steering'}

# Production rules may only read these types/helpers or the local port declarations.
# Target names are intentionally independent of the diagram's display groups.
POLICIES = {
    'modules/execution.rs': {'Cursor', 'event'},
    'native_host/batch.rs': {'backend', 'script_engine', 'session_agent'},
    'window/observe.rs': {'geometry', 'anchors', 'frames', 'recognition', 'analysis'},
    'window/geometry.rs': {'recognition'},
    'window/native/preview.rs': {'event', 'modules', 'session_agent'},
    'window/native/guided.rs': {'entry', 'event', 'modules', 'session_agent'},
    'window/native/direction.rs': {'guided', 'recognition', 'session_agent'},
    'scripts/providers/watch.rs': set(),
    'channel/selection.rs': set(),
    'channel/readiness.rs': {'frames', 'queue'},
    'binding.rs': {'channel', 'frames', 'targets'},
    'binding/probe.rs': {'Inventory', 'frames', 'window_identity'},
    'daily.rs': set(), 'steering.rs': set(),
    'modules/activity.rs': {'Program'},
    'modules/scene.rs': {'event', 'anchors', 'recognition'},
    'service/ports.rs': {'bundle'},
    'service/catalog.rs': {'ports', 'event', 'modules', 'queue'},
    'service/research.rs': {'ports'}, 'service/sessions.rs': {'ports'},
    'service/handoff.rs': {'ports', 'queue'}, 'service/upgrade.rs': set(),
    'service/author.rs': {'bundle', 'queue'}, 'service/takeover.rs': {'queue'},
    'service/routing.rs': {'backend', 'queue', 'local_paths'},
    'service/routing/scripts.rs': {'BackendKind', 'Route', 'only', 'pin', 'queue'},
}
NAVIGATION = {'window/align.rs', 'window/navigate.rs', 'window/tracking.rs'}


def production_code(text):
    """Mask literals and inline test modules, retaining diagnostic line numbers."""
    def mask(value):
        return re.sub(r'[^\n]', ' ', value)
    code = NON_CODE.sub(lambda m: mask(m[0]), text)
    for match in re.finditer(r'#\[cfg\(test\)\]\s*mod\s+\w+\s*\{', code):
        nesting = 1
        for i in range(match.end(), len(code)):
            nesting += (code[i] == '{') - (code[i] == '}')
            if nesting == 0:
                code = code[:match.start()] + mask(code[match.start():i+1]) + code[i+1:]
                break
    return code


def policy_violations(owner, text):
    code = production_code(text)
    if owner in NAVIGATION:
        # Catch both grouped sibling imports and qualified calls via the parent.
        for match in re.finditer(r'\b(?:align|navigate)\s*::|\b(?:super|window)\s*::\s*(?:align|navigate)\b', code):
            line = code.count('\n', 0, match.start()) + 1
            yield f'src/{owner}:{line}: navigation must use shared capabilities'
        return
    allowed = POLICIES[owner]
    # These adapters share data types with a more powerful API, not its operations.
    restricted = {
        'window/observe.rs': r'\b(?:with_source(?:_opts)?|next_with_lease|reopen_after_input|Source)\b',
        'window/native/preview.rs': r'\b(?:ControlFrame|Input|agent_request|dispatch_once)\b',
        'window/native/guided.rs': r'\b(?:Request|ControlFrame|agent_request|dispatch_once|MoveRelative)\b',
        'window/native/direction.rs': r'\b(?:Request|ControlFrame|agent_request|dispatch_once|MoveRelative)\b',
        'service/author.rs': r'\b(?:Engine|agent_request|register_program|commit_program|Command|CreateProcessW)\b',
        'modules/execution.rs': r'\b(?:Instant|SystemTime|thread|sleep)\b',
        'native_host/batch.rs': r'\b(?:Engine|Store|Request|Handler|agent_request|AgentScripts|Command|thread|sleep)\b',
    }
    if owner in restricted and (match := re.search(restricted[owner], code)):
        line = code.count('\n', 0, match.start()) + 1
        yield f'src/{owner}:{line}: forbidden capability {match[0]}'
    # Normalize relative paths so that grouped imports and aliases use the same parser.
    normalized = re.sub(r'\b(?:super\s*::\s*)+', 'crate::', code)
    for target, line in references(normalized):
        if target not in allowed:
            yield f'src/{owner}:{line}: forbidden policy dependency on {target}'
    for match in re.finditer(r'\b(?:fs|net|process|windows|reqwest|Local)\s*::|\b(?:super|crate)\s*::\s*\*', code):
        line = code.count('\n', 0, match.start()) + 1
        yield f'src/{owner}:{line}: direct infrastructure or wildcard import in policy'
    for target, line in references(re.sub(r'\bstd\s*::', 'crate::', code)):
        if target in {'fs', 'net', 'process'}:
            yield f'src/{owner}:{line}: system access in policy: {target}'


def check_policies(src):
    for owner in sorted(POLICIES.keys() | NAVIGATION):
        path = src / owner
        parent = src / ('main.rs' if path.parent == src else path.parent.relative_to(src).as_posix() + '.rs')
        if not parent.is_file() and path.parent != src:
            parent = path.parent / 'mod.rs'
        if not path.is_file() or not parent.is_file() or not re.search(rf'\bmod\s+{path.stem}\s*;', production_code(parent.read_text(encoding='utf8'))):
            yield f'src/{owner}: missing policy or module declaration in {parent.name}'
            continue
        yield from policy_violations(owner, path.read_text(encoding='utf8'))


def violations(edges, existing=EXISTING):
    pairs = {(a, b) for a, b in edges if a < b and (b, a) in edges}
    for a, b in sorted(pairs - existing):
        yield f'new reciprocal dependency {a} <-> {b}: {edges[a, b]}, {edges[b, a]}'
    for a, b in sorted(existing - pairs):
        yield f'remove obsolete exception: {a} <-> {b}'
    for (a, b), where in edges.items():
        if ((b == 'desktop' and a != 'main') or (a == 'update_gate' and b != 'local_paths')
                or (a in {'window', 'scripts', 'frames'} and b == 'exploration')
                or (a == 'exploration' and b in {'window', 'plugins', 'scripts', 'repair', 'yomori'})
                or (a == 'window' and b in {'ocr_onnx', 'admin'})
                or (a in {'scripts', 'monitor', 'native_host', 'vision', 'channel', 'yomori'} and b == 'repair')
                or (a == 'journal' and b not in {'local_paths', 'queue'})
                or (a == 'packs' and b not in {'local_paths', 'modules', 'queue'})
                or (a == 'local_state' and b not in {'local_paths', 'dispatch'})
                or (a == 'targets' and b not in {'frames', 'local_paths', 'queue'})
                or (a == 'ocr_onnx' and b not in {'ocr_text', 'local_paths'})
                or (a == 'script_engine' and b not in {'backend', 'local_paths', 'queue', 'system_resources'})
                or (a == 'native_session' and b not in {'backend', 'dispatch', 'local_paths', 'session_agent', 'update_gate'})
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
    src = Path(__file__).resolve().parents[1] / 'src'
    edges = scan(src)
    if args.show:
        for (a, b), where in sorted(edges.items()):
            print(f'{a} -> {b}  {where}')
        for path in cycles(edges):
            print('cycle: ' + describe_path(path, edges))
    errors = [*violations(edges), *check_policies(src)]
    if errors:
        raise SystemExit('\n'.join(errors))
    print(f'Architecture OK: {len(edges)} explicit edges; {len(EXISTING)} known reciprocal pairs; '
          f'{len(cycles(edges))} multi-hop witnesses.')


if __name__ == '__main__':
    main()
