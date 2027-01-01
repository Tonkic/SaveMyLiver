"""Export the offline guides with the same source map as the public roadmap."""
import argparse
import json
from pathlib import Path

from server import ROOT, architecture, git


FILES = (
    'guide/index.html', 'guide/developer.html', 'guide/guide.css', 'guide/map.css', 'guide/map.js',
    'assets/savemyliver-icon.png', 'assets/savemyliver-avatar.png',
)
MARKER = '<script type="application/json" id="map-data">{}</script>'


def render_developer(template, graph, revision):
    if template.count(MARKER) != 1:
        raise ValueError('Expected exactly one guide map placeholder')
    # Never embed commits, prompt history or local workbench state.
    data = {key: graph[key] for key in ('modules', 'edges', 'contracts', 'flow')}
    data['revision'] = revision
    encoded = json.dumps(data, ensure_ascii=False, separators=(',', ':')).replace('<', r'\u003c')
    return template.replace(MARKER, MARKER.replace('{}', encoded))


def export_guide(out):
    docs = ROOT / 'docs'
    out = Path(out).resolve()
    if out == docs or docs in out.parents:
        raise ValueError('Choose an output directory outside the source docs')
    revision = git('rev-parse', 'HEAD').strip()
    graph = architecture()
    if git('diff', '--name-only', revision, '--', 'src'):
        raise ValueError('Guide links require a clean tracked src tree')
    for name in FILES:
        source = docs / name
        target = out / name
        if source.resolve() != source or target.resolve() != target:
            raise ValueError(f'Unexpected redirected guide path: {name}')
        target.parent.mkdir(parents=True, exist_ok=True)
        if name == 'guide/developer.html':
            html = render_developer(source.read_text(encoding='utf-8'), graph, revision)
            target.write_text(html, encoding='utf-8')
        else:
            target.write_bytes(source.read_bytes())


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', required=True, type=Path, help='Output directory, e.g. site/docs')
    export_guide(parser.parse_args().out)
