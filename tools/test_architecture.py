import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.check_architecture import references, scan, violations


class ArchitectureTests(unittest.TestCase):
    def test_ignore_examples_and_keep_grouped_imports(self):
        src = '''// crate::desktop
/* crate::service */ let example = r#"crate::desktop"#;
use crate::{admin::{desktop, service},
    update_gate as gate, packs};
let name = "crate::service";
crate::window::run();'''
        self.assertEqual(list(references(src)), [('admin', 3), ('update_gate', 4), ('packs', 4), ('window', 6)])

    def test_relative_paths_only_count_at_the_crate_root(self):
        text = 'use super::{Ui, window}; super::super::desktop::start();'
        self.assertEqual(list(references(text, 2)), [('desktop', 1)])

    def test_submodule_and_both_locations(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'a').mkdir()
            (root / 'a/x.rs').write_text('use crate::b as other;', encoding='utf8')
            (root / 'b.rs').write_text('\ncrate::a::run();', encoding='utf8')
            edges = scan(root)
            self.assertEqual(list(violations(edges, set())), [
                'new reciprocal dependency a <-> b: src/a/x.rs:1, src/b.rs:2'])
            self.assertEqual(list(violations(edges, {('a', 'b')})), [])
            self.assertTrue(list(violations({}, {('a', 'b')})))

    def test_protected_directions_even_without_cycle(self):
        for edge in [('service', 'desktop'), ('update_gate', 'desktop'), ('update_gate', 'service'),
                     ('frames', 'window'), ('vision', 'window'), ('analysis', 'window'),
                     ('ocr_onnx', 'recognition'), ('ocr_text', 'ocr_onnx'), ('anchors', 'event')]:
            self.assertTrue(list(violations({edge: 'location'}, set())))
        self.assertFalse(list(violations({('update_gate', 'packs'): 'location'}, set())))
        for edge in [('window', 'anchors'), ('analysis', 'anchors'), ('event', 'anchors'),
                     ('recognition', 'ocr_onnx'), ('recognition', 'ocr_text'), ('ocr_onnx', 'ocr_text')]:
            self.assertFalse(list(violations({edge: 'location'}, set())))

    def test_script_policies_only_consume_business_data(self):
        root = Path(__file__).resolve().parents[1] / 'src/scripts'
        for module in ('patrol/policy.rs', 'queue_policy.rs'):
            policy = (root / module).read_text(encoding='utf8')
            for detail in ('yomori', 'serde_json', 'std::fs', 'std::net', 'std::process', 'std::time',
                           'isRunning', 'hasAbnormal', 'controlAllowed', 'patrolIdle', 'crate::'):
                with self.subTest(module=module, detail=detail):
                    self.assertNotIn(detail, policy)
