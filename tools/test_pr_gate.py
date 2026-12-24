"""No live PRs, tokens or dispatches."""
from copy import deepcopy
from pathlib import Path
import unittest
from unittest.mock import patch

from tools import pr_gate


class MergeTests(unittest.TestCase):
    def setUp(self):
        repo = {'full_name': 'example/project'}
        self.pr = dict(state='open', draft=False, changed_files=1, user={'login': 'author'},
                       base=dict(ref='main', sha='a'*40), head=dict(repo=repo, ref='topic', sha='b'*40))
        self.event = dict(repository=repo, number=12, pull_request=deepcopy(self.pr))
        self.main = dict(protected=True, commit=dict(sha='a'*40))
        self.files = [dict(status='modified', filename='README.md')]

    def allowed(self, maintainer=True):
        return pr_gate.eligible(self.event, self.pr, self.main, self.files, maintainer)

    def test_current_protected_main_only(self):
        self.assertTrue(self.allowed())
        self.assertFalse(self.allowed(False))
        for obj, change in [(self.main, dict(protected=False)), (self.pr, dict(state='closed')),
                            (self.pr, dict(draft=True)), (self.pr, dict(changed_files=2)),
                            (self.pr['head'], dict(sha='c'*40)), (self.pr['base'], dict(ref='dev')),
                            (self.pr['head'], dict(repo={'full_name': 'fork/repo'})),
                            (self.main['commit'], dict(sha='d'*40))]:
            with self.subTest(change=change), patch.dict(obj, change):
                self.assertFalse(self.allowed())

    def test_maintainer_development_changes_can_include_docs_and_roadmap(self):
        paths = ['src/main.rs', 'src/scripts.rs', 'src/window.rs', 'src/anchors.rs',
                 'src/analysis/benchmark.rs', 'src/window/recognition_tests.rs', 'tests/plugins.rs',
                 'tools/check_architecture.py', 'tools/test_architecture.py', 'tools/roadmap/seed.py',
                 'tools/roadmap/public.json', 'tools/roadmap/index.html', 'tools/roadmap/app.js',
                 'tools/roadmap/style.css', 'docs/design.md', 'README.md']
        self.files = [dict(status='modified', filename=p) for p in paths]
        self.files[3]['status'] = 'added'
        self.pr['changed_files'] = len(self.files)
        self.assertTrue(self.allowed())
        self.assertFalse(self.allowed(False))
        for status in ['removed', 'renamed', 'copied']:
            with self.subTest(status=status), patch.dict(self.files[3], status=status):
                self.assertFalse(self.allowed())
        with patch.dict(self.pr['user'], login='different'):
            self.assertFalse(self.allowed())
        with patch.dict(self.main['commit'], sha='c'*40):
            self.assertFalse(self.allowed())

    def test_development_does_not_expand_pack_or_robot_permissions(self):
        self.files[0]['filename'] = 'event_packs/demo/graph.json'
        self.assertTrue(self.allowed(False))  # prior review eligibility required by workflow
        self.files.append(dict(status='modified', filename='src/anchors.rs'))
        self.pr['changed_files'] = 2
        self.assertFalse(self.allowed())
        self.assertFalse(self.allowed(False))
        self.files.pop(0)
        self.pr['changed_files'] = 1
        self.assertTrue(self.allowed())
        self.assertFalse(self.allowed(False))
        self.pr['user']['login'] = 'github-actions[bot]'
        self.event['pull_request'] = deepcopy(self.pr)
        self.assertFalse(self.allowed())

    def test_sensitive_unknown_and_renamed_files(self):
        for path in ['.github/workflows/build.yml', '.github/CODEOWNERS', 'src/update_gate.rs',
                     'src/desktop/update.rs', 'src/desktop/update/switch.rs', 'src/admin.rs',
                     'src/admin/mod.rs', 'src/repair.rs', 'src/channel.rs', 'src/service.rs',
                     'tools/pr_gate.py', 'tools/tonkic_pr_review.py', 'tools/test_pr_gate.py',
                     'tests/test_pr_review.py', 'tools/mail_pack_intake.py', 'tools/docs_sync.py',
                     'tools/release/dev_version.py', 'tools/roadmap/private.json', 'build.rs',
                     'tools/community_versions.json', 'AGENTS.md', 'docs/../src/unsafe.md',
                     'src/../admin.rs', 'src/tmp.rs.bak', 'tools/roadmap/../pr_gate.py']:
            with self.subTest(path=path), patch.dict(self.files[0], filename=path):
                self.assertFalse(self.allowed())
                with patch.dict(self.pr, changed_files=2):
                    self.assertFalse(pr_gate.eligible(self.event, self.pr, self.main,
                                     self.files + [dict(status='added', filename='src/anchors.rs')], True))
        with patch.dict(self.files[0], status='removed'):
            self.assertFalse(self.allowed())
        with patch.dict(self.files[0], previous_filename='src/service.rs'):
            self.assertFalse(self.allowed())

    def test_mail_mode_bound_to_reviewed_head(self):
        self.pr['user']['login'] = 'github-actions[bot]'
        self.pr['head']['ref'] = 'mail-intake/demo'
        self.files[0]['filename'] = 'event_packs/demo/graph.json'
        for mode, sha, expected in [('pr', 'b', False), ('auto_publish', 'a', False),
                                    ('auto_publish', 'b', True)]:
            self.pr['body'] = f'digest\n<!-- mail-mode:{mode}:{sha*40} -->'
            self.event['pull_request'] = deepcopy(self.pr)
            self.assertEqual(self.allowed(False), expected)
        self.pr['body'] = ''
        self.assertFalse(self.allowed())

    @patch.object(pr_gate, 'api')
    def test_no_fallback_or_early_dispatch(self, api):
        api.side_effect = [[self.files], self.pr, self.main, {'merged': False}]
        with self.assertRaises(RuntimeError):
            pr_gate.run(self.event, True)
        self.assertEqual(api.call_count, 4)
        self.assertIn('sha=' + 'b'*40, api.call_args.args)

    @patch.object(pr_gate, 'api')
    def test_only_dispatch_confirmed_current_merge(self, api):
        for current in [False, True]:
            api.reset_mock()
            api.side_effect = [[self.files], self.pr, self.main, dict(merged=True, sha='e'*40),
                               dict(commit=dict(sha=('e' if current else 'f')*40)), None]
            pr_gate.run(self.event, True)
            self.assertEqual(sum(c.args[0].endswith('/dispatches') for c in api.call_args_list), int(current))

    def test_workflow_has_one_checked_merge_path(self):
        root = Path(__file__).resolve().parents[1] / '.github/workflows'
        intake = (root / 'mail-pack-intake.yml').read_text(encoding='utf-8')
        review = (root / 'pr-review-tonkic.yml').read_text(encoding='utf-8')
        self.assertNotIn('gh pr merge', intake + review)
        self.assertNotIn('sml-main-updated', intake)
        self.assertIn('needs: [offline, installer]', review)
        self.assertIn('needs: [checks, review]', review)
        self.assertIn("needs.review.outputs.eligible == 'true'", review)
        self.assertNotIn('upload-artifact', review)
        self.assertIn('mail-mode:${INTAKE_MODE}:${HEAD_SHA}', intake)
