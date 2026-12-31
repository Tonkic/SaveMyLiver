//! Controller evidence. This module never selects a window or retries an input.
use serde_json::{Value, json};

pub(crate) fn request_id(id: &str) -> bool {
    id.len() == 32
        && id.bytes().any(|c| c != b'0')
        && id
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

// Recovery is a status lookup on the same backend, never another input call.
pub(crate) fn query(api: &impl super::Backend, ch: &str, id: &str) -> anyhow::Result<Value> {
    anyhow::ensure!(request_id(id), "invalid request_id");
    let r = match api.call(
        "yomori_status",
        json!({"view":"input_request","channel":ch,"request_id":id}),
    ) {
        Ok(r) => r,
        Err(e) => match e.downcast_ref::<Refusal>() {
            Some(r) => r.0.clone(),
            None => return Err(e),
        },
    };
    anyhow::ensure!(
        r["request_id"] == id
            && ["channel_id", "channelId"]
                .iter()
                .all(|key| r.get(*key).is_none_or(|v| v == ch)),
        "input query returned another request or channel"
    );
    Ok(r)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    Sent,
    Rejected,
    Unknown,
}

// Old controllers only reported released + held on successful calls. Once any
// new evidence is present, never downgrade a malformed response to that format.
pub(crate) fn classify(r: &Value, id: &str, cost: u64, allow_legacy: bool) -> Delivery {
    if !request_id(id)
        || !(1..=2).contains(&cost)
        || r["request_id"] != id
        || r["released"] != true
        || r["held"].as_u64() != Some(0)
        || !r["state"].is_null()
        || r.get("retry_safe").is_some_and(|v| v != false)
        || r["results"]
            .as_array()
            .is_none_or(|rows| rows.len() != 1 || rows[0]["index"].as_u64() != Some(0))
    {
        return Delivery::Unknown;
    }
    let legacy = allow_legacy
        && [
            "release_verified",
            "delivery",
            "dispatch_attempted",
            "retry_safe",
        ]
        .iter()
        .all(|k| r.get(*k).is_none());
    let verified = r["release_verified"] == true && r["retry_safe"] == false;
    let row = &r["results"][0];
    if r["dispatched"].as_u64() == Some(cost)
        && row["status"] == "succeeded"
        && r["error"].is_null()
        && r.get("ok").is_none_or(|v| v == true)
        && r.get("interrupted").is_none_or(|v| v == false)
        && ((legacy && r.get("success").is_none_or(|v| v == true))
            || (verified
                && r["success"] == true
                && r["delivery"] == "dispatched"
                && r["dispatch_attempted"] == true))
    {
        return Delivery::Sent;
    }
    if verified
        && r["success"] == false
        && r["delivery"] == "not_dispatched"
        && r["dispatch_attempted"] == false
        && r["dispatched"].as_u64() == Some(0)
        && row["status"] == "skipped"
        && r.get("ok").is_none_or(|v| v == false)
        && r["error"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s != "INPUT_UNCONFIRMED")
    {
        return Delivery::Rejected;
    }
    Delivery::Unknown
}

pub(crate) fn summary(r: &Value) -> Value {
    let mut out = json!({"retry_safe":false});
    for key in [
        "request_id",
        "state",
        "success",
        "error",
        "stage",
        "reason",
        "delivery",
        "dispatch_attempted",
        "dispatched",
        "held",
        "released",
        "release_verified",
        "diagnostic_id",
    ] {
        if let Some(v) = r.get(key)
            && (v.is_boolean()
                || v.is_u64()
                || v.is_null()
                || v.as_str().is_some_and(|s| {
                    s.len() <= 96
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                }))
        {
            out[key] = v.clone();
        }
    }
    out
}

#[derive(Debug)]
pub(crate) struct Refusal(pub Value);
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Yomori input: {}", summary(&self.0))
    }
}
impl std::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "1234567890abcdef1234567890abcdef";
    #[test]
    fn only_a_bound_complete_receipt_can_settle() {
        let r = json!({"request_id":ID,"released":true,"held":0,"release_verified":true,"retry_safe":false,"delivery":"not_dispatched","dispatch_attempted":false,"dispatched":0,"success":false,"results":[{"index":0,"status":"skipped"}],"error":"INPUT_TARGET"});
        assert_eq!(classify(&r, ID, 1, false), Delivery::Rejected);
        assert_eq!(
            classify(&r, "1234567890abcdef1234567890abcde0", 1, false),
            Delivery::Unknown
        );
        for (k, v) in [
            ("release_verified", json!(false)),
            ("dispatch_attempted", json!(true)),
            ("dispatched", json!(1)),
            ("delivery", json!("partial")),
            ("results", json!([])),
            ("state", json!("pending")),
            ("error", json!("INPUT_UNCONFIRMED")),
        ] {
            let mut bad = r.clone();
            bad[k] = v;
            assert_eq!(classify(&bad, ID, 1, true), Delivery::Unknown, "{k}");
        }
        let mut ok = json!({"request_id":ID,"released":true,"held":0,"dispatched":1,"results":[{"index":0,"status":"succeeded"}]});
        assert_eq!(classify(&ok, ID, 1, true), Delivery::Sent);
        assert_eq!(classify(&ok, ID, 1, false), Delivery::Unknown);
        ok["release_verified"] = json!(false);
        assert_eq!(classify(&ok, ID, 1, true), Delivery::Unknown);
        assert!(
            summary(
                &json!({"commands":[{"text":"private"}],"target":{},"reason":"untrusted path"})
            )
            .get("reason")
            .is_none()
        );
    }
}
