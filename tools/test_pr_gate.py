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

    def test_sensitive_unknown_and_renamed_files(self):
        for path in ['.github/workflows/build.yml', 'src/update_gate.rs', 'src/window.rs',
                     'tools/community_versions.json', 'AGENTS.md', 'docs/../src/unsafe.md']:
            with self.subTest(path=path), patch.dict(self.files[0], filename=path):
                self.assertFalse(self.allowed())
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
