use super::*;

const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

fn definitions() -> Value {
    json!({"tools":[
        {"name":SCRIPTS,"inputSchema":{"type":"object","properties":{"scriptId":{"type":"string"}}}},
        {"name":QUEUES,"inputSchema":{"type":"object","properties":{"queueId":{"type":"string"}}}},
        {"name":SNAPSHOT,"inputSchema":{"type":"object","properties":{}}},
        {"name":STATUS,"inputSchema":{"type":"object","properties":{"task_id":{"type":"string"}},"required":["task_id"]}},
        {"name":"add_task_api_dispatch_start_post"}, {"name":"stop_task_api_dispatch_stop_post"}
    ]})
}

fn result(request: &Value, value: Value) -> Value {
    json!({"jsonrpc":"2.0","id":request["id"],"result":value})
}

#[test]
fn discovery_never_grants_control_or_accepts_partial_tools() -> Result<()> {
    let mut list = definitions();
    let caps = capabilities(&list)?;
    assert_eq!(caps["start"], false);
    assert_eq!(caps["stop"], false);
    assert_eq!(caps["status"], true);
    list["tools"][3]["inputSchema"]["required"] = json!(["taskId"]);
    assert_eq!(capabilities(&list)?["status"], false);
    list["nextCursor"] = json!("more");
    assert!(capabilities(&list).is_err());
    let mut list = definitions();
    let duplicate = list["tools"][0].clone();
    list["tools"].as_array_mut().unwrap().push(duplicate);
    assert!(capabilities(&list).is_err());
    Ok(())
}

#[test]
fn unsupported_control_and_bad_requests_fail_before_connecting() {
    for action in ["start", "stop"] {
        let error = query(0, action, Some(ONE)).unwrap_err().to_string();
        assert!(error.contains("unsupported"));
    }
    assert!(query(0, "capabilities", None).is_err());
    for bad in ["ALL", "../run", "", "00000000-0000-0000-0000-000000000000"] {
        assert!(validate("status", Some(bad)).is_err());
    }
    assert!(validate("status", None).is_err());
    assert!(validate("scripts", Some(ONE)).is_err());
    assert!(validate("tools/call", None).is_err());
}

#[test]
fn mcp_handshake_and_exact_run_query() -> Result<()> {
    let mut step = 0;
    let out = read_with("status", Some(ONE), |endpoint, body| {
        assert_eq!(endpoint, Endpoint::Mcp);
        step += 1;
        assert_eq!(body["jsonrpc"], "2.0");
        let value = match step {
            1 => {
                assert_eq!(body["method"], "initialize");
                assert_eq!(body["params"]["protocolVersion"], VERSION);
                json!({"protocolVersion":VERSION,"serverInfo":{"name":"AUTO-MAS MCP"},"capabilities":{"tools":{}}})
            }
            2 => {
                assert_eq!(body["method"], "notifications/initialized");
                assert!(body.get("id").is_none());
                return Ok(Value::Null);
            }
            3 => {
                assert_eq!(body["method"], "tools/list");
                definitions()
            }
            4 => {
                assert_eq!(body["method"], "tools/call");
                assert_eq!(
                    body["params"],
                    json!({"name":STATUS,"arguments":{"task_id":ONE}})
                );
                let reply = json!({"code":200,"status":"success","taskId":ONE,"queueId":TWO,
                    "stopping":false,"detail":"PRIVATE","userId":"PRIVATE"});
                json!({"content":[{"type":"text","text":reply.to_string()}],"isError":false})
            }
            _ => panic!("unexpected request"),
        };
        Ok(result(body, value))
    })?;
    assert_eq!(step, 4);
    assert_eq!(out["run_id"], ONE);
    assert_eq!(out["queue_id"], TWO);
    assert_eq!(out["status"], "success");
    assert!(!out.to_string().contains("PRIVATE"));
    Ok(())
}

#[test]
fn lost_or_mismatched_receipt_is_not_replayed() {
    for reply in [
        None,
        Some(json!({"jsonrpc":"2.0","id":"other","result":{}})),
    ] {
        let mut calls = 0;
        let err = read_with("snapshot", None, |_, _| {
            calls += 1;
            reply.clone().context("lost")
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(!err.to_string().contains("other"));
    }
    let err = read_with("snapshot", None, |_, request| {
        let mut reply = result(request, json!({}));
        reply["error"] = json!({"message":"PRIVATE"});
        Ok(reply)
    })
    .unwrap_err();
    assert!(!err.to_string().contains("PRIVATE"));
}

#[test]
fn inventory_joins_by_uuid_not_name_and_discards_config() -> Result<()> {
    for (action, endpoint, kind) in [
        ("scripts", Endpoint::Scripts, "GeneralConfig"),
        ("queues", Endpoint::Queues, "QueueConfig"),
    ] {
        let mut body = json!({"code":200,"status":"success","index":[
            {"uid":ONE,"type":kind},{"uid":TWO,"type":kind}],
            "data":{(TWO):{"Info":{"Name":"Daily","Path":"PRIVATE"}},
                (ONE):{"Info":{"Name":"Daily","ScriptBeforeTask":"PRIVATE"}}}});
        let out = inventory(action, |path, args| {
            assert_eq!(path, endpoint);
            assert_eq!(args, &json!({}));
            Ok(body.clone())
        })?;
        assert_eq!(out[action][0]["id"], ONE);
        assert_eq!(out[action][1]["id"], TWO);
        assert_eq!(out[action][0]["name"], "Daily");
        assert!(!out.to_string().contains("PRIVATE"));
        body["index"][1]["uid"] = json!(ONE);
        assert!(inventory(action, |_, _| Ok(body.clone())).is_err());
        body["index"][1]["uid"] = json!(TWO);
        body["code"] = json!(500);
        assert!(inventory(action, |_, _| Ok(body)).is_err());
    }
    Ok(())
}

#[test]
fn missing_runs_unknown_values_and_conflicts_never_imply_idle() -> Result<()> {
    let mut run = json!({"taskId":ONE,"scriptId":TWO,"stopping":true,"log":"PRIVATE"});
    let out = snapshot(&json!({"tasks":[run]}))?;
    assert_eq!(out["state"], "running");
    assert_eq!(out["runs"][0]["stopping"], true);
    assert!(!out.to_string().contains("PRIVATE"));
    assert_eq!(snapshot(&json!({"tasks":[]}))?["state"], "unknown");
    assert!(snapshot(&json!({})).is_err());
    assert!(snapshot(&json!({"tasks":[run,run]})).is_err());
    run["code"] = json!(404);
    run["status"] = json!("error");
    assert_eq!(status(&run, ONE)?["status"], "unknown");
    assert!(status(&run, TWO).is_err());
    run["code"] = json!(200);
    run["status"] = json!("idle");
    assert_eq!(status(&run, ONE)?["status"], "unknown");
    run["status"] = json!("success");
    assert_eq!(status(&run, ONE)?["status"], "unknown");
    run["queueId"] = json!(TWO);
    assert!(snapshot(&json!({"tasks":[run]})).is_err());
    Ok(())
}

#[test]
fn tool_errors_or_conflicting_content_are_not_business_results() {
    let mut data = json!({"isError":true,"content":[{"type":"text","text":"PRIVATE"}]});
    assert!(
        !tool_data(&data)
            .unwrap_err()
            .to_string()
            .contains("PRIVATE")
    );
    data["isError"] = json!(false);
    assert!(
        !tool_data(&data)
            .unwrap_err()
            .to_string()
            .contains("PRIVATE")
    );
    data["content"][0]["text"] = json!("{}");
    data["structuredContent"] = json!({"tasks":[]});
    assert!(tool_data(&data).is_err());
}
