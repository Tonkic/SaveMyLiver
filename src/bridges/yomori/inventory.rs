//! Explicit read-only inspection. Never forward a generated plan to tools/call.
use super::*;
use crate::yomori::Local;

pub(crate) fn inventory(args: &Value) -> Result<Value> {
    let channel = crate::queue::id(&args["channel_id"])?;
    let api = Local::new()?;
    let tools = api.list_tools()?;
    let definitions = tools["tools"].as_array().context("missing Yomori tools")?;
    let caps = detect(definitions, &Protocol::from_definitions(definitions));
    inspect(&api, &caps, channel, args)
}

fn inspect(api: &impl Backend, caps: &Capabilities, channel: &str, args: &Value) -> Result<Value> {
    let day = args["day"].as_str();
    let rule = args["rule"].as_str();
    let revision = args["expected_revision"].as_u64();
    let protocol = match caps.api {
        TaskApi::Legacy if day.is_none() && rule.is_none() && revision.is_none() => "legacy",
        TaskApi::Calendar
            if day.is_some_and(|d| !d.trim().is_empty())
                && rule.is_some_and(|r| !r.trim().is_empty()) =>
        {
            "calendar"
        }
        _ => bail!("unsupported Yomori protocol or conflicting calendar selection"),
    };
    let selected = discover_channels(api, caps)?
        .into_iter()
        .find(|row| row.id == channel)
        .context("channel unavailable")?;
    let cards = discover_tasks(api, caps, Some(channel), day, rule, revision)?;
    let mut rows = Vec::with_capacity(cards.len());
    for card in cards {
        ensure!(
            card.identity.channel_id() == channel,
            "task channel changed"
        );
        let (selection, binding) = match card.identity {
            TaskIdentity::Legacy {
                task_id,
                channel_id,
                digest,
            } => {
                let binding = json!({"task_id":task_id,"digest":digest});
                (
                    StartSelection::Legacy {
                        channel_id,
                        task_ids: vec![task_id],
                    },
                    binding,
                )
            }
            TaskIdentity::Calendar {
                channel_id,
                day,
                rule,
                slot_id,
                revision,
                step_indices,
            } => {
                let binding = json!({"day":day,"rule":rule,"slot_id":slot_id,"revision":revision,"step_indices":step_indices});
                (
                    StartSelection::Calendar {
                        channel_id,
                        day,
                        rule,
                        slot_id,
                        revision,
                        step_indices,
                    },
                    binding,
                )
            }
        };
        let plan = plan_start(caps, selection)?;
        ensure!(
            plan.api == caps.api && plan.channel_id == channel,
            "protocol changed"
        );
        rows.push(
            json!({"binding":binding,"name":card.name,"enabled":card.enabled,"state":card.state,
            "requires_preview":plan.preview_request.is_some()}),
        );
    }
    Ok(
        json!({"provider":"yomori","protocol":protocol,"channel_id":channel,"channel_ready":selected.is_ready(),
        "input_locked":selected.input_locked,"read_only":true,"tasks":rows}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture;
    impl Backend for Fixture {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            match name {
                "yomori_status" => Ok(json!({"channels":[{"id":"ch"}]})),
                "yomori_tasks" if args["action"] == "list" => Ok(
                    json!({"tasks":[{"channel_id":"ch","day":"2027-01-01","rule":"daily","slot_id":"slot","revision":4,"step_indices":[1]}]}),
                ),
                _ => panic!("unexpected task submission"),
            }
        }
    }
    #[test]
    fn calendar_inventory_is_read_only_and_revision_bound() -> Result<()> {
        let caps = Capabilities {
            api: TaskApi::Calendar,
            task_tool: Some(LEGACY_TASKS.into()),
            library_tool: None,
            can_list: true,
            can_plan: true,
            can_submit: true,
            can_status: true,
        };
        let mut args = json!({"day":"2027-01-01","rule":"daily","expected_revision":4});
        let out = inspect(&Fixture, &caps, "ch", &args)?;
        assert_eq!(out["tasks"][0]["requires_preview"], true);
        args["expected_revision"] = json!(5);
        assert!(inspect(&Fixture, &caps, "ch", &args).is_err());
        Ok(())
    }
}
