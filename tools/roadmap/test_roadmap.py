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

    def test_terms_match_across_views_and_keep_custom_records(self):
        from architecture import layered_graph
        from seed import migrate_features
        data = initial()
        graph = layered_graph(data['goals'])
        nodes = {n['id']:n for n in graph['nodes']}
        self.assertTrue(all(n['hint'] and n['description'] for n in nodes.values()))
        self.assertEqual(graph['placements']['session'], 'connection')
        self.assertEqual([nodes[k]['name'] for k in ('native','multi','yomori')],
                         ['桌面分身','会话查看','多开'])
        self.assertNotIn('Yomori', json.dumps(graph, ensure_ascii=False))
        goals = {g['id']:g for g in data['goals']}
        self.assertNotIn('waiting', nodes)
        self.assertEqual(graph['placements']['wait'], 'screen_check')
        self.assertEqual(nodes['screen_check']['layer'], 'implementation')
        self.assertIn('恢复', nodes['interrupt']['hint'])
        for role in ['connection','tasks','takeover','agent_service','text']:
            self.assertEqual(nodes[role]['name'], goals[nodes[role]['goal']]['title'])
        goals['wait']['title'] = '条件等待'
        goals['ocr']['title'] = '自定义标题'
        data['prompts'].append({'text':'条件等待', 'goal':'wait'})
        self.assertTrue(migrate_features(data))
        self.assertFalse(migrate_features(data))
        self.assertEqual(goals['wait']['title'], '等待画面变化')
        self.assertEqual(goals['ocr']['title'], '自定义标题')
        self.assertEqual(data['prompts'], [{'text':'条件等待', 'goal':'wait'}])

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

    def test_static_snapshot_keeps_every_goal_dependency_and_public_prompt(self):
        from architecture import layered_graph
        from export_static import sync_public_from_data
        data = initial()
        data['goals'].append(dict(data['goals'][0], id='custom', title='新增目标', deps=['ocr']))
        data['prompts'].append(dict(id='p', goal='custom', related=['nav'], source='摘要', aiSummary=True,
                                    text='保留所有开发项', date='2027-01-01', model='', note='内部复核',
                                    codeFiles=['src/example.rs'], changes={}, private=False))
        data['prompts'].append(dict(data['prompts'][0], id='local', text='仅在本机', private=True))
        with tempfile.TemporaryDirectory() as folder:
            pub = Path(folder) / 'public.json'
            sync_public_from_data(data, pub)
            out = Path(folder) / 'roadmap'
            summary = export_static(out, public_path=pub)
            self.assertEqual(summary['goals'], len(data['goals']))
            self.assertEqual(summary['prompts'], 1)
            html = (out / 'index.html').read_text(encoding='utf-8')
            self.assertIn('<meta name="roadmap-static" content="./static-state.json">', html)
            text = (out / 'static-state.json').read_text(encoding='utf-8')
            state = json.loads(text)
            validate_public(state['data'])
            self.assertTrue(all(not m['files'] for m in state['data']['modules']))
            self.assertTrue(state['readonly'])
            self.assertEqual(state['architecture'], {'layerGraph': layered_graph(data['goals'])})
            self.assertNotIn('custom', state['architecture']['layerGraph']['placements'])
            self.assertIn('dag.js', html)
            self.assertIn('dag.css', html)
            self.assertEqual([(g['id'], g['deps']) for g in state['data']['goals']],
                             [(g['id'], g['deps']) for g in data['goals']])
            prompt, = state['data']['prompts']
            for key in ('id', 'goal', 'related', 'text', 'source', 'aiSummary', 'date'):
                self.assertEqual(prompt[key], data['prompts'][0][key])
            for forbidden in ('仅在本机', '内部复核', 'src/', 'codeFiles'):
                self.assertNotIn(forbidden, text)
            for bad in (dict(private=True), dict(text='person@gmail.com')):
                raw = json.loads(pub.read_bytes())
                raw['prompts'][0] = dict(data['prompts'][0], **bad)
                pub.write_text(json.dumps(raw), encoding='utf-8')
                with self.assertRaises(ValueError):
                    export_static(out, public_path=pub)

    def test_architecture_is_not_a_partition_of_the_archive(self):
        from architecture import layered_graph
        goals = load_public_snapshot()['goals']
        graph = layered_graph(goals)
        nodes = {n['id']: n for n in graph['nodes']}
        edges = {(e['source'], e['target']) for e in graph['edges']}
        self.assertEqual(len(edges), len(graph['edges']))
        self.assertTrue(all(nodes[b]['layer'] == 'abstraction' for a, b in edges
                            if nodes[a]['layer'] == 'business'))
        for key, node in nodes.items():
            if node['layer'] == 'abstraction':
                self.assertTrue(any(b == key and nodes[a]['layer'] == 'business' for a, b in edges), key)
                self.assertTrue(any(a == key and nodes[b]['layer'] == 'implementation' for a, b in edges), key)
        self.assertEqual(nodes['connection']['layer'], 'abstraction')
        self.assertTrue({('connection', 'native'), ('connection', 'freerdp'),
                         ('connection', 'gpu')} <= edges)
        self.assertTrue(nodes['freerdp']['candidate'])
        self.assertIn('架构边界与合并质量', {g['title'] for g in goals})
        self.assertNotIn('架构边界与合并质量', {n['name'] for n in nodes.values()})
        for g in goals:
            if g.get('feature') in ('开发与交付', '开发路线图') or g['id'] == 'roadmap':
                self.assertNotIn(g['id'], graph['placements'])
                self.assertFalse(any(n.get('goal') == g['id'] for n in nodes.values()))
        self.assertEqual(graph['placements']['agent'], 'api')
        self.assertEqual(graph['placements']['events'], 'graph')
        self.assertEqual(graph['placements']['monitor'], 'takeover')
        for goal, node in graph['placements'].items():
            self.assertEqual(nodes[node]['goal'], goal)
        partial = layered_graph([{'id':'run'}])
        self.assertEqual(set(partial['placements']), {'run'})
        self.assertTrue(all(n.get('goal') in (None, 'run') for n in partial['nodes']))

    def test_business_columns_cover_roles_once_and_preserve_shared_edges(self):
        from architecture import layered_graph
        graph = layered_graph()
        groups = graph['groups']
        business = [n['id'] for n in graph['nodes'] if n['layer'] == 'business']
        self.assertEqual(list(groups), business)
        self.assertCountEqual([*groups, *(key for ids in groups.values() for key in ids)],
                              [n['id'] for n in graph['nodes']])
        self.assertEqual(groups['sessions'], ['inventory', 'connection', 'multi', 'native', 'freerdp'])
        self.assertIn('yomori', groups['daily'])
        self.assertNotIn('monitoring', groups)
        self.assertIn('interrupt', groups['takeover'])
        self.assertIn('drafts', groups['authoring'])
        edges = {(e['source'], e['target']) for e in graph['edges']}
        self.assertEqual({b for a,b in edges if a == 'daily'}, {'connection', 'tasks'})
        self.assertEqual({b for a,b in edges if a == 'takeover'}, {'interrupt', 'agent_service'})
        self.assertEqual({a for a,b in edges if b == 'multi'}, {'inventory'})
        self.assertIn(('recognition', 'text'), edges)
        self.assertIn(('recognition', 'features'), edges)
        self.assertIn(('features', 'screen_check'), edges)
        self.assertIn('screen_check', groups['recognition'])
        self.assertTrue({('interrupt', 'observer'), ('interrupt', 'checkpoint')} <= edges)
        for shared, owners in [('interrupt', ('activity', 'takeover')),
                               ('agent_service', ('takeover', 'authoring')),
                               ('drafts', ('authoring', 'activity', 'exploration'))]:
            self.assertTrue(all((owner, shared) in edges for owner in owners))
        self.assertIn(dict(source='connection', target='yomori'), graph['edges'])
        for bad in ({**groups, 'daily': [*groups['daily'], 'gpu']}, {**groups, 'daily': []}):
            with patch('architecture.ARCHITECTURE_GROUPS', bad), self.assertRaisesRegex(ValueError, '分区'):
                layered_graph()

    def test_ddd_rejects_peers_and_business_bypasses(self):
        from architecture import layered_graph
        for edge, message in [(('activity', 'daily'), '同层'), (('daily', 'native'), '抽象'),
                              (('connection', 'missing'), '不存在')]:
            with self.subTest(edge=edge), patch('architecture.ARCHITECTURE_EDGES', [edge]):
                with self.assertRaisesRegex(ValueError, message):
                    layered_graph()
        with patch('architecture.ARCHITECTURE_EDGES', [('native', 'activity'), ('connection', 'daily')]):
            self.assertEqual(len(layered_graph()['edges']), 2)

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

    def test_public_export_does_not_read_history(self):
        local = 'tools/promo/local.py'
        with tempfile.TemporaryDirectory() as folder, patch('server.history', side_effect=AssertionError):
            export_static(Path(folder), public_path=None)
            state = json.loads((Path(folder) / 'static-state.json').read_bytes())
            self.assertEqual(state['commits'], [])
            self.assertEqual(len(state['data']['goals']), len(initial()['goals']))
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
