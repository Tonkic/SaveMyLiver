"""Run with python -B -m unittest discover -s tools/roadmap."""
import json
import sqlite3
from contextlib import closing
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from export_static import PUBLIC_PATH, export_static, load_public_snapshot, sanitize_for_public, validate_public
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

    def test_export_static_includes_sanitized_public_prompts(self):
        with tempfile.TemporaryDirectory() as folder:
            pub = Path(folder) / 'public.json'
            pub.write_text(json.dumps({
                'version': 1,
                'modules': [],
                'goals': [],
                'prompts': [{
                    'id': 'p1', 'goal': 'ocr', 'source': '原文', 'agent': 'Antigravity',
                    'model': '', 'date': '2026-12-23', 'text': '优化 OCR 识别速度，只要没密钥就行',
                    'codeFiles': ['src/ocr_onnx.rs'], 'changes': {}, 'note': '',
                }],
            }, ensure_ascii=False), encoding='utf-8')
            out = Path(folder) / 'roadmap'
            summary = export_static(out, max_commits=5, public_path=pub)
            self.assertEqual(summary['prompts'], 1)
            html = (out / 'index.html').read_text(encoding='utf-8')
            self.assertIn('<meta name="roadmap-static" content="./static-state.json">', html)
            self.assertIn('href="./style.css"', html)
            state = json.loads((out / 'static-state.json').read_text(encoding='utf-8'))
            self.assertTrue(state['readonly'])
            for asset in ('architecture.js', 'architecture.css'):
                self.assertTrue((out / asset).is_file())
                self.assertIn('./' + asset, html)
            self.assertNotIn('architecture', state['data'])
            from server import architecture
            self.assertEqual(state['architecture'], architecture())
            self.assertEqual(len(state['data']['prompts']), 1)
            self.assertLessEqual(len(state['commits']), 5)
            validate_public(state['data'])

    def test_contracts_link_to_real_functions_and_tests(self):
        from server import ROOT, architecture
        graph = architecture()
        self.assertTrue(graph['contracts'])
        for contract in graph['contracts']:
            self.assertIn(contract['module'], graph['modules'])
            for key in ('implementation', 'test'):
                entry = contract[key]
                self.assertIsNotNone(entry, (contract['goal'], key))
                lines = (ROOT / entry['path']).read_text(encoding='utf-8').splitlines()
                self.assertRegex(lines[entry['line'] - 1],
                                 r'\bfn\s+' + entry['symbol'] + r'\s*(?:<[^>]+>\s*)?\(')
        edges = {(e['source'], e['target']) for e in graph['edges']}
        self.assertIn(('window', 'frames'), edges)
        self.assertNotIn(('frames', 'window'), edges)
        self.assertIn(('modules', 'event'), edges)
        self.assertIn(('packs', 'modules'), edges)
        self.assertNotIn(('event', 'modules'), edges)
        self.assertNotIn(('modules', 'packs'), edges)
        budget = next(c for c in graph['contracts'] if c['implementation']['symbol'] == 'advance')
        self.assertEqual(budget['implementation']['path'], 'src/modules/cursor.rs')
        self.assertEqual(budget['test']['symbol'], 'module_limits_and_pins')

    def test_activity_flow_and_cycle_witnesses_use_real_links(self):
        from server import architecture
        graph = architecture()
        contracts = {c['id']: c for c in graph['contracts']}
        self.assertEqual(len(contracts), len(graph['contracts']))
        flow = [step['contract'] for step in graph['flow']]
        self.assertEqual(flow, ['dispatch_guard_for', 'from_reader', 'permits', 'checked_window_ref',
                                'effective_transport', 'hit', 'advance', 'with_input_mode',
                                'restart_capture', 'confirm_transition'])
        for step in flow:
            self.assertTrue(contracts[step]['stop'])
            self.assertTrue(contracts[step]['test'])
        edges = {(e['source'], e['target']) for e in graph['edges']}
        for adapter in ('admin', 'channel', 'repair'):
            self.assertNotIn((adapter, 'window'), edges)
        self.assertNotIn(('repair', 'dispatch'), edges)
        for adapter in ('admin', 'channel'):
            self.assertIn((adapter, 'dispatch'), edges)
        for ring in graph['cycles']:
            self.assertEqual(ring[0], ring[-1])
            self.assertGreaterEqual(len(ring), 4)
            self.assertTrue(set(zip(ring, ring[1:])) <= edges)
            self.assertNotIn('window', ring)
            self.assertNotIn('event', ring)

    def test_source_view_uses_only_tracked_rust_paths_and_first_reference(self):
        from architecture import describe
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            (root / 'src').mkdir()
            (root / 'src/a.rs').write_text('// private text\nuse crate::b;\nuse crate::b;\nuse crate::hidden;')
            (root / 'src/b.rs').write_text('use crate::a;')
            (root / 'src/hidden.rs').write_text('use crate::a;')
            (root / 'outside.rs').write_text('use crate::b;')
            graph = describe(root, ['src/a.rs', 'src/b.rs', 'src/../outside.rs', 'tools/private.rs', ''])
            self.assertEqual(graph['modules'], ['a', 'b'])
            self.assertEqual(graph['edges'], [
                dict(source='a', target='b', path='src/a.rs', line=2, reciprocal=True),
                dict(source='b', target='a', path='src/b.rs', line=1, reciprocal=True)])
            self.assertNotIn('private text', json.dumps(graph))
            self.assertNotIn('hidden', json.dumps(graph))

    def test_public_history_omits_local_files_without_changing_local_history(self):
        local = 'tools/promo/local.py'
        commits = [dict(title='private only', files={local: ['1', '0']}),
                   dict(title='mixed', files={local: ['0', '1'], 'src/main.rs': ['2', '0']})]
        with tempfile.TemporaryDirectory() as folder, patch('export_static.history', return_value=commits):
            export_static(Path(folder), max_commits=1, public_path=None)
            state = json.loads((Path(folder) / 'static-state.json').read_text(encoding='utf-8'))
            self.assertEqual(state['commits'], [dict(title='mixed', files={'src/main.rs': ['2', '0']})])
            self.assertIn(local, commits[1]['files'])
        data = initial()
        data['modules'][0]['files'].append(local)
        with self.assertRaises(ValueError):
            validate_public(data)

    def test_private_goal_and_module_stay_local_after_resync(self):
        from export_static import sync_public_from_data
        data = initial()
        data['modules'].append(dict(data['modules'][0], id='localmod', files=['hidden.py']))
        data['goals'].append(dict(data['goals'][0], id='localgoal', modules=['localmod'], deps=[]))
        data['prompts'].append(dict(id='localprompt', goal='localgoal', source='原文', text='example',
                                    model='', date='2026-12-23', changes={}, note='', private=False))
        with tempfile.TemporaryDirectory() as folder:
            pub = Path(folder) / 'public.json'
            sync_public_from_data(data, pub)
            self.assertIn('localprompt', pub.read_text(encoding='utf-8'))
            data['prompts'][-1]['private'] = True
            for _ in range(2):
                payload, skipped = sync_public_from_data(data, pub)
                self.assertFalse(skipped)
                for name in ('localprompt', 'localgoal', 'localmod', 'hidden.py'):
                    self.assertNotIn(name, str(payload))

    def test_public_guard_rejects_secrets_user_paths_and_personal_emails(self):
        bad_texts = [
            'token: ghp_1234567890abcdefghij',
            'api_key: my-secret-value',
            r'读取 C:\Users\alice\Desktop\file.txt',
            '查看 /home/bob/config.json',
            '联系 person@gmail.com 获取密钥',
            '手机号 13812345678',
        ]
        for bad in bad_texts:
            with self.subTest(bad=bad):
                data = initial()
                data['prompts'].append(dict(
                    id='bad1', goal='ocr', source='原文', agent='Test', model='',
                    date='2026-12-23', text=bad, codeFiles=[], changes={}, note='',
                ))
                with self.assertRaises(ValueError):
                    validate_public(data)
                cleaned, skipped = sanitize_for_public(data)
                self.assertEqual(cleaned['prompts'], [])
                self.assertEqual(len(skipped), 1)

    def test_checked_in_public_json_passes_security_gate(self):
        merged = load_public_snapshot(PUBLIC_PATH)
        validate_public(merged)
