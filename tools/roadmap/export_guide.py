"""Export the offline guides with the public goal DAG and DDD overview."""
import argparse
import json
from pathlib import Path

from architecture import layered_graph
from export_static import load_public_snapshot
from server import ROOT, git


FILES = (
    'user/index.html', 'developer/developer.html', 'user/guide.css',
    'developer/guide.css', 'developer/map.css', 'developer/map.js',
    'developer/dag.css', 'developer/dag.js',
    'developer/engineering.html', 'developer/engineering.js', 'developer/engineering.css',
    'assets/savemyliver-icon.png', 'assets/savemyliver-avatar.png',
)
MARKER = '<script type="application/json" id="map-data">{}</script>'


def render_developer(template, graph, revision, goals):
    if template.count(MARKER) != 1:
        raise ValueError('Expected exactly one guide map placeholder')
    # Never embed commits, prompt history or local workbench state.
    fields = ('id', 'title') if graph else ('id', 'title', 'feature', 'deps', 'status')
    data = dict(graph, revision=revision, goals=[{k: g.get(k, '') for k in fields} for g in goals])
    encoded = json.dumps(data, ensure_ascii=False, separators=(',', ':')).replace('<', r'\u003c')
    return template.replace(MARKER, MARKER.replace('{}', encoded))


def export_guide(out):
    docs = ROOT / 'docs'
    out = Path(out).resolve()
    if out == docs or docs in out.parents:
        raise ValueError('Choose an output directory outside the source docs')
    revision = git('rev-parse', 'HEAD').strip()
    goals = load_public_snapshot()['goals']
    graph = layered_graph(goals)
    for name in FILES:
        source = docs / name
        target = out / name
        if source.resolve() != source or target.resolve() != target:
            raise ValueError(f'Unexpected redirected guide path: {name}')
        target.parent.mkdir(parents=True, exist_ok=True)
        if name in ('developer/developer.html', 'developer/engineering.html'):
            layout = graph if name == 'developer/developer.html' else {}
            html = render_developer(source.read_text(encoding='utf-8'), layout, revision, goals)
            target.write_text(html, encoding='utf-8')
        else:
            target.write_bytes(source.read_bytes())


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', required=True, type=Path, help='Output directory, e.g. site/docs')
    export_guide(parser.parse_args().out)
