import json
import shutil
import subprocess
from pathlib import Path
import tempfile
import unittest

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
            from export_static import load_public_snapshot
            goals = load_public_snapshot()['goals']
            self.assertEqual(graph.pop('goals'), [{k: goal[k] for k in ('id', 'title')} for goal in goals])
            self.assertNotIn('data-mode=', page)
            self.assertIn('href="engineering.html"', page)
            project = (out / 'developer/engineering.html').read_text(encoding='utf-8')
            plan = json.loads(project.split('id="map-data">', 1)[1].split('</script>', 1)[0])
            self.assertEqual(set(plan), {'revision', 'goals'})
            self.assertEqual(plan['goals'], [{k: g.get(k, '') for k in ('id','title','feature','deps','status')} for g in goals])
            self.assertNotIn('dag.js', project)
            self.assertIn('engineering.js', project)
            self.assertEqual(graph, guide.layered_graph(goals))
            self.assertIn('dag.js', page)
            self.assertIn('dag.css', page)
            self.assertNotIn('prompts', page)
            self.assertEqual([layer['id'] for layer in graph['layers']],
                             ['business', 'abstraction', 'implementation'])
            layers = {node['id']: node['layer'] for node in graph['nodes']}
            self.assertTrue(all(layers[e['source']] != layers[e['target']] for e in graph['edges']))
            self.assertIn('href="../developer/developer.html"', (out / 'user/index.html').read_text(encoding='utf-8'))
            self.assertIn('href="../user/index.html"', page)

    @unittest.skipUnless(shutil.which('node'), 'requires Node for the shared browser planner')
    def test_engineering_stages_do_not_use_architecture_or_related_prompts(self):
        planner = guide.ROOT / 'docs/developer/engineering.js'
        cases = '''
const assert = require('node:assert/strict');
const step = (id, deps, feature='X') => ({id, title:id, deps, feature, related:['other']});
const goals=[step('end',['a','b','base']),step('other',[],'Z'),step('b',['base']),
             step('a',['base']),step('base',[],'Y'),step('extra',[])];
const plan=engineeringPlan(goals,'goal:end');
assert.deepEqual(plan.stages.map(row=>row.map(g=>g.id)),[['base'],['b','a'],['end']]);
assert.equal(plan.edges.length,5);
assert.ok(plan.edges.every(e=>plan.rank.get(e.source)<plan.rank.get(e.target)));
assert.deepEqual([...engineeringPlan(goals,'feature:X').own],['end','b','a','extra']);
assert.equal(engineeringPlan(goals,'feature:X').items.length,5);
assert.equal(engineeringPlan(goals).items.length,6);
assert.throws(()=>engineeringPlan([step('a',['b']),step('b',['a'])]),/循环/);
assert.throws(()=>engineeringPlan([step('a',['missing'])]),/前置/);
'''
        subprocess.run(['node', '-'], input=(planner.read_text(encoding='utf-8')+cases).encode(),
                       check=True, timeout=15)

    def test_no_script_breakout_or_extra_payload(self):
        graph = dict(layers=[], nodes=[], edges=[])
        goals = [dict(id='test', title='</script><script>', deps=[], status='开发中', note='private')]
        page = guide.render_developer(guide.MARKER, graph, 'abc', goals)
        self.assertNotIn('revision', graph)
        self.assertEqual(page.count('</script>'), 1)
        self.assertNotIn('private', page)
        with self.assertRaises(ValueError):
            guide.render_developer('', graph, 'abc', goals)

    def test_reject_overwrite(self):
        with self.assertRaises(ValueError):
            guide.export_guide(guide.ROOT / 'docs')
