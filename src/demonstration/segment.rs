//! Internal segment v1. Never feed these rows to the external demonstration parser.
use crate::{
    event,
    exploration_evidence::{Region, stable},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(crate) fn draft(size: &Value, regions: &[Region], rows: &[Value]) -> Result<Value> {
    ensure!(
        !regions.is_empty() && !rows.is_empty() && rows.len() <= 256,
        "empty or oversized range"
    );
    let mut nodes = Vec::new();
    let mut seen = HashSet::new();
    let mut prior = None;
    let mut last_time = 0;
    for v in rows {
        let fail = |code: &str| {
            Ok(
                json!({"issues":[{"step_id":v["step_id"],"reason":code}],"review_required":true,"input_authorized":false}),
            )
        };
        if v["issue"] != "" {
            return fail(v["issue"].as_str().unwrap_or("gap"));
        }
        if v["action"]["kind"] == "observe" {
            // An intervening observation is not a license to splice two paths.
            // A caller can always pick a shorter range ending before the gap.
            if let Some(expected) = prior {
                let pair = &v["after"];
                if stable(pair, 0) != Some(expected)
                    || pair[0]["local_us"]
                        .as_u64()
                        .is_none_or(|us| us <= last_time)
                {
                    return fail("observation_gap");
                }
                last_time = pair[1]["local_us"]
                    .as_u64()
                    .context("missing observation time")?;
            }
            continue;
        }
        if nodes.len() >= 32
            || v["source"] != "game_input"
            || v["call"]["count"] != 1
            || v["call"]["closed"] != true
            || v["dispatched"] != true
            || v["released"] != true
            || v["call"]["failed"] != false
        {
            return fail("unsupported_or_unconfirmed");
        }
        let (a, b) = (&v["before"], &v["after"]);
        let (Some(from), Some(to)) = (stable(a, 0), stable(b, 0)) else {
            return fail("missing_stable_pair");
        };
        let time = |f: &Value| f["local_us"].as_u64().context("missing local time");
        let request = v["request_us"].as_u64().context("missing request time")?;
        let reply = v["response_us"].as_u64().context("missing receipt time")?;
        if time(&a[0])? <= last_time
            || time(&a[1])? >= request
            || request >= reply
            || reply >= time(&b[0])?
            || a[1]["stream"] != b[0]["stream"]
            || a[1]["seq"].as_u64() >= b[0]["seq"].as_u64()
            || reply - request > 250_000
        {
            return fail("timing_unverified");
        }
        if prior.is_some_and(|prev| prev != from)
            || from == to
            || !seen.insert(from)
            || seen.contains(to)
        {
            return fail("discontinuous_or_repeated");
        }
        last_time = time(&b[1])?;
        prior = Some(to);
        let action = &v["action"];
        if action["kind"] != "mouse_down" || action["button"] != "left" {
            return fail("unsupported_action");
        }
        let [x, y]: [u32; 2] = serde_json::from_value(action["point"].clone())?;
        let anchor = regions.iter().enumerate().find_map(|(idx, &[u, w, h, k])| {
            if (u..u + h).contains(&x) && (w..w + k).contains(&y) {
                stable(a, idx).map(|hash| (idx, hash))
            } else {
                None
            }
        });
        let Some((idx, hash)) = anchor else {
            return fail("unanchored_click");
        };
        let i = nodes.len();
        let mut node = json!({"id":format!("s{i}"),"region":regions[0],"sha256":from,"skill":"click","click":[x,y],"next":[format!("s{}",i+1)]});
        if idx != 0 {
            node["anchors"] = json!([{"region":regions[idx],"sha256":hash}]);
        }
        nodes.push(node);
    }
    let end = prior.context("no convertible action")?;
    let n = nodes.len();
    nodes.push(json!({"id":format!("s{n}"),"region":regions[0],"sha256":end,"next":[]}));
    let graph = json!({"entry":"s0","size":size,"budget":n,"nodes":nodes});
    let (parsed, digest) = event::validate(&graph)?;
    Ok(
        json!({"graph":graph,"digest":digest,"warnings":event::audit(&parsed),"review_required":true,"input_authorized":false}),
    )
}
