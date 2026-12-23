"""Run with python -B -m unittest discover -s tools/roadmap."""
import json
import sqlite3
from contextlib import closing
import tempfile
import unittest
from pathlib import Path

from export_static import export_static
from server import Archive, Conflict, initial, validate


class RoadmapTests(unittest.TestCase):
    def test_navigation_review_migrates_once(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'old.db'
            archive = Archive(path)
            data = initial()
            for g in data['goals']:
                g.pop('reviews')
            data['goals'].append(dict(id='nav-check', title='导航实机复核', deps=['nav'],
                                     status='已验收', note='old note', evidence='verified', modules=['nav']))
            data['goals'][-2]['deps'].append('nav-check')
            data['prompts'].append(dict(id='p', goal='nav-check', text='example', model='',
                                        date='2026-01-01', note='', changes={}, source='原文'))
            with closing(sqlite3.connect(path)) as db, db:
                db.execute('UPDATE state SET body=?', (json.dumps(data),))
            rev, new = Archive(path).read()
            self.assertEqual(Archive(path).read(), (rev, new))
            self.assertEqual(len(new['goals']), len(initial()['goals']))
            self.assertEqual(new['prompts'][0]['goal'], 'nav')
            self.assertIn('nav', new['goals'][-1]['deps'])
            review, = next(g for g in new['goals'] if g['id'] == 'nav')['reviews']
            self.assertEqual((review['status'], review['evidence']), ('已复核', 'verified'))
            review['evidence'] = ''
            with self.assertRaises(ValueError):
                validate(new)

    def test_cyclic_and_missing_goals(self):
        for dep in ('wait', 'unknown'):
            with self.subTest(dep=dep), self.assertRaises(ValueError):
                data = initial()
                next(g for g in data['goals'] if g['id'] == 'ocr')['deps'].append(dep)
                validate(data)

    def test_evidence_required_for_acceptance(self):
        data = initial()
        data['goals'][0]['status'] = '已验收'
        with self.assertRaises(ValueError):
            validate(data)
        data['goals'][0]['evidence'] = 'Synthetic test evidence'
        validate(data)

    def test_archive_reopens_and_rejects_stale_or_unrelated_changes(self):
        sha = 'a' * 40
        index = {sha: ['first.rs', 'second.rs']}
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'archive.sqlite3'
            store = Archive(path)
            rev, data = store.read()
            data['prompts'].append(dict(id='p', goal='ocr', source='原文', model='',
                                        date='2026-01-01', text='Example', note='',
                                        changes={sha: ['first.rs']}))
            self.assertEqual(store.write(rev, data, index), rev + 1)
            with self.assertRaises(Conflict):
                store.write(rev, data, index)
            store = Archive(path)
            self.assertEqual(store.read(), (rev + 1, data))
            data['prompts'][0]['changes'][sha].append('unrelated.rs')
            with self.assertRaises(ValueError):
                store.write(rev + 1, data, index)
            self.assertEqual(store.read()[1]['prompts'][0]['changes'][sha], ['first.rs'])

    def test_external_paths_rejected(self):
        for path in ('../secret', '/home/private', 'C:/private'):
            with self.subTest(path=path), self.assertRaises(ValueError):
                data = initial()
                data['modules'][0]['files'].append(path)
                validate(data)

    def test_export_static_is_readonly_and_excludes_private_prompts(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / 'roadmap'
            summary = export_static(out, max_commits=5)
            self.assertEqual(summary['goals'], len(initial()['goals']))
            html = (out / 'index.html').read_text(encoding='utf-8')
            self.assertIn('<meta name="roadmap-static" content="./static-state.json">', html)
            self.assertIn('href="./style.css"', html)
            state = json.loads((out / 'static-state.json').read_text(encoding='utf-8'))
            self.assertTrue(state['readonly'])
            self.assertEqual(state['data']['prompts'], [])
            self.assertLessEqual(len(state['commits']), 5)
            validate(state['data'])
