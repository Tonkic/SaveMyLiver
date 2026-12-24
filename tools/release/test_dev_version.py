import unittest

from tools.release.dev_version import display_version


class DevVersionTests(unittest.TestCase):
    def setUp(self):
        self.history = ['next', 'release', 'second', 'first', 'old', 'base']
        self.tags = {'v0.1.2': 'base', 'v0.1.3': 'release'}
        self.releases = [dict(tag_name='v0.1.2', published_at='2026-01-01', draft=False, prerelease=False)]
        self.runs = []

    def version(self, start=0, created='2026-01-10'):
        return display_version(self.history[start:], 'first', self.releases, created,
                               self.tags.__getitem__, lambda _: self.runs)

    def test_first_numbered_build_and_next(self):
        self.assertEqual(self.version(3), '0.1.2.dev1')
        self.assertEqual(self.version(2), '0.1.2.dev2')
        self.releases.append(dict(tag_name='v0.1.3', published_at='2026-01-11', draft=False, prerelease=False))
        self.assertEqual(self.version(2), '0.1.2.dev2')

    def test_reset_only_after_stable_release(self):
        self.releases.append(dict(tag_name='v0.1.3', published_at='2026-01-08', draft=False, prerelease=False))
        self.assertEqual(self.version(), '0.1.3.dev1')
        self.assertEqual(self.version(1), '0.1.2.dev3')
        self.assertEqual(self.version(created='2026-01-07'), '0.1.2.dev4')
        self.history.insert(0, 'merge')
        self.assertEqual(self.version(), '0.1.3.dev2')

    def test_draft_period_main_builds_do_not_consume_next_cycle(self):
        self.releases.append(dict(tag_name='v0.1.3', published_at='2026-01-08', draft=False, prerelease=False))
        self.history.insert(1, 'while-in-draft')
        self.runs = [dict(event='repository_dispatch', head_sha='while-in-draft', head_branch='main'),
                     dict(event='workflow_dispatch', head_sha='next', head_branch='main')]
        self.assertEqual(self.version(), '0.1.3.dev1')
        self.history.insert(0, 'another')
        self.assertEqual(self.version(), '0.1.3.dev2')

    def test_ignore_drafts_previews_unrelated_and_invalid_tags(self):
        self.tags['v1.0.0'] = 'other'
        for tag, draft, preview in [('v1.0.0', False, False), ('v2.0.0', True, False),
                                   ('v3.0.0', False, True), ('v0.1.3-preview.1', False, False),
                                   ('v1.0.0\nBAD=1', False, False)]:
            self.releases.append(dict(tag_name=tag, published_at='2026-01-09', draft=draft, prerelease=preview))
        self.assertEqual(self.version(), '0.1.2.dev4')

    def test_fail_closed_without_complete_history(self):
        with self.assertRaises(ValueError):
            self.version(4)
        self.releases.clear()
        with self.assertRaises(ValueError):
            self.version()
