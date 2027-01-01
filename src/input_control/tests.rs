use super::*;

#[derive(Default)]
struct Fake {
    calls: Vec<&'static str>,
    fail: Option<&'static str>,
}
impl Fake {
    fn step(&mut self, step: &'static str) -> bool {
        self.calls.push(step);
        self.fail != Some(step)
    }
}
impl Pair for Fake {
    fn ready(&mut self) -> bool {
        self.step("ready")
    }
    fn press(&mut self) -> Option<bool> {
        if self.fail == Some("changed") {
            None
        } else {
            Some(self.step("down"))
        }
    }
    fn release(&mut self) -> bool {
        self.step("up")
    }
    fn settled(&mut self) -> bool {
        self.step("settled")
    }
}

#[test]
fn every_attempted_press_has_one_cleanup_even_after_uncertainty() {
    for fail in [None, Some("down"), Some("up"), Some("settled")] {
        let mut fake = Fake {
            fail,
            ..Default::default()
        };
        let outcome = deliver(&mut fake, || true, || true);
        assert_eq!(
            outcome,
            if fail.is_none() {
                Outcome::Paired
            } else {
                Outcome::Unknown
            }
        );
        assert_eq!(fake.calls.iter().filter(|s| **s == "down").count(), 1);
        assert_eq!(fake.calls.iter().filter(|s| **s == "up").count(), 1);
    }
}

#[test]
fn refuse_before_press_but_revocation_during_hold_only_releases() {
    let mut fake = Fake::default();
    assert_eq!(deliver(&mut fake, || false, || panic!()), Outcome::Refused);
    assert_eq!(fake.calls, ["ready"]);
    fake.calls.clear();
    assert_eq!(deliver(&mut fake, || true, || false), Outcome::Unknown);
    assert_eq!(fake.calls, ["ready", "down", "up"]);
    fake.calls.clear();
    fake.fail = Some("changed");
    assert_eq!(deliver(&mut fake, || true, || panic!()), Outcome::Refused);
    assert_eq!(fake.calls, ["ready"]);
    fake.calls.clear();
    fake.fail = Some("ready");
    assert_eq!(
        deliver(&mut fake, || panic!(), || panic!()),
        Outcome::Refused
    );
    assert_eq!(fake.calls, ["ready"]);
}

#[test]
fn unwind_during_hold_cannot_leave_a_press_or_retry_release() {
    let mut fake = Fake::default();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deliver(&mut fake, || true, || panic!("cancelled"))
    }));
    assert_eq!(fake.calls, ["ready", "down", "up"]);
}

#[test]
fn only_bounded_client_points_and_single_non_system_keys() {
    assert!(Stroke::click(31, 23, [32, 24]).is_some());
    assert!(Stroke::click(32, 0, [32, 24]).is_none());
    assert!(Stroke::click(0, 24, [32, 24]).is_none());
    assert!(Stroke::click(32768, 0, [65535, 24]).is_none());
    for (vk, ms) in [(0x5b, 60), (0x12, 10), (0x73, 100), (b'W', 0), (b'W', 2001)] {
        assert!(Stroke::key(vk, ms).is_none());
    }
    for vk in [b'W', b'0', 0x0d, 0x1b, 0x20, 0x27] {
        assert_eq!(Stroke::key(vk, 2000).unwrap().hold_ms(), 2000);
    }
}
