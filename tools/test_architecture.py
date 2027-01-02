import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.check_architecture import policy_violations, references, scan, violations


class ArchitectureTests(unittest.TestCase):
    def test_reviewed_decisions_cannot_send_or_fallback_directly(self):
        for owner in ('window/native/guided.rs', 'window/native/direction.rs'):
            for code in ('crate::yomori::Local::new();', 'use crate::session_agent::Request;',
                         'Action::MoveRelative { dx, dy }', 'super::runtime::execute();',
                         'crate::window_delivery::prepare();', 'dispatch_once();'):
                self.assertTrue(list(policy_violations(owner, code)), (owner, code))
        for code in ('crate::scripts::run();', 'super::client::execute();', 'use crate::yomori;'):
            self.assertTrue(list(policy_violations('scripts/providers/watch.rs', code)))

    def test_consent_launcher_and_local_catalog_do_not_dispatch_each_other(self):
        for owner, allowed, denied in (
            ('native_session', 'update_gate', 'script_engine'),
            ('script_engine', 'queue', 'native_session'),
        ):
            self.assertFalse(list(violations({(owner, allowed): 'allowed'})))
            for target in (denied, 'scripts', 'window', 'yomori', 'native_host'):
                with self.subTest(owner=owner, target=target):
                    self.assertTrue(list(violations({(owner, target): 'denied'})))

    def test_native_batch_only_reads_reports_and_pins(self):
        owner = 'native_host/batch.rs'
        for bad in ('use crate::yomori::Local;', 'crate::window::run();', 'use super::worker;',
                    'use crate::script_engine::Engine;', 'use crate::session_agent::Request;',
                    'crate::scripts::providers::execute();', 'std::fs::read(path);'):
            with self.subTest(code=bad):
                self.assertTrue(list(policy_violations(owner, bad)))
        self.assertFalse(list(policy_violations(owner,
            'use crate::{backend::SessionKey, script_engine::{Report, State}, session_agent::BatchStatus};')))

    def test_program_registration_stays_behind_the_authoring_port(self):
        owner = 'service/author.rs'
        self.assertFalse(list(policy_violations(owner, 'port.program(a, reviewed)')))
        for bad in ('crate::script_engine::Store::open()', 'store.register_program(&p)',
                    'Command::new(exe)', 'crate::session_agent::Request::Run'):
            self.assertTrue(list(policy_violations(owner, bad)))

    def test_shared_data_types_do_not_grant_control(self):
        for code in ('crate::frames::with_source(api, t, true, area, run);',
                     'use crate::frames::{Frame, Source as Capture};', 's.next_with_lease(id, n);'):
            self.assertTrue(list(policy_violations('window/observe.rs', code)))
        for operation in ('ControlFrame', 'Input'):
            self.assertTrue(list(policy_violations('window/native/preview.rs', f'Request::{operation} {{}}')))
        self.assertFalse(list(policy_violations('window/native/preview.rs', 'Request::Frame { target }')))
        self.assertTrue(list(policy_violations('modules/execution.rs', 'std::time::Instant::now();')))

    def test_activity_loop_and_read_only_modes_do_not_select_providers(self):
        for path in ('modules/execution.rs', 'window/observe.rs', 'window/geometry.rs',
                     'window/native/preview.rs'):
            for code in ('use crate::yomori::Local;', 'super::input::with_input();',
                         'use super::{direct, runtime};', 'crate::window::run();',
                         'use crate::plugins;', 'std::fs::read(path);'):
                with self.subTest(path=path, code=code):
                    self.assertTrue(list(policy_violations(path, code)))
        for code in ('use crate::frames::Source;', 'crate::monitor::Run::begin();',
                     'use crate::recognition;', 'use crate::dispatch;'):
            self.assertTrue(list(policy_violations('modules/execution.rs', code)))
        self.assertFalse(list(policy_violations('modules/execution.rs', 'use super::Cursor; use crate::event::Node;')))

    def test_rules_cannot_construct_providers_or_dispatch_sibling_business(self):
        for owner, bad in [
            ('service/catalog.rs', 'use super::{ports::PackReader, adapters::Runtime};'),
            ('service/research.rs', 'use crate::{queue, service::catalog};'),
            ('service/ports.rs', 'use crate::yomori::Local;'),
            ('service/routing.rs', 'crate::native_session::status();'),
            ('service/takeover.rs', 'super::author::run();'),
            ('service/upgrade.rs', 'use std::{collections::HashSet, fs::File};'),
            ('daily.rs', 'std::process::Command::new("x");'),
            ('modules/activity.rs', 'use crate::plugins;'),
            ('window/navigate.rs', 'use super::{align::Matcher, Target};'),
            ('window/align.rs', 'crate::window::navigate::execute();'),
        ]:
            with self.subTest(owner=owner, bad=bad):
                errors = list(policy_violations(owner, '// example\n' + bad))
                self.assertTrue(errors)
                self.assertIn(f'src/{owner}:2', errors[0])

    def test_ports_and_test_only_bindings_are_allowed(self):
        code = '''use super::ports::PackReader;
use crate::{event, modules, queue};
let example = "crate::window::run()";
#[cfg(test)] mod tests { use crate::service::adapters::Runtime; }'''
        self.assertFalse(list(policy_violations('service/catalog.rs', code)))
        self.assertTrue(list(policy_violations('service/catalog.rs', code + '\nuse std::net;')))
        self.assertFalse(list(policy_violations('window/navigate.rs', 'use super::tracking::Matcher;')))

    def test_script_observation_cannot_reach_execution_even_through_a_helper(self):
        edges = {('scripts', 'binding'): 'caller:1', ('binding', 'channel'): 'bind:2',
                 ('channel', 'frames'): 'check:3', ('window', 'binding'): 'use:4'}
        self.assertFalse(list(violations(edges)))
        edges['binding', 'adapter'] = 'hop:5'
        edges['adapter', 'window'] = 'back:6'
        errors = '\n'.join(violations(edges))
        self.assertIn('scripts -> binding -> adapter -> window', errors)
        self.assertIn('binding -> adapter -> window', errors)
        self.assertIn('hop:5', errors)
        self.assertIn('back:6', errors)

    def test_selection_and_probing_do_not_open_a_controller(self):
        for owner in ('binding.rs', 'binding/probe.rs', 'channel/selection.rs', 'channel/readiness.rs'):
            for bad in ('use crate::yomori::Local;', 'use std::{fs, path::Path};',
                        'use crate::window::run;', 'super::controller::prepare();'):
                with self.subTest(owner=owner, bad=bad):
                    self.assertTrue(list(policy_violations(owner, bad)))
        self.assertFalse(list(policy_violations('binding/probe.rs', 'use super::Inventory;')))

    def test_no_reintroduction_of_runtime_back_edges(self):
        for edge in [('exploration', 'window'), ('exploration', 'plugins'), ('scripts', 'repair'),
                     ('monitor', 'repair'), ('daily', 'scripts'), ('steering', 'window'),
                     ('window', 'ocr_onnx'), ('journal', 'repair'), ('packs', 'plugins')]:
            self.assertTrue(list(violations({edge: 'where'}, set())), edge)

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
        self.assertTrue(list(violations({('update_gate', 'packs'): 'location'}, set())))
        self.assertFalse(list(violations({('update_gate', 'local_paths'): 'location'}, set())))
        for edge in [('window', 'anchors'), ('analysis', 'anchors'), ('event', 'anchors'),
                     ('recognition', 'ocr_onnx'), ('recognition', 'ocr_text'), ('ocr_onnx', 'ocr_text')]:
            self.assertFalse(list(violations({edge: 'location'}, set())))

    def test_exploration_is_not_a_transport_or_model_dependency(self):
        for owner in ('demonstration', 'event', 'modules', 'frames', 'scripts', 'window'):
            self.assertTrue(list(violations({(owner, 'exploration'): 'location'}, set())))
            self.assertFalse(list(violations({(owner, 'exploration_evidence'): 'location'}, set())))
        self.assertTrue(list(violations({('exploration_evidence', 'window'): 'location'}, set())))

    def test_event_model_and_execution_do_not_choose_storage(self):
        for owner in ('event', 'modules', 'demonstration'):
            for target in ('packs', 'bundle', 'plugins', 'window', 'yomori'):
                with self.subTest(owner=owner, target=target):
                    self.assertTrue(list(violations({(owner, target): 'location'}, set())))
        self.assertTrue(list(violations({('event', 'modules'): 'location'}, set())))
        allowed = {('packs', 'modules'), ('bundle', 'modules'), ('modules', 'event'),
                   ('demonstration', 'local_paths'), ('demonstration', 'event'),
                   ('window', 'modules'), ('modules', 'queue')}
        self.assertFalse(list(violations(dict.fromkeys(allowed, 'location'), set())))

    def test_input_rules_and_adapters_do_not_call_execution(self):
        for owner in ('admin', 'channel', 'repair', 'targets', 'dispatch', 'queue', 'window_identity'):
            self.assertTrue(list(violations({(owner, 'window'): 'where'}, set())), owner)
        for owner in ('local_paths', 'dispatch', 'window_identity', 'queue'):
            self.assertTrue(list(violations({(owner, 'packs'): 'where'}, set())), owner)
        self.assertTrue(list(violations({('ocr_onnx', 'packs'): 'where'}, set())))
        self.assertFalse(list(violations({('window', 'dispatch'): 'x', ('frames', 'window_identity'): 'y'}, set())))

    def test_window_delivery_is_injected_only_by_the_native_host(self):
        edges = [('native_host', 'window_delivery'), ('window_delivery', 'input_control'),
                 ('window', 'input_control'), ('session_agent', 'input_control')]
        self.assertFalse(list(violations(dict.fromkeys(edges, 'ok'), set())))
        for edge in [('window', 'window_delivery'), ('service', 'window_delivery'),
                     ('input_control', 'window'), ('input_control', 'native_capture'),
                     ('window_delivery', 'session_agent'), ('window_delivery', 'scripts')]:
            self.assertTrue(list(violations({edge: 'where'}, set())), edge)

    def test_indirect_infrastructure_back_edge_includes_source_locations(self):
        edges = {('event', 'recognition'): 'first:1', ('recognition', 'engine'): 'second:2',
                 ('engine', 'packs'): 'third:3', ('packs', 'event'): 'fourth:4'}
        result = '\n'.join(violations(edges, set()))
        self.assertIn('event -> recognition -> engine -> packs', result)
        for loc in ('first:1', 'second:2', 'third:3'):
            self.assertIn(loc, result)
        del edges['packs', 'event']
        self.assertTrue(list(violations(edges, set())))
        del edges['engine', 'packs']
        self.assertFalse(list(violations(edges, set())))

    def test_pure_one_way_cycle_is_an_error_even_outside_protected_modules(self):
        edges = {('a', 'b'): 'a:4', ('b', 'c'): 'b:1', ('c', 'a'): 'c:3'}
        self.assertEqual(list(violations(edges, set())), ['multi-hop cycle a -> b -> c -> a: a:4, b:1, c:3'])
        edges['b', 'a'] = 'b:2'
        self.assertFalse(list(violations(edges, {('a', 'b')})))
        edges['c', 'd'] = 'c:5'
        edges['d', 'b'] = 'd:1'
        self.assertTrue(list(violations(edges, {('a', 'b')})))

    def test_cycle_witnesses_skip_pairs_and_include_mixed_cycles(self):
        from tools.check_architecture import cycles
        edges = {('a', 'b'): 'a:1', ('b', 'a'): 'b:1', ('a', 'c'): 'a:2', ('c', 'd'): 'c:1'}
        self.assertEqual(cycles(edges), [])
        edges['d', 'a'] = 'd:1'
        edges['c', 'a'] = 'c:2'
        self.assertEqual(cycles(edges), [('a', 'c', 'd', 'a')])
        edges['d', 'b'] = 'd:2'
        self.assertIn(('a', 'c', 'd', 'b', 'a'), cycles(edges))
        self.assertEqual(cycles(edges), cycles(dict(reversed(list(edges.items())))))

    def test_isolated_rules_have_no_transport_or_storage(self):
        root = Path(__file__).resolve().parents[1] / 'src'
        for source in ('queue/state.rs', 'window_identity.rs', 'input_control.rs'):
            text = (root / source).read_text(encoding='utf8')
            for detail in ('crate::', 'serde_json', 'std::fs', 'std::net', 'std::process', 'std::time'):
                self.assertNotIn(detail, text)


    def test_script_policies_only_consume_business_data(self):
        root = Path(__file__).resolve().parents[1] / 'src/scripts'
        for module in ('patrol/policy.rs', 'queue_policy.rs'):
            policy = (root / module).read_text(encoding='utf8')
            for detail in ('yomori', 'serde_json', 'std::fs', 'std::net', 'std::process', 'std::time',
                           'isRunning', 'hasAbnormal', 'controlAllowed', 'patrolIdle', 'crate::'):
                with self.subTest(module=module, detail=detail):
                    self.assertNotIn(detail, policy)
