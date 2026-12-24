import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from tools.release import mirror_beta as beta


class MirrorTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.data = b'original archive bytes'
        self.run = dict(id=1, event='push', head_branch='main', status='completed', conclusion='success',
                        head_sha='a' * 40, head_repository={'full_name': beta.REPO},
                        path='.github/workflows/windows-product.yml')
        self.item = dict(id=2, name=beta.NAME, expired=False, size_in_bytes=len(self.data),
                         digest='sha256:' + hashlib.sha256(self.data).hexdigest())

    def fetch(self, path):
        if path.startswith('actions/workflows/'):
            return json.dumps({'workflow_runs': [self.run]})
        if path == 'actions/runs/1/artifacts':
            return json.dumps({'artifacts': [self.item]})
        self.assertEqual(path, 'actions/artifacts/2/zip')
        return self.data

    def test_exact_bytes_and_artifact_id(self):
        beta.mirror(self.folder, self.fetch)
        self.assertEqual((self.folder / '2.zip').read_bytes(), self.data)

    def test_merged_main_notification_not_manual_packages(self):
        self.run['event'] = 'workflow_dispatch'
        beta.mirror(self.folder, self.fetch)
        self.assertFalse(list(self.folder.iterdir()))
        self.run['event'] = 'repository_dispatch'
        beta.mirror(self.folder, self.fetch)
        self.assertEqual((self.folder / '2.zip').read_bytes(), self.data)

    def test_bad_digest_and_wrong_source_never_publish(self):
        for obj, key, value in [(self.item, 'digest', 'sha256:' + '0'*64),
                                (self.run, 'head_branch', 'other'), (self.run, 'event', 'pull_request'),
                                (self.run, 'conclusion', 'failure'), (self.run, 'head_repository', {'full_name': 'fork/repo'})]:
            original = obj[key]
            obj[key] = value
            with self.assertRaises(ValueError):
                beta.mirror(self.folder, self.fetch)
            obj[key] = original
        self.assertFalse(list(self.folder.iterdir()))

    def test_expired_or_missing_is_not_mirrored(self):
        self.item['expired'] = True
        beta.mirror(self.folder, self.fetch)
        beta.mirror(self.folder, lambda _: '{"workflow_runs":[]}')
        self.assertFalse(list(self.folder.iterdir()))
