//! The real graph loop with deterministic observations, no stream, clock or controller.
use super::*;
use crate::modules::Program;
use serde_json::json;
use std::collections::VecDeque;

#[derive(Default)]
struct Fake {
    next: VecDeque<&'static str>,
    calls: Vec<&'static str>,
    fail: &'static str,
    visible: [bool; 2],
    areas: Vec<[u32; 4]>,
}
impl Fake {
    fn new(steps: &[&'static str]) -> Self {
        Self {
            next: steps.iter().copied().collect(),
            ..Self::default()
        }
    }
    fn call(&mut self, name: &'static str) -> Result<()> {
        self.calls.push(name);
        ensure!(name != self.fail, "{name}");
        Ok(())
    }
}
impl Observation for Fake {
    type Binding = usize;
    fn observe<'a>(
        &mut self,
        cursor: &Cursor<'a>,
        previous: Option<&'a Node>,
    ) -> Result<(Step<'a>, usize)> {
        self.call("observe")?;
        let id = self.next.pop_front().expect("unexpected extra observation");
        let node = cursor.graph().nodes.iter().find(|n| n.id == id).unwrap();
        let area = cursor.step_area(previous)?;
        self.areas.push(area);
        Ok((
            Step {
                node,
                previous,
                area,
            },
            self.calls.len(),
        ))
    }
    fn observed(&mut self, _: &str) {}
    fn decision(&mut self, _: bool, _: &str, _: &Node, _: bool) -> Result<()> {
        self.call("decision")
    }
    fn advanced(&mut self, _: &str) {
        self.calls.push("advance");
    }
}
impl Dispatch for Fake {
    type Applied = ();
    fn dispatch(
        &mut self,
        _: &Step<'_>,
        _: &Cursor<'_>,
        binding: usize,
        action: Action<'_>,
    ) -> Result<Delivery<()>> {
        assert_eq!(binding + 1, self.calls.len());
        if self.fail == "move" {
            self.calls.push("move");
            return Ok(Delivery::PrepositionLost(anyhow::anyhow!("lost")));
        }
        self.call(match action {
            Action::Click(_) => "click",
            Action::Wait => "wait",
            Action::Sequence => "sequence",
            Action::Key(_) => "key",
        })?;
        Ok(Delivery::Applied(()))
    }
    fn record(&mut self, _: &Node, _: &()) -> Result<()> {
        self.call("record")
    }
    fn restart(&mut self, _: &Node) -> Result<()> {
        self.call("restart")
    }
    fn post_check(&mut self, _: &Node, _: &(), _: bool) -> Result<([bool; 2], bool)> {
        self.call("post")?;
        Ok((self.visible, self.fail != "late"))
    }
    fn receipt(_: ()) -> Option<Value> {
        Some(json!("ack"))
    }
    fn transition(&mut self, _: (), _: Value) {
        self.calls.push("transition");
    }
}

fn program(budget: usize) -> Result<Program> {
    Program::from_reader("demo", |_| {
        Ok(
            json!({"entry":"start","size":[32,32],"budget":budget,"nodes":[
                {"id":"start","skill":"click","click":[4,5],"region":[0,0,16,16],"sha256":"a".repeat(64),"preposition":true,"next":["exit"]},
                {"id":"exit","skill":"click_handoff","click":[22,7],"region":[16,0,16,16],"sha256":"b".repeat(64),"next":[]}
            ]}),
        )
    })
}
fn rules(live: bool) -> Rules<'static> {
    Rules {
        live,
        segments: 1,
        root_budget: 4,
        ignore_loop: false,
        reviewed_entry: None,
    }
}

#[test]
fn preview_and_failed_checks_never_dispatch() -> Result<()> {
    let p = program(4)?;
    let mut io = Fake::new(&["start"]);
    let report = drive(Cursor::new(&p)?, None, rules(false), &mut io)?;
    assert!(matches!(
        report.outcome,
        Outcome::Preview {
            reason: "before_click",
            ..
        }
    ));
    assert!(report.trace.is_empty());
    assert_eq!(io.calls, ["observe", "decision"]);
    assert_eq!(io.areas, [[0, 0, 16, 16]]);
    let mut io = Fake::new(&["start"]);
    let entry = json!("exit");
    let changed = Rules {
        reviewed_entry: Some(&entry),
        ..rules(true)
    };
    assert!(drive(Cursor::new(&p)?, None, changed, &mut io).is_err());
    assert_eq!(io.calls, ["observe"]);
    let mut io = Fake::new(&["exit"]);
    assert!(drive(Cursor::new(&p)?, None, rules(true), &mut io).is_err());
    assert_eq!(io.calls, ["observe"]);
    let empty = program(0)?;
    let mut io = Fake::new(&["start"]);
    assert!(drive(Cursor::new(&empty)?, None, rules(true), &mut io).is_err());
    assert!(!io.calls.contains(&"click"));
    Ok(())
}

#[test]
fn dispatch_is_recorded_before_restart_and_never_retried() -> Result<()> {
    let p = program(4)?;
    for failure in ["observe", "decision", "move", "click", "record", "restart"] {
        let mut io = Fake::new(&["start"]);
        io.fail = failure;
        let result = drive(Cursor::new(&p)?, None, rules(true), &mut io);
        assert_eq!(io.calls.last(), Some(&failure));
        assert_eq!(io.calls.iter().filter(|&&call| call == failure).count(), 1);
        if matches!(failure, "restart" | "move") {
            let report = result?;
            assert!(
                matches!(report.outcome, Outcome::CaptureLost {preposition,..} if preposition == (failure == "move"))
            );
            if failure == "restart" {
                assert_eq!(report.trace, ["start"]);
                assert_eq!(
                    io.calls,
                    ["observe", "decision", "click", "record", "restart"]
                );
            } else {
                assert!(report.trace.is_empty());
            }
        } else {
            assert!(result.is_err());
        }
    }
    Ok(())
}

#[test]
fn segments_require_two_absences_remaining_budget_and_time() -> Result<()> {
    for (budget, visible, late, count) in [
        (4, [false, false], false, 2),
        (3, [false, false], false, 1),
        (4, [false, true], false, 1),
        (4, [false, false], true, 1),
    ] {
        let p = program(budget)?;
        let mut io = Fake::new(&["start", "exit", "start", "exit"]);
        io.visible = visible;
        if late {
            io.fail = "late";
        }
        let rules = Rules {
            segments: 2,
            root_budget: budget,
            ..rules(true)
        };
        let report = drive(Cursor::new(&p)?, None, rules, &mut io)?;
        assert!(
            matches!(report.outcome, Outcome::Handoff {segment,receipt:Some(_),..} if segment == count)
        );
        assert_eq!(report.trace.len(), count as usize * 2);
    }
    Ok(())
}

#[test]
fn resumed_cursor_does_not_replay_its_previous_action() -> Result<()> {
    let p = program(2)?;
    let mut cursor = Cursor::new(&p)?;
    let previous = &cursor.graph().nodes[0];
    cursor.advance(previous)?;
    let mut io = Fake::new(&["exit"]);
    let report = drive(cursor, Some(previous), rules(true), &mut io)?;
    assert_eq!(report.trace, ["exit"]);
    assert_eq!(io.areas, [[0, 0, 32, 16]]);
    assert_eq!(
        io.calls,
        ["observe", "decision", "click", "record", "restart", "post"]
    );
    Ok(())
}
