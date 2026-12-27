use super::*;

#[test]
fn private_fields_never_reach_the_journal_or_change_the_reply() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let args = json!({"channel":"secret-channel","process_exe":"secret.exe","action":{"type":"type","text":"secret-input"}});
    let reply = json!({"results":[{"type":"type","text":"secret-input","ok":true}],"ocr":"secret-ocr","image":"secret-image","recent_logs":["secret-error"]});
    let call = Call::new("game_input", &args, None, 10).unwrap();
    let mut calls = 0;
    let actual = call.capture(Some(tmp.path()), || {
        calls += 1;
        Ok(reply.clone())
    })?;
    assert_eq!(calls, 1);
    assert_eq!(actual, reply);
    let mut rows = vec![];
    store::visit(tmp.path(), |row| rows.push(row))?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], rows[1]["id"]);
    assert_eq!(rows[1]["results"], 1);
    assert!(!json!(rows).to_string().contains("secret"));
    let bad = tmp.path().join("file");
    std::fs::write(&bad, b"occupied")?;
    let call = Call::new("game_input", &args, Some("test"), 11).unwrap();
    assert_eq!(
        call.capture(Some(&bad), || {
            calls += 1;
            Ok(reply.clone())
        })?,
        reply
    );
    assert_eq!(calls, 2);
    Ok(())
}

#[test]
fn calls_are_isolated_and_only_explicit_queries_read_history() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    for id in ["a", "a", "b"] {
        let call = Call::new(
            "event_execute",
            &json!({"pack":"demo","channel_id":"a"}),
            Some(id),
            15,
        )
        .unwrap();
        call.capture(Some(tmp.path()), || {
            Ok(json!({"diagnosis":{"code":"confirmation_timeout"},
            "actions":[{"node":"pick","skill":"click"}],"handoff":true,
            "transition":{"target":{"expected":["next"]},"old_frames":1,"transient_frames":125}}))
        })?;
    }
    let summary = recall(tmp.path(), "activity", "a")?;
    assert_eq!(summary["recent"][0]["next"], "review_repeated_stop");
    assert_eq!(summary["unpaired_starts"], 0);
    assert_eq!(summary["recent"][0]["occurrences"], 2);
    assert_eq!(summary["recent"][0]["last_node"], "pick");
    assert_eq!(summary["recent"][0]["expected"][0], "next");
    assert_eq!(summary["input_authorized"], false);
    assert_eq!(
        recall(tmp.path(), "activity", "b")?["recent"][0]["occurrences"],
        1
    );
    assert_eq!(recall(tmp.path(), "activity", "c")?["recent"], json!([]));
    assert_eq!(recall(tmp.path(), "pack", "demo")?["recent"], json!([]));
    Ok(())
}

#[test]
fn same_window_keeps_distinct_runs_and_unknown_delivery() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    for id in ["r1", "r2"] {
        archive(
            tmp.path(),
            &json!({"target":"same","id":id,"mode":"event_execute","pack":"demo","digest":id,
            "node":"entry","diagnosis":{"code":"release_uncertain"},"reason":"secret"}),
        );
    }
    let results = recall(tmp.path(), "pack", "demo")?;
    assert_eq!(results["recent"][1]["run_id"], "r1");
    assert_eq!(results["recent"][0]["next"], "verify_release_and_state");
    let call = Call::new("script_run", &json!({"task":"demo"}), None, 15).unwrap();
    store::append(tmp.path(), &call.row)?;
    let pending = recall(tmp.path(), "task", "demo")?;
    assert_eq!(pending["unpaired_starts"], 1);
    assert_eq!(pending["recent"], json!([]));
    Ok(())
}
