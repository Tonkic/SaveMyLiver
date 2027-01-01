//! Yomori task compatibility without owning the transport or queue guards.
//!
//! This adapter is deliberately data-only at the boundary: callers provide the
//! tool definitions and an existing [`crate::yomori::Backend`]. Discovery is
//! read-only. Planning only maps an already reviewed identity to wire fields;
//! it never starts a task, edits a calendar, or retries an uncertain receipt.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

use crate::yomori::{Backend, Protocol};

mod inventory;
pub(crate) use inventory::inventory;

const LEGACY_TASKS: &str = "yomori_tasks";
const STATUS_TOOL: &str = "yomori_status";
const LIBRARY_TOOLS: [&str; 2] = ["yomori_config", "yomori_scripts"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TaskApi {
    Legacy,
    Calendar,
    Unsupported,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Capabilities {
    pub(crate) api: TaskApi,
    pub(crate) task_tool: Option<String>,
    pub(crate) library_tool: Option<String>,
    pub(crate) can_list: bool,
    pub(crate) can_plan: bool,
    pub(crate) can_submit: bool,
    pub(crate) can_status: bool,
}

impl Capabilities {
    pub(crate) fn supported(&self) -> bool {
        self.api != TaskApi::Unsupported && self.can_list && self.can_status
    }

    fn require(&self, operation: &str) -> Result<()> {
        ensure!(
            self.supported(),
            "Yomori task protocol does not support {operation}"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Channel {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    pub(crate) state: Option<String>,
    pub(crate) online: Option<bool>,
    pub(crate) ready: Option<bool>,
    pub(crate) input_locked: Option<bool>,
}

impl Channel {
    pub(crate) fn is_ready(&self) -> bool {
        self.state.as_deref() == Some("Connected")
            && self.online == Some(true)
            && self.ready == Some(true)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TaskIdentity {
    Legacy {
        task_id: String,
        channel_id: String,
        digest: Option<String>,
    },
    Calendar {
        channel_id: String,
        day: String,
        rule: String,
        slot_id: String,
        revision: u64,
        step_indices: Vec<u32>,
    },
}

impl TaskIdentity {
    pub(crate) fn channel_id(&self) -> &str {
        match self {
            Self::Legacy { channel_id, .. } | Self::Calendar { channel_id, .. } => channel_id,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TaskCard {
    pub(crate) identity: TaskIdentity,
    pub(crate) name: String,
    pub(crate) enabled: Option<bool>,
    pub(crate) state: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum StartSelection {
    Legacy {
        channel_id: String,
        task_ids: Vec<String>,
    },
    Calendar {
        channel_id: String,
        day: String,
        rule: String,
        slot_id: String,
        revision: u64,
        step_indices: Vec<u32>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StartPlan {
    pub(crate) api: TaskApi,
    pub(crate) channel_id: String,
    pub(crate) preview_request: Option<Value>,
    pub(crate) request: Value,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SubmitReceipt {
    Submitted {
        batch_id: String,
        run_id: Option<String>,
    },
    Rejected {
        reason: String,
    },
    Unknown {
        detail: String,
    },
}
fn tool<'a>(definitions: &'a [Value], name: &str) -> Option<&'a Value> {
    let mut matches = definitions
        .iter()
        .filter(|item| item.get("name").and_then(Value::as_str) == Some(name));
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn properties(tool: &Value) -> Option<&serde_json::Map<String, Value>> {
    tool.get("inputSchema")?.get("properties")?.as_object()
}

fn action_variant<'a>(tool: &'a Value, action: &str) -> Option<&'a Value> {
    let props = properties(tool)?;
    let action_schema = props.get("action")?;
    if action_schema
        .get("enum")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(action)))
    {
        return Some(tool);
    }
    action_schema
        .get("oneOf")?
        .as_array()?
        .iter()
        .find(|variant| {
            variant.get("const").and_then(Value::as_str) == Some(action)
                || variant
                    .get("properties")
                    .and_then(Value::as_object)
                    .and_then(|props| props.get("action"))
                    .and_then(|action| action.get("const"))
                    .and_then(Value::as_str)
                    == Some(action)
        })
}

fn action_has(tool: &Value, action: &str, field: &str) -> bool {
    action_variant(tool, action).is_some_and(|variant| {
        properties(variant).is_some_and(|props| props.contains_key(field))
            || variant
                .get("properties")
                .and_then(Value::as_object)
                .is_some_and(|props| props.contains_key(field))
    })
}

fn action_supported(tool: &Value, action: &str) -> bool {
    action_variant(tool, action).is_some()
}

fn first_named_tool(definitions: &[Value], names: &[&str]) -> Option<String> {
    names
        .iter()
        .find(|name| tool(definitions, name).is_some())
        .map(|name| (*name).to_owned())
}

fn unsupported_capabilities(can_status: bool) -> Capabilities {
    Capabilities {
        api: TaskApi::Unsupported,
        task_tool: None,
        library_tool: None,
        can_list: false,
        can_plan: false,
        can_submit: false,
        can_status,
    }
}

/// Detect a protocol from the advertised schemas, not from a version string.
/// Any partial calendar surface is unsupported and must not fall back to the
/// legacy task-number protocol.
pub(crate) fn detect(definitions: &[Value], protocol: &Protocol) -> Capabilities {
    let can_status = tool(definitions, STATUS_TOOL).is_some();
    let calendar_signal = definitions.iter().any(|candidate| {
        candidate.get("name").and_then(Value::as_str) == Some(LEGACY_TASKS)
            && (action_supported(candidate, "preview")
                || action_has(candidate, "list", "rule")
                || action_has(candidate, "list", "day")
                || action_has(candidate, "start", "slot_id")
                || action_has(candidate, "start", "expected_revision")
                || action_has(candidate, "start", "step_indices"))
    });
    if calendar_signal {
        let Some(candidate) = tool(definitions, LEGACY_TASKS) else {
            return unsupported_capabilities(can_status);
        };
        let complete = action_supported(candidate, "list")
            && action_supported(candidate, "preview")
            && action_supported(candidate, "start")
            && ["rule", "day"]
                .iter()
                .all(|field| action_has(candidate, "list", field))
            && [
                "day",
                "rule",
                "slot_id",
                "expected_revision",
                "step_indices",
            ]
            .iter()
            .all(|field| {
                action_has(candidate, "preview", field) && action_has(candidate, "start", field)
            })
            && ["list", "preview", "start"]
                .iter()
                .all(|action| action_has(candidate, action, "channel_id"))
            && !action_has(candidate, "start", "tasks");
        if !complete {
            return unsupported_capabilities(can_status);
        }
        return Capabilities {
            api: TaskApi::Calendar,
            task_tool: Some(LEGACY_TASKS.to_owned()),
            library_tool: first_named_tool(definitions, &LIBRARY_TOOLS),
            can_list: true,
            can_plan: true,
            can_submit: true,
            can_status,
        };
    }

    let legacy_tool = tool(definitions, LEGACY_TASKS);
    let legacy_complete = legacy_tool.is_some_and(|candidate| {
        action_supported(candidate, "list")
            && action_supported(candidate, "start")
            && action_has(candidate, "start", "channel")
            && action_has(candidate, "start", "tasks")
    });
    if legacy_complete && protocol.tasks {
        return Capabilities {
            api: TaskApi::Legacy,
            task_tool: Some(LEGACY_TASKS.to_owned()),
            library_tool: first_named_tool(definitions, &LIBRARY_TOOLS),
            can_list: true,
            can_plan: true,
            can_submit: true,
            can_status,
        };
    }
    unsupported_capabilities(can_status)
}

fn id(value: &Value, field: &str) -> Result<String> {
    let value = value
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .with_context(|| format!("missing {field}"))?;
    ensure!(
        value.len() <= 256 && !value.chars().any(char::is_control),
        "invalid {field}"
    );
    Ok(value.to_owned())
}

fn optional_text(value: &Value, fields: &[&str]) -> Option<String> {
    fields.iter().find_map(|field| {
        value
            .get(*field)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn required_revision(value: &Value) -> Result<u64> {
    value
        .get("expected_revision")
        .and_then(Value::as_u64)
        .or_else(|| value.get("revision").and_then(Value::as_u64))
        .or_else(|| {
            value
                .get("expected_revision")
                .and_then(Value::as_str)?
                .parse()
                .ok()
        })
        .or_else(|| value.get("revision").and_then(Value::as_str)?.parse().ok())
        .context("missing or invalid calendar revision")
}

fn steps(value: &Value) -> Result<Vec<u32>> {
    let items = value
        .get("step_indices")
        .and_then(Value::as_array)
        .context("missing calendar step_indices")?;
    ensure!(
        !items.is_empty() && items.len() <= 128,
        "invalid calendar step_indices"
    );
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let step = item
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .context("invalid calendar step index")?;
        ensure!(
            out.last().is_none_or(|previous| *previous < step),
            "duplicate or unordered calendar step index"
        );
        out.push(step);
    }
    Ok(out)
}

fn task_rows(reply: &Value) -> Result<&Vec<Value>> {
    ["tasks", "items", "entries"]
        .iter()
        .find_map(|key| reply[*key].as_array())
        .context("missing Yomori task rows")
}
fn ensure_complete_snapshot(reply: &Value) -> Result<()> {
    ensure!(
        reply.get("error").is_none_or(Value::is_null)
            && ["isError", "hasMore", "truncated"]
                .iter()
                .all(|key| { reply.get(*key).is_none_or(|value| value == false) })
            && ["success", "ok"]
                .iter()
                .all(|key| { reply.get(*key).is_none_or(|value| value == true) }),
        "failed or truncated Yomori task snapshot"
    );
    ensure!(
        reply.get("nextCursor").is_none_or(Value::is_null),
        "paginated Yomori task snapshot"
    );
    Ok(())
}

fn parse_legacy(row: &Value) -> Result<TaskCard> {
    let task_id = id(row, "taskId").or_else(|_| id(row, "task_id"))?;
    let channel_id = id(row, "channelId").or_else(|_| id(row, "channel_id"))?;
    let digest = optional_text(row, &["taskDigest", "task_digest", "digest"]);
    Ok(TaskCard {
        identity: TaskIdentity::Legacy {
            task_id,
            channel_id,
            digest,
        },
        name: optional_text(row, &["name", "label"]).unwrap_or_else(|| "未命名任务".into()),
        enabled: row["enabled"].as_bool(),
        state: optional_text(row, &["state", "badge", "status"]),
    })
}

fn parse_calendar(row: &Value) -> Result<TaskCard> {
    let channel_id = id(row, "channel_id").or_else(|_| id(row, "channelId"))?;
    let day = id(row, "day").or_else(|_| id(row, "date"))?;
    let rule = id(row, "rule").or_else(|_| id(row, "rule_id"))?;
    let slot_id = id(row, "slot_id").or_else(|_| id(row, "slotId"))?;
    let revision = required_revision(row)?;
    let step_indices = steps(row)?;
    Ok(TaskCard {
        identity: TaskIdentity::Calendar {
            channel_id,
            day,
            rule,
            slot_id,
            revision,
            step_indices,
        },
        name: optional_text(row, &["name", "label"]).unwrap_or_else(|| "未命名日历任务".into()),
        enabled: row["enabled"].as_bool(),
        state: optional_text(row, &["state", "status", "badge"]),
    })
}

/// Read the controller status and reject duplicate/empty channel identities.
pub(crate) fn discover_channels<B: Backend>(api: &B, caps: &Capabilities) -> Result<Vec<Channel>> {
    caps.require("channel discovery")?;
    let status = api.call(STATUS_TOOL, json!({"log_lines": 0}))?;
    let rows = status["channels"]
        .as_array()
        .context("missing Yomori channels")?;
    let mut seen = BTreeSet::new();
    let mut channels = Vec::with_capacity(rows.len());
    for row in rows {
        let channel_id = id(row, "id")?;
        ensure!(
            seen.insert(channel_id.clone()),
            "ambiguous Yomori channel ID"
        );
        channels.push(Channel {
            id: channel_id,
            name: optional_text(row, &["name", "channelName"]),
            state: optional_text(row, &["state"]),
            online: row["agentOnline"]
                .as_bool()
                .or_else(|| row["online"].as_bool()),
            ready: row["mcpReady"].as_bool().or_else(|| row["ready"].as_bool()),
            input_locked: row["inputLocked"]
                .as_bool()
                .or_else(|| row["input_locked"].as_bool()),
        });
    }
    Ok(channels)
}

/// Discover tasks using the selected wire protocol. Calendar discovery is
/// scoped by explicit channel, day and rule; legacy discovery ignores calendar fields.
pub(crate) fn discover_tasks<B: Backend>(
    api: &B,
    caps: &Capabilities,
    channel_id: Option<&str>,
    day: Option<&str>,
    rule: Option<&str>,
    expected_revision: Option<u64>,
) -> Result<Vec<TaskCard>> {
    caps.require("task discovery")?;
    let tool = caps.task_tool.as_deref().context("missing task tool")?;
    let reply = match caps.api {
        TaskApi::Legacy => api.call(tool, json!({"action": "list"}))?,
        TaskApi::Calendar => {
            let channel_id = channel_id.context("calendar discovery requires channel_id")?;
            let day = day.context("calendar discovery requires day")?;
            let rule = rule.context("calendar discovery requires rule")?;
            api.call(
                tool,
                json!({"action":"list","channel_id":channel_id,"day":day,"rule":rule}),
            )?
        }
        TaskApi::Unsupported => bail!("unsupported Yomori task protocol"),
    };
    ensure_complete_snapshot(&reply)?;
    let rows = task_rows(&reply)?;
    let mut seen = BTreeSet::new();
    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        if caps.api == TaskApi::Legacy
            && let Some(target) = channel_id
            && row
                .get("channelId")
                .or_else(|| row.get("channel_id"))
                .and_then(Value::as_str)
                .is_some_and(|owner| !owner.eq_ignore_ascii_case(target))
        {
            continue;
        }
        let card = match caps.api {
            TaskApi::Legacy => parse_legacy(row)?,
            TaskApi::Calendar => parse_calendar(row)?,
            TaskApi::Unsupported => unreachable!(),
        };
        match &card.identity {
            TaskIdentity::Legacy {
                channel_id: owner, ..
            } => {
                if let Some(target) = channel_id {
                    ensure!(
                        owner.eq_ignore_ascii_case(target),
                        "task bound to another channel"
                    );
                }
            }
            TaskIdentity::Calendar {
                channel_id: owner,
                day: actual_day,
                rule: actual_rule,
                revision,
                ..
            } => {
                ensure!(
                    channel_id.is_some_and(|target| owner.eq_ignore_ascii_case(target)),
                    "calendar task bound to another channel"
                );
                ensure!(
                    day.is_some_and(|target| actual_day == target),
                    "calendar task returned another day"
                );
                ensure!(
                    rule.is_some_and(|target| actual_rule == target),
                    "calendar task returned another rule"
                );
                if let Some(expected) = expected_revision {
                    ensure!(*revision == expected, "calendar task revision changed");
                }
            }
        }
        let key = identity_key(&card.identity);
        ensure!(seen.insert(key), "ambiguous task binding");
        result.push(card);
    }
    Ok(result)
}

fn identity_key(identity: &TaskIdentity) -> String {
    match identity {
        TaskIdentity::Legacy {
            task_id,
            channel_id,
            ..
        } => {
            format!(
                "legacy:{}:{}",
                channel_id.to_ascii_lowercase(),
                task_id.to_ascii_lowercase()
            )
        }
        TaskIdentity::Calendar {
            channel_id,
            day,
            rule,
            slot_id,
            revision,
            ..
        } => format!(
            "calendar:{}:{}:{}:{}:{}",
            channel_id.to_ascii_lowercase(),
            day,
            rule,
            slot_id,
            revision
        ),
    }
}

fn valid_selection(selection: &StartSelection) -> Result<()> {
    match selection {
        StartSelection::Legacy {
            channel_id,
            task_ids,
        } => {
            ensure!(
                !channel_id.trim().is_empty() && !task_ids.is_empty() && task_ids.len() <= 16,
                "invalid legacy task selection"
            );
            let mut seen = BTreeSet::new();
            for task_id in task_ids {
                ensure!(
                    !task_id.trim().is_empty() && seen.insert(task_id),
                    "duplicate or empty legacy task ID"
                );
            }
        }
        StartSelection::Calendar {
            channel_id,
            day,
            rule,
            slot_id,
            revision: _,
            step_indices,
        } => {
            ensure!(
                !channel_id.trim().is_empty()
                    && !day.trim().is_empty()
                    && !rule.trim().is_empty()
                    && !slot_id.trim().is_empty(),
                "incomplete calendar task identity"
            );
            ensure!(
                !step_indices.is_empty() && step_indices.len() <= 128,
                "invalid calendar step selection"
            );
        }
    }
    Ok(())
}

/// Map a reviewed identity to a protocol-specific plan. This function never
/// performs the subsequent `submit` call.
pub(crate) fn plan_start(caps: &Capabilities, selection: StartSelection) -> Result<StartPlan> {
    caps.require("task planning")?;
    ensure!(caps.can_plan, "Yomori task planning is unavailable");
    valid_selection(&selection)?;
    match (caps.api, selection) {
        (
            TaskApi::Legacy,
            StartSelection::Legacy {
                channel_id,
                task_ids,
            },
        ) => Ok(StartPlan {
            api: TaskApi::Legacy,
            channel_id: channel_id.clone(),
            preview_request: None,
            request: json!({"action":"start","channel":channel_id,"tasks":task_ids}),
        }),
        (
            TaskApi::Calendar,
            StartSelection::Calendar {
                channel_id,
                day,
                rule,
                slot_id,
                revision,
                step_indices,
            },
        ) => {
            let fields = json!({"channel_id":channel_id,"day":day,"rule":rule,"slot_id":slot_id,"expected_revision":revision,"step_indices":step_indices});
            let mut preview_request = fields.clone();
            preview_request["action"] = json!("preview");
            let mut request = fields;
            request["action"] = json!("start");
            Ok(StartPlan {
                api: TaskApi::Calendar,
                channel_id: channel_id.clone(),
                preview_request: Some(preview_request),
                request,
            })
        }
        (TaskApi::Legacy, StartSelection::Calendar { .. }) => {
            bail!("calendar identity cannot be submitted through the legacy task API")
        }
        (TaskApi::Calendar, StartSelection::Legacy { .. }) => {
            bail!("legacy task ID cannot be submitted through the calendar API")
        }
        (TaskApi::Unsupported, _) => bail!("unsupported Yomori task protocol"),
    }
}

fn receipt_detail(reply: &Value, fallback: &str) -> String {
    let raw = ["reason", "message", "error", "detail"]
        .iter()
        .find_map(|field| reply.get(*field).and_then(Value::as_str))
        .unwrap_or(fallback);
    let mut out = String::new();
    for token in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let bytes = token.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            out.push_str("<host_path>");
        } else {
            out.push_str(token);
        }
        if out.chars().count() >= 256 {
            break;
        }
    }
    out.chars().take(256).collect()
}

/// Parse a single submit response. Contradictory status/error fields win over
/// positive flags; only an explicit batch ID confirms submission.
pub(crate) fn parse_submit_receipt(reply: &Value) -> SubmitReceipt {
    let false_flag = ["success", "ok", "submitted", "started", "accepted"]
        .iter()
        .any(|field| reply.get(*field).and_then(Value::as_bool) == Some(false));
    let error = reply.get("isError").and_then(Value::as_bool) == Some(true)
        || reply.get("is_error").and_then(Value::as_bool) == Some(true)
        || reply.get("error").is_some_and(|value| !value.is_null());
    if false_flag || error {
        return SubmitReceipt::Rejected {
            reason: receipt_detail(reply, "Yomori rejected the task submission"),
        };
    }
    let positive = ["submitted", "started", "accepted", "success", "ok"]
        .iter()
        .any(|field| reply.get(*field).and_then(Value::as_bool) == Some(true));
    if positive {
        let Some(batch_id) = optional_text(reply, &["batch_id", "batchId"]) else {
            return SubmitReceipt::Unknown {
                detail: if optional_text(reply, &["run_id", "runId"]).is_some() {
                    "positive receipt has run_id but no batch_id".into()
                } else {
                    "positive receipt has no batch_id".into()
                },
            };
        };
        return SubmitReceipt::Submitted {
            batch_id,
            run_id: optional_text(reply, &["run_id", "runId"]),
        };
    }
    SubmitReceipt::Unknown {
        detail: receipt_detail(reply, "missing task submission acknowledgement"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn legacy_tools() -> Vec<Value> {
        vec![
            json!({"name":"yomori_status","inputSchema":{"properties":{}}}),
            json!({"name":"yomori_tasks","inputSchema":{"properties":{"action":{"enum":["list","start"]},"channel":{},"tasks":{}}}}),
        ]
    }

    fn calendar_tools() -> Vec<Value> {
        vec![
            json!({"name":"yomori_status","inputSchema":{"properties":{}}}),
            json!({"name":"yomori_tasks","inputSchema":{"properties":{
                "action":{"enum":["list","preview","start"]},
                "channel_id":{},"day":{},"rule":{},"slot_id":{},"expected_revision":{},"step_indices":{}
            }}}),
        ]
    }

    fn protocol(tasks: bool) -> Protocol {
        Protocol {
            tasks,
            ..Protocol::default()
        }
    }

    struct Fake {
        status: Value,
        reply: Value,
        calls: RefCell<Vec<(String, Value)>>,
    }

    impl Backend for Fake {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            self.calls.borrow_mut().push((name.to_owned(), args));
            match name {
                STATUS_TOOL => Ok(self.status.clone()),
                "yomori_tasks" => Ok(self.reply.clone()),
                _ => bail!("unexpected tool"),
            }
        }
    }

    #[test]
    fn calendar_and_ambiguous_tools_never_enable_legacy_submission() {
        let old = legacy_tools();
        assert!(Protocol::from_definitions(&old).tasks);
        assert!(!Protocol::from_definitions(&calendar_tools()).tasks);
        let mut mixed = old.clone();
        mixed[1]["inputSchema"]["properties"]["slot_id"] = json!({});
        assert!(!Protocol::from_definitions(&mixed).tasks);
        assert_eq!(
            detect(&mixed, &Protocol::from_definitions(&mixed)).api,
            TaskApi::Unsupported
        );
        let mut duplicate = old.clone();
        duplicate.push(old[1].clone());
        assert!(!Protocol::from_definitions(&duplicate).tasks);
        for bad in [
            json!({"hasMore":true}),
            json!({"truncated":"false"}),
            json!({"ok":false}),
        ] {
            assert!(ensure_complete_snapshot(&bad).is_err());
        }
    }

    #[test]
    fn detects_complete_legacy_surface_but_not_partial_calendar() {
        let caps = detect(&legacy_tools(), &protocol(true));
        assert_eq!(caps.api, TaskApi::Legacy);
        assert!(caps.can_submit);
        let mut partial = calendar_tools();
        partial[1]["inputSchema"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("step_indices");
        assert_eq!(detect(&partial, &protocol(true)).api, TaskApi::Unsupported);
    }

    #[test]
    fn calendar_discovery_requires_explicit_binding_fields() {
        let caps = detect(&calendar_tools(), &protocol(false));
        let fake = Fake {
            status: json!({"channels":[]}),
            reply: json!({"tasks":[{"channel_id":"ch","day":"2027-01-01","rule":"daily","slot_id":"slot","expected_revision":2,"step_indices":[1]}]}),
            calls: RefCell::default(),
        };
        let cards = discover_tasks(
            &fake,
            &caps,
            Some("ch"),
            Some("2027-01-01"),
            Some("daily"),
            Some(2),
        )
        .unwrap();
        assert_eq!(cards[0].identity.channel_id(), "ch");
        assert!(fake.calls.borrow()[0].1["day"] == "2027-01-01");

        let bad = Fake {
            reply: json!({"tasks":[{"channel_id":"other","day":"2027-01-01","rule":"daily","slot_id":"slot","expected_revision":2,"step_indices":[1]}]}),
            ..fake
        };
        assert!(
            discover_tasks(
                &bad,
                &caps,
                Some("ch"),
                Some("2027-01-01"),
                Some("daily"),
                Some(2)
            )
            .is_err()
        );
    }

    #[test]
    fn legacy_global_list_filters_unrelated_channels_without_confusing_binding() {
        let caps = detect(&legacy_tools(), &protocol(true));
        let fake = Fake {
            status: json!({"channels":[]}),
            reply: json!({"tasks":[
                {"taskId":"target","channelId":"ch","name":"daily"},
                {"taskId":"other","channelId":"other-ch","name":"daily"}
            ]}),
            calls: RefCell::default(),
        };
        let cards = discover_tasks(&fake, &caps, Some("ch"), None, None, None).unwrap();
        assert_eq!(cards.len(), 1);
        assert!(
            matches!(&cards[0].identity, TaskIdentity::Legacy { task_id, .. } if task_id == "target")
        );
    }

    #[test]
    fn calendar_discovery_rejects_revision_mismatch_and_truncation() {
        let caps = detect(&calendar_tools(), &protocol(false));
        let make = |reply| Fake {
            status: json!({"channels":[]}),
            reply,
            calls: RefCell::default(),
        };
        let revision = make(
            json!({"tasks":[{"channel_id":"ch","day":"2027-01-01","rule":"daily","slot_id":"slot","expected_revision":3,"step_indices":[1]}]}),
        );
        assert!(
            discover_tasks(
                &revision,
                &caps,
                Some("ch"),
                Some("2027-01-01"),
                Some("daily"),
                Some(2)
            )
            .is_err()
        );
        let truncated = make(json!({"hasMore":true,"tasks":[]}));
        assert!(
            discover_tasks(
                &truncated,
                &caps,
                Some("ch"),
                Some("2027-01-01"),
                Some("daily"),
                None
            )
            .is_err()
        );
    }

    #[test]
    fn legacy_and_calendar_identities_cannot_cross_submit() {
        let legacy = detect(&legacy_tools(), &protocol(true));
        let calendar = detect(&calendar_tools(), &protocol(false));
        let old = StartSelection::Legacy {
            channel_id: "ch".into(),
            task_ids: vec!["task-a".into()],
        };
        let new = StartSelection::Calendar {
            channel_id: "ch".into(),
            day: "2027-01-01".into(),
            rule: "daily".into(),
            slot_id: "slot".into(),
            revision: 3,
            step_indices: vec![1, 2],
        };
        assert!(plan_start(&legacy, new.clone()).is_err());
        assert!(plan_start(&calendar, old.clone()).is_err());
        assert_eq!(
            plan_start(&legacy, old).unwrap().request["tasks"],
            json!(["task-a"])
        );
        assert_eq!(
            plan_start(&calendar, new).unwrap().request["action"],
            "start"
        );
    }

    #[test]
    fn receipts_reject_contradictions_and_keep_run_id_separate() {
        assert_eq!(
            parse_submit_receipt(&json!({"submitted":true})),
            SubmitReceipt::Unknown {
                detail: "positive receipt has no batch_id".into()
            }
        );
        assert_eq!(
            parse_submit_receipt(&json!({"success":false,"reason":"revision changed"})),
            SubmitReceipt::Rejected {
                reason: "revision changed".into()
            }
        );
        assert_eq!(
            parse_submit_receipt(
                &json!({"started":true,"success":false,"error":"C:\\private\\secret"})
            ),
            SubmitReceipt::Rejected {
                reason: "<host_path>".into()
            }
        );
        assert_eq!(
            parse_submit_receipt(&json!({"started":true,"run_id":"run-1"})),
            SubmitReceipt::Unknown {
                detail: "positive receipt has run_id but no batch_id".into()
            }
        );
        assert_eq!(
            parse_submit_receipt(&json!({"started":true,"batch_id":"batch-1","run_id":"run-1"})),
            SubmitReceipt::Submitted {
                batch_id: "batch-1".into(),
                run_id: Some("run-1".into())
            }
        );
        assert_eq!(
            parse_submit_receipt(&json!({})),
            SubmitReceipt::Unknown {
                detail: "missing task submission acknowledgement".into()
            }
        );
    }
}
