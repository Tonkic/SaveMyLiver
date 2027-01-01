import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import export_guide as guide


class GuideTest(unittest.TestCase):
    def test_export_only_public_guide_files_and_real_architecture(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            guide.export_guide(out)
            self.assertEqual({p.relative_to(out).as_posix() for p in out.rglob('*') if p.is_file()},
                             set(guide.FILES))
            page = (out / 'guide/developer.html').read_text(encoding='utf-8')
            graph = json.loads(page.split('id="map-data">', 1)[1].split('</script>', 1)[0])
            self.assertEqual(graph.pop('revision'), guide.git('rev-parse', 'HEAD').strip())
            roadmap = guide.architecture()
            self.assertEqual(graph, {k: roadmap[k] for k in ('modules', 'edges', 'contracts', 'flow')})
            self.assertIn('queue', graph['modules'])
            ids = {rule['id'] for rule in graph['contracts']}
            self.assertTrue(graph['flow'] and all(step['contract'] in ids for step in graph['flow']))
            self.assertIn('href="developer.html"', (out / 'guide/index.html').read_text(encoding='utf-8'))
            self.assertIn('href="index.html"', page)

    def test_no_script_breakout_or_extra_payload(self):
        graph = dict(modules=['</script><script>'], edges=[], contracts=[], flow=[], prompts=['private'])
        page = guide.render_developer(guide.MARKER, graph, 'abc')
        self.assertEqual(page.count('</script>'), 1)
        self.assertNotIn('private', page)
        with self.assertRaises(ValueError):
            guide.render_developer('', graph, 'abc')

    def test_reject_overwrite_and_drifted_source_links(self):
        with self.assertRaises(ValueError):
            guide.export_guide(guide.ROOT / 'docs')
        with tempfile.TemporaryDirectory() as folder, patch.object(guide, 'git', side_effect=['abc', 'src/window.rs']):
            with self.assertRaisesRegex(ValueError, 'clean tracked src'):
                guide.export_guide(folder)
            self.assertEqual(list(Path(folder).iterdir()), [])
