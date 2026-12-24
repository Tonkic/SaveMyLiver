"""Exercise the client-neutral recorder and preserve the old local inbox."""
from contextlib import closing
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import record
from server import Archive, Conflict


class RecordTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.store = Archive(self.root / 'private.sqlite3')
        (self.root / 'src').mkdir()
        self.source = self.root / 'src/recognition.rs'
        self.source.write_text('already changed')
        for mock in (patch.object(record, 'ROOT', self.root), patch.object(record, 'git',
                     return_value='src/recognition.rs\0src/new.rs\0src/other.rs\0README.md\0')):
            mock.start()
            self.addCleanup(mock.stop)
        self.key = record.begin(self.store, record.snapshot())

    def save(self, text='改进识别', paths=('src/recognition.rs',), **kw):
        return record.finish(self.store, self.key, paths, 'OtherEditor', text, **(kw or {'goal': 'ocr'}))

    def test_plan_and_ai_record(self):
        from export_static import sync_public_from_data
        from server import validate
        record.plan(self.store, self.key, '初稿', goal='ocr')
        record.plan(self.store, self.key, '改进识别', goal='ocr', related=['nav'])
        self.assertEqual([p['text'] for p in self.store.plans()], ['改进识别'])
        self.assertEqual(self.store.revision(), 0)
        self.source.write_text('changed')
        with self.assertRaises(ValueError):
            self.save('someone@private.net', goal='ocr', ai_summary=True)
        self.save('改善  识别', feature='测试', title='测试目标', ai_summary=True, related=['nav', 'nav'])
        self.assertFalse(self.store.plans())
        data = self.store.read()[1]
        p = data['prompts'][0]
        self.assertEqual((p['source'], p['aiSummary'], p['related'], p['text']), ('摘要', True, ['nav'], '改善 识别'))
        out = self.root / 'public.json'
        self.assertTrue(sync_public_from_data(data, out)[0]['prompts'])
        p['private'] = True
        for _ in range(2):
            public, _ = sync_public_from_data(data, out)
            self.assertFalse(public['prompts'])
            self.assertNotIn(p['goal'], [g['id'] for g in public['goals']])
        p['source'] = '原文'
        with self.assertRaises(ValueError):
            validate(data)

    def test_request_not_progress_report(self):
        self.source.write_text('changed')
        for text in ('我已经完成了识别改造。', '本次已修复重复点击。', '改动清单：检查按钮。'):
            with self.assertRaisesRegex(ValueError, '工作汇报'):
                self.save(text, goal='ocr', ai_summary=True)
        request = '按钮一闪就看不清了。能不能看清楚再点，别连点两次？'
        self.save(request, goal='ocr', ai_summary=True)
        self.assertEqual(self.store.read()[1]['prompts'][0]['text'], request)

    def test_verbatim_requests_are_not_rewritten(self):
        self.source.write_text('changed')
        text = '已经完成的任务怎么还在重跑？请跳过它。'
        self.save(text, goal='ocr')
        self.assertEqual(self.store.read()[1]['prompts'][0]['text'], text)

    def test_plan_cleanup(self):
        record.plan(self.store, self.key, '优化', goal='nav')
        with patch('time.time', return_value=record.time.time() + record.TTL + 1):
            self.assertFalse(self.store.plans())
        record.cancel(self.store, self.key)
        self.assertFalse(self.store.plans())

    def test_no_net_change(self):
        record.plan(self.store, self.key, '优化', goal='ocr')
        self.addCleanup(lambda: self.assertFalse(self.store.plans()))
        self.source.write_text('temporary')
        self.source.write_text('already changed')
        (self.root / 'src/other.rs').write_text('parallel work')
        (self.root / 'README.md').write_text('docs')
        self.assertTrue(self.save().startswith('Skipped'))
        self.assertEqual(self.store.revision(), 0)

    def test_files_and_idempotency(self):
        self.source.unlink()
        (self.root / 'src/new.rs').write_text('new')
        (self.root / 'src/other.rs').write_text('parallel work')
        paths = ['src\\recognition.rs', 'src/new.rs']
        self.save(paths=paths)
        self.assertIn('Already', self.save(paths=paths))
        rev, data = self.store.read()
        self.assertEqual(rev, 1)
        p, = data['prompts']
        self.assertEqual(p['codeFiles'], ['src/new.rs', 'src/recognition.rs'])
        self.assertEqual((p['goal'], p['agent'], p['text'], p['source'], p['changes']),
                         ('ocr', 'OtherEditor', '改进识别', '原文', {}))

    def test_private_or_unknown_inputs_rejected(self):
        self.source.write_text('new')
        for text in ('', '   ', 'api_key: example', 'x' * 16001):
            with self.assertRaises(ValueError):
                self.save(text)
        for path in ('../other.rs', 'README.md', 'src/missing.rs'):
            with self.assertRaises(ValueError):
                self.save(paths=[path])
        with self.assertRaises(ValueError):
            self.save(goal='missing')
        record.cancel(self.store, self.key)
        with self.assertRaises(ValueError):
            self.save()
        self.assertEqual(self.store.revision(), 0)

    def test_reuse_custom_goal_and_preserve_concurrent_changes(self):
        original = self.store.write
        def race(*args, **kwargs):
            rev, data = self.store.read()
            if rev == 0:
                data['goals'][0]['note'] = 'parallel edit'
                original(rev, data, {})
            return original(*args, **kwargs)
        with patch.object(self.store, 'write', side_effect=race):
            for text in ('first', 'second'):
                self.key = record.begin(self.store, record.snapshot())
                self.source.write_text(text)
                self.save(text, feature='工具', title='编辑器', summary=True)
        rev, data = self.store.read()
        self.assertEqual(rev, 3)
        self.assertEqual(data['goals'][0]['note'], 'parallel edit')
        self.assertEqual(len(data['goals']), len(record.Archive(self.root / 'fresh.sqlite3').read()[1]['goals']) + 1)
        self.assertEqual({p['goal'] for p in data['prompts']}, {data['goals'][-1]['id']})
        self.assertEqual(data['prompts'][0]['source'], '摘要')

    def test_scope(self):
        for path in ('build.rs', 'tools/a.ps1', 'tests/b.py', 'event_packs/demo/graph.json',
                     '.github/workflows/ci.yml', 'Cargo.toml', 'ideas/index.html'):
            self.assertTrue(record.development_file(path))
        for path in ('README.md', 'tools/notes.md', 'private.json', 'event_packs/demo/meta.json'):
            self.assertFalse(record.development_file(path))

    def test_legacy_inbox_is_not_lost_on_conflict(self):
        with closing(sqlite3.connect(self.store.path)) as db, db:
            db.execute('DROP TABLE inbox')
            db.execute('CREATE TABLE inbox(id TEXT PRIMARY KEY,created INTEGER,model TEXT,body TEXT)')
            db.execute("INSERT INTO inbox VALUES('legacy',10000,'model','old')")
        store = Archive(self.store.path)
        item, = store.inbox()
        self.assertEqual(item['codeFiles'], [])
        rev, data = store.read()
        data['prompts'].append(dict(item, goal='ocr', source='原文', changes={}, note=''))
        with self.assertRaises(Conflict):
            store.write(rev+1, data, {}, 'legacy')
        self.assertEqual(store.inbox(), [item])
        store.write(rev, data, {}, 'legacy')
        self.assertFalse(store.inbox())
        self.assertEqual(store.read()[1]['prompts'][0]['text'], 'old')
