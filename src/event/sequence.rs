//! Explicit schema 2. Neither raw RPC nor an executable string is a valid action.
use super::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub at_ms: u64,
    #[serde(default)]
    pub late_ms: Option<u64>,
    pub command: Command,
    pub when: Option<Gate>,
    pub release_when: Option<Gate>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Keys {
        keys: Vec<String>,
        hold_ms: u64,
    },
    Drag {
        from: [u32; 2],
        to: [u32; 2],
        steps: u32,
        hold_ms: u64,
    },
    MoveRelative {
        dx: i32,
        dy: i32,
    },
}
impl Action {
    pub fn cost(&self) -> usize {
        match &self.command {
            Command::Keys { keys, .. } => keys.len(),
            Command::Drag { steps, .. } => 2 + *steps as usize,
            Command::MoveRelative { .. } => 1,
        }
    }
    pub fn tolerance(&self) -> u64 {
        self.late_ms.unwrap_or(150)
    }
}
impl Node {
    pub fn cost(&self) -> usize {
        self.sequence.iter().map(Action::cost).sum::<usize>().max(1)
    }
    pub(super) fn validate_sequence(&self, graph: &Graph) -> Result<()> {
        if self.sequence.is_empty() {
            ensure!(
                graph.size.is_none() || self.skill.as_deref() != Some("sequence"),
                "empty sequence"
            );
            return Ok(());
        }
        ensure!(
            graph.schema == Some(2)
                && graph.size.is_some()
                && self.skill.as_deref() == Some("sequence")
                && self.call.is_none()
                && self.click.is_none()
                && self.key.is_none()
                && !self.next.is_empty()
                && self.sequence.len() <= 16
                && !self.preposition
                && self.mask.is_none()
                && self.template.is_none()
                && !self.white_text,
            "invalid sequence node"
        );
        let [x, y, w, h] = self
            .region
            .ok_or_else(|| anyhow::anyhow!("missing sequence anchor"))?;
        let inside = |[a, b]: [u32; 2]| {
            (x..x.saturating_add(w)).contains(&a) && (y..y.saturating_add(h)).contains(&b)
        };
        let mut end = 0;
        for a in &self.sequence {
            for gate in a.when.iter().chain(&a.release_when) {
                gate.validate(graph.size.unwrap())?;
            }
            ensure!(
                a.release_when.is_none() || matches!(a.command, Command::Keys { .. }),
                "conditional release requires keys"
            );
            ensure!(
                a.when.is_none() || matches!(a.command, Command::Keys { .. }),
                "gated action requires keys"
            );
            ensure!(
                (1..=500).contains(&a.tolerance()) && (end..=10000).contains(&a.at_ms),
                "overlap or invalid timing"
            );
            let hold = match &a.command {
                Command::Keys { keys, hold_ms } => {
                    let mut seen = HashSet::new();
                    ensure!(
                        (1..=4).contains(&keys.len())
                            && keys.iter().all(|k| matches!(
                                k.as_str(),
                                "up" | "down" | "left" | "right" | "space" | "esc"
                            ) && seen.insert(k)),
                        "invalid game keys"
                    );
                    *hold_ms
                }
                Command::Drag {
                    from,
                    to,
                    steps,
                    hold_ms,
                } => {
                    ensure!(
                        inside(*from)
                            && inside(*to)
                            && from != to
                            && (1..=16).contains(steps)
                            && *hold_ms >= u64::from(*steps) * 8,
                        "invalid drag"
                    );
                    *hold_ms
                }
                Command::MoveRelative { dx, dy } => {
                    ensure!(
                        (*dx != 0 || *dy != 0)
                            && dx.unsigned_abs() <= 2000
                            && dy.unsigned_abs() <= 2000,
                        "invalid movement"
                    );
                    1
                }
            };
            ensure!((1..=1200).contains(&hold), "invalid hold");
            end = a.at_ms + hold;
        }
        ensure!(
            end <= 10000 && self.cost() <= graph.budget,
            "sequence budget"
        );
        Ok(())
    }
}
#[test]
fn schema_and_budget_are_not_optional() -> Result<()> {
    let mut graph = json!({"schema":2,"entry":"a","budget":2,"size":[32,32],"nodes":[{"id":"a","region":[0,0,8,8],"sha256":"a".repeat(64),"skill":"sequence","sequence":[{"at_ms":0,"command":{"kind":"keys","keys":["left","space"],"hold_ms":80}}],"next":["b"]},{"id":"b","region":[0,0,8,8],"sha256":"b".repeat(64),"next":[]}]});
    assert_eq!(validate(&graph)?.0.nodes[0].cost(), 2);
    graph["budget"] = json!(1);
    assert!(validate(&graph).is_err());
    graph["budget"] = json!(3);
    graph["schema"] = Value::Null;
    assert!(validate(&graph).is_err());
    graph["schema"] = json!(2);
    for bad in [
        json!({"kind":"raw"}),
        json!({"kind":"keys","keys":["ctrl","v"],"hold_ms":40}),
        json!({"kind":"keys","keys":["space"],"hold_ms":4000}),
        json!({"kind":"move_relative","dx":1,"dy":0,"extra":true}),
    ] {
        graph["nodes"][0]["sequence"][0]["command"] = bad;
        assert!(validate(&graph).is_err());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub region: [u32; 4],
    pub timeout_ms: u64,
    pub max_age_ms: u64,
    pub test: Test,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Test {
    Anchor {
        sha256: String,
        absent: bool,
    },
    Stable {
        changed: bool,
    },
    Template {
        sha256: String,
        template: crate::recognition::Template,
    },
    Text {
        label: String,
    },
    Crossing {
        color: Box<crate::recognition::ColorBlobSpec>,
        axis: usize,
        increasing: bool,
        line: u32,
        band: u32,
    },
}
impl Gate {
    fn validate(&self, size: [u32; 2]) -> Result<()> {
        let [x, y, w, h] = self.region;
        ensure!(
            (8..=512).contains(&w)
                && (8..=512).contains(&h)
                && x.saturating_add(w) <= size[0]
                && y.saturating_add(h) <= size[1]
                && (1..=5000).contains(&self.timeout_ms)
                && (1..=500).contains(&self.max_age_ms),
            "invalid gate bounds"
        );
        match &self.test {
            Test::Crossing {
                color,
                axis,
                line,
                band,
                ..
            } => {
                ensure!(
                    *axis < 2
                        && color.select == "unique"
                        && color.search_region.is_none()
                        && color.min_fill_ratio.is_some_and(|f| f >= 0.25)
                        && color.max_drift_px > 0.0
                        && *band > 0
                        && *line > *band
                        && line.saturating_add(*band) < [w, h][*axis],
                    "invalid trajectory gate"
                );
                color.validate([w, h])?;
            }
            Test::Template { template, sha256 } => template.validate(self.region, sha256)?,
            Test::Anchor { sha256, .. } => validate_anchor(self.region, sha256, false, size)?,
            Test::Text { label } => ensure!(
                matches!(
                    label.as_str(),
                    "ready" | "start" | "finish" | "准备" | "开始" | "结束"
                ),
                "text outside allowlist"
            ),
            Test::Stable { .. } => (),
        }
        Ok(())
    }
}
