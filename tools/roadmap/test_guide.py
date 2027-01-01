import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import export_guide as guide


class GuideTest(unittest.TestCase):
    def test_export_only_public_guide_files_and_real_layer_graph(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            guide.export_guide(out)
            self.assertEqual({p.relative_to(out).as_posix() for p in out.rglob('*') if p.is_file()},
                             set(guide.FILES))
            page = (out / 'developer/developer.html').read_text(encoding='utf-8')
            graph = json.loads(page.split('id="map-data">', 1)[1].split('</script>', 1)[0])
            self.assertEqual(graph.pop('revision'), guide.git('rev-parse', 'HEAD').strip())
            roadmap = guide.architecture()
            self.assertEqual(graph, roadmap['layerGraph'])
            self.assertEqual([layer['id'] for layer in graph['layers']],
                             ['business', 'abstraction', 'implementation'])
            layers = {node['id']: node['layer'] for node in graph['nodes']}
            self.assertTrue(all(layers[e['source']] != layers[e['target']] for e in graph['edges']))
            self.assertIn('href="../developer/developer.html"', (out / 'user/index.html').read_text(encoding='utf-8'))
            self.assertIn('href="../user/index.html"', page)

    def test_no_script_breakout_or_extra_payload(self):
        graph = dict(layers=[], nodes=['</script><script>'], edges=[])
        page = guide.render_developer(guide.MARKER, {'layerGraph': graph}, 'abc')
        self.assertEqual(page.count('</script>'), 1)
        self.assertNotIn('private', page)
        with self.assertRaises(ValueError):
            guide.render_developer('', {'layerGraph': graph}, 'abc')

    def test_reject_overwrite_and_drifted_source_links(self):
        with self.assertRaises(ValueError):
            guide.export_guide(guide.ROOT / 'docs')
        with tempfile.TemporaryDirectory() as folder, patch.object(guide, 'git', side_effect=['abc', 'src/window.rs']):
            with self.assertRaisesRegex(ValueError, 'clean tracked src'):
                guide.export_guide(folder)
            self.assertEqual(list(Path(folder).iterdir()), [])
