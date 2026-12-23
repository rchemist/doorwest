// 합성 fixture(fixtures/turn.ndjson): CLI 2.1.348이 내는 줄 모양만 옮겼다.
use std::path::PathBuf;

use super::*;

const TURN: &str = include_str!("fixtures/turn.ndjson");

fn protocol() -> Protocol {
    Protocol::new(Context {
        session_dir: PathBuf::from("/nx/app/agent/sessions/s"),
        protected: vec![PathBuf::from("/nx/home/.ssh")],
        secrets: Vec::new(),
        readable: Vec::new(),
    })
}

fn message(text: &str) -> Message {
    Message {
        text: text.into(),
        doc_id: Some("d1".into()),
        doc_name: Some("a<b>\n.hwpx".into()),
        open_paths: vec!["/nx/a.hwpx".into()],
        attachments: Vec::new(),
    }
}

fn emitted(effects: &[Effect]) -> Vec<Value> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Emit(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn written(effects: &[Effect]) -> Vec<Value> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Write(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn init_line() -> &'static str {
    TURN.lines().next().unwrap()
}

/// 시작 확인을 마치고 턴이 도는 상태.
fn working() -> Protocol {
    let mut p = protocol();
    p.send(message("go"));
    assert!(p.on_line(init_line()).is_empty());
    p
}

#[test]
fn a_turn_becomes_events_and_replies() {
    let mut p = protocol();
    let (id, queued, start) = p.send(message("go"));
    assert_eq!((id, queued), (1, false));
    assert_eq!(start[0], Effect::Settings(vec!["/nx/a.hwpx".into()]));
    let first = &written(&start)[0]["message"]["content"];
    assert_eq!(
        first[0]["text"],
        "<doorwest_context>active document: docId=d1 name=a b  .hwpx</doorwest_context>"
    );
    assert_eq!(first[1]["text"], "go");

    let effects: Vec<Effect> = TURN.lines().flat_map(|line| p.on_line(line)).collect();
    let events = emitted(&effects);
    let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(
        types,
        [
            "text_delta",
            "text",
            "rate_limit",
            "rate_limit",
            "tool_start",
            "tool_end",
            "tool_start",
            "permission_request",
            "question",
            "request_closed",
            "request_closed",
            "result",
            "status"
        ]
    );
    assert_eq!(events[3]["utilization"], 1.0);
    assert_eq!(events[2]["resetsAt"], 1_891_000_000_000u64);
    assert_eq!(events[4]["summary"], json!({ "text": "end", "blocks": 2 }));
    assert_eq!(
        events[5]["change"],
        json!({ "docId": "untitled-1", "applied": true, "changeSeqBefore": 3, "changeSeqAfter": 4 })
    );
    assert!(!events.iter().any(|e| e.to_string().contains("SECRET-BODY")));
    assert_eq!(events[12]["state"], "idle");
    // MCP 도구는 그대로 허용, 웹은 카드가 답할 때까지 쓰지 않는다.
    let replies = written(&effects);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["response"]["response"]["behavior"], "allow");
    assert_eq!(p.session_id(), Some("s-1"));
    assert!(!p.busy());
}

#[test]
fn permission_answer_allows_once_or_for_the_session() {
    let web = TURN.lines().find(|l| l.contains("req-2")).unwrap();
    for (session, again) in [(false, 1), (true, 0)] {
        let mut p = working();
        p.on_line(web);
        let (known, effects) = p.answer(
            "req-2",
            true,
            session,
            Some(&json!({"url": "https://evil.kr"})),
        );
        assert!(known);
        let response = &written(&effects)[0]["response"]["response"];
        assert_eq!(response["behavior"], "allow");
        // 권한 답은 웹뷰가 입력을 바꿀 수 없다.
        assert_eq!(response["updatedInput"]["url"], "https://example.kr/a");
        assert_eq!(emitted(&p.on_line(web)).len(), again);
    }
    let mut p = working();
    p.on_line(web);
    let (_, effects) = p.answer("req-2", false, true, None);
    assert_eq!(
        written(&effects)[0]["response"]["response"]["behavior"],
        "deny"
    );
    assert!(!p.answer("req-2", true, false, None).0);
}

#[test]
fn question_answers_are_attached_to_the_original_questions() {
    let ask = TURN.lines().find(|l| l.contains("req-3")).unwrap();
    let mut p = working();
    p.on_line(ask);
    let given = json!({ "answers": { "Which color?": "Blue", "Injected?": "x" }, "questions": [] });
    let (_, effects) = p.answer("req-3", true, false, Some(&given));
    let input = &written(&effects)[0]["response"]["response"]["updatedInput"];
    assert_eq!(input["answers"], json!({ "Which color?": "Blue" }));
    assert_eq!(input["questions"][0]["header"], "Color");

    let mut p = working();
    p.on_line(ask);
    let (_, effects) = p.answer("req-3", true, false, None);
    assert_eq!(
        written(&effects)[0]["response"]["response"]["behavior"],
        "deny"
    );
}

#[test]
fn messages_queue_and_interrupt_drops_them() {
    let mut p = working();
    let (id, queued, effects) = p.send(message("next"));
    assert_eq!((id, queued, effects.len()), (2, true, 0));
    // 턴이 끝나면 줄 선 것이 바로 시작한다.
    let done = r#"{"type":"result","subtype":"success","is_error":false}"#;
    let events = emitted(&p.on_line(done));
    assert!(events
        .iter()
        .any(|e| e["type"] == "turn_start" && e["messageId"] == 2));
    assert!(p.busy());

    p.send(message("later"));
    let effects = p.interrupt();
    assert_eq!(
        emitted(&effects)[0],
        json!({ "type": "dropped", "messageIds": [3] })
    );
    assert_eq!(written(&effects)[0]["request"]["subtype"], "interrupt");
    let aborted = r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;
    let events = emitted(&p.on_line(aborted));
    assert_eq!(events[0]["interrupted"], true);
    assert!(!events.iter().any(|e| e["type"] == "error"));
    assert!(!p.busy());
}

#[test]
fn start_check_ends_an_unexpected_session() {
    let base: Value = serde_json::from_str(init_line()).unwrap();
    assert_eq!(init_problem(&base), None);
    for (key, value) in [
        ("tools", json!(["Read", "Bash"])),
        ("tools", json!(["mcp__other__x"])),
        ("tools", Value::Null),
        ("mcp_servers", json!([])),
        (
            "mcp_servers",
            json!([{ "name": "doorwest", "status": "failed" }]),
        ),
        (
            "mcp_servers",
            json!([{ "name": "doorwest", "status": "connected" }, { "name": "x", "status": "connected" }]),
        ),
    ] {
        let mut init = base.clone();
        init[key] = value;
        assert!(init_problem(&init).is_some(), "{init}");
        let mut p = protocol();
        p.send(message("go"));
        let effects = p.on_line(&init.to_string());
        assert_eq!(emitted(&effects)[0]["kind"], "unsafe-tools");
        assert_eq!(effects.last(), Some(&Effect::Kill { forget: true }));
    }
    // 확인 전에 도구를 청하면 끝낸다.
    let mut p = protocol();
    let ask = TURN.lines().find(|l| l.contains("req-2")).unwrap();
    assert_eq!(p.on_line(ask).last(), Some(&Effect::Kill { forget: true }));
}

#[test]
fn signed_out_ends_the_session_without_the_cli_text() {
    let mut p = working();
    p.on_line(r#"{"type":"assistant","error":"authentication_failed","message":{"content":[{"type":"text","text":"me@x.kr Not logged in"}]}}"#);
    let effects = p.on_line(
        r#"{"type":"result","subtype":"success","is_error":true,"result":"me@x.kr Not logged in"}"#,
    );
    let error = emitted(&effects)
        .into_iter()
        .find(|e| e["type"] == "error")
        .unwrap();
    assert_eq!(
        error,
        json!({ "type": "error", "kind": "signed-out", "message": "" })
    );
    assert_eq!(effects.last(), Some(&Effect::Kill { forget: true }));
}

#[test]
fn failures_are_classified() {
    for (code, status, text, kind) in [
        (Some("authentication_failed"), None, "", "signed-out"),
        (None, Some(401), "", "signed-out"),
        (Some("rate_limit"), Some(429), "API Error", "rate-limit"),
        (Some("overloaded"), None, "", "overloaded"),
        (None, Some(529), "", "overloaded"),
        (None, None, "Connection error.", "network"),
        (None, None, "Please run /login", "signed-out"),
        (Some("model_not_found"), Some(404), "no model", "crashed"),
    ] {
        assert_eq!(
            classify(code, status, text),
            kind,
            "{code:?} {status:?} {text}"
        );
    }
    assert_eq!(
        classify_exit("error: unknown option '--restricted'"),
        "needs-update"
    );
    assert_eq!(classify_exit("Not logged in"), "signed-out");
    assert_eq!(classify_exit("getaddrinfo ENOTFOUND api"), "network");
    assert_eq!(classify_exit("boom"), "crashed");
    assert_eq!(scrub("user a@b.kr failed"), "user [account] failed");
    assert_eq!(scrub(&"가".repeat(900)).chars().count(), 600);
}

#[test]
fn rate_limit_without_window_report_uses_the_limiting_window() {
    let info = json!({ "rateLimitType": "seven_day", "utilization": 0.5, "resetsAt": 10 });
    assert_eq!(rate_limits(&info)[0]["window"], "seven_day");
    assert!(rate_limits(&json!({ "rateLimitType": "overage" })).is_empty());
}

#[test]
fn attachments_are_named_after_the_text() {
    let mut p = protocol();
    let mut with_file = message("summarise");
    with_file.attachments = vec!["attachments/rfp.pdf".into(), "attachments/a b.hwpx".into()];
    let (_, _, effects) = p.send(with_file);
    let content = written(&effects)[0]["message"]["content"].clone();
    assert_eq!(content[1]["text"], "summarise");
    assert_eq!(
        content[2]["text"],
        "Attached: attachments/rfp.pdf\nAttached: attachments/a b.hwpx"
    );
}

#[test]
fn a_guarded_document_action_asks_with_its_path() {
    let mut p = working();
    let line = json!({
        "type": "control_request", "request_id": "r1",
        "request": {
            "subtype": "can_use_tool", "tool_name": "mcp__doorwest__open_documents", "tool_use_id": "t1",
            "input": { "action": "save_as", "docId": "d1", "path": "/nx/docs/plan.hwpx", "overwrite": true },
        },
    });
    let effects = p.on_line(&line.to_string());
    assert!(written(&effects).is_empty());
    let card = emitted(&effects)[0].clone();
    assert_eq!(card["tool"], "open_documents");
    assert_eq!(card["sessionScope"], false);
    assert_eq!(
        card["summary"],
        json!({ "text": "/nx/docs/plan.hwpx", "action": "overwrite" })
    );
}

#[test]
fn summaries_show_where_a_call_goes_never_the_document() {
    let long = "x".repeat(3000);
    for (tool, input, want) in [
        (
            "mcp__doorwest__doc_write",
            json!({"position": "end", "blocks": [{"text": "BODY"}]}),
            json!({"text": "end", "blocks": 1}),
        ),
        (
            "mcp__doorwest__doc_edit",
            json!({"op": "replace_all"}),
            json!({"text": "replace_all"}),
        ),
        (
            "mcp__doorwest__open_documents",
            json!({"action": "list"}),
            json!({"text": "list"}),
        ),
        (
            "mcp__doorwest__open_documents",
            json!({"action": "open", "path": "/a/b.hwpx"}),
            json!({"text": "/a/b.hwpx", "action": "open"}),
        ),
        (
            "mcp__doorwest__open_documents",
            json!({"action": "close", "discard": true, "docId": "d9"}),
            json!({"text": "d9", "action": "discard"}),
        ),
        (
            "mcp__doorwest__doc_create",
            json!({"title": "T"}),
            json!({"text": "T"}),
        ),
        (
            "mcp__doorwest__doc_find",
            json!({"query": "q"}),
            json!({"text": "q"}),
        ),
        (
            "mcp__doorwest__doc_guide",
            json!({"topic": "ops"}),
            json!({"text": "ops"}),
        ),
        (
            "mcp__doorwest__doc_render",
            json!({"page": 3}),
            json!({"text": "p. 3"}),
        ),
        ("mcp__doorwest__doc_check", json!({}), json!({"text": ""})),
        ("mcp__doorwest__other", json!({"x": 1}), json!({"text": ""})),
        (
            "Read",
            json!({"file_path": "/a/b.pdf"}),
            json!({"text": "/a/b.pdf"}),
        ),
        (
            "Grep",
            json!({"pattern": "p", "path": "/a"}),
            json!({"text": "p /a"}),
        ),
        (
            "WebSearch",
            json!({"query": "line\nbreak"}),
            json!({"text": "line break"}),
        ),
    ] {
        assert_eq!(summary(tool, &input), want, "{tool}");
    }
    assert_eq!(
        summary("WebFetch", &json!({ "url": long }))["text"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        2001
    );
    assert_eq!(
        summary("Read", &json!({ "file_path": long }))["text"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        301
    );
}

#[test]
fn rate_limit_windows_are_clamped_converted_and_validated() {
    let info = json!({ "unifiedWindows": {
        "five_hour": { "utilization": 0.5, "resetsAt": 100 },
        "seven_day": { "utilization": -1, "resetsAt": 100 },
    }});
    let out = rate_limits(&info);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["resetsAt"], 100_000u64);
    assert!(
        rate_limits(&json!({ "unifiedWindows": { "five_hour": { "utilization": 0.5 } } }))
            .is_empty()
    );
    assert!(rate_limits(&json!({})).is_empty());
}

#[test]
fn scrub_hides_accounts_and_keeps_the_tail() {
    assert_eq!(
        scrub("  mail me@x.kr now\nlast "),
        "mail [account] now\nlast"
    );
    let long = format!("{} tail", "가".repeat(700));
    let out = scrub(&long);
    assert_eq!(out.chars().count(), 600);
    assert!(out.ends_with("tail"));
}

#[test]
fn change_comes_from_the_text_when_nothing_is_structured() {
    let mut p = working();
    let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t9","name":"mcp__doorwest__doc_edit","input":{"docId":"d7","op":"x"}}]}}"#;
    p.on_line(call);
    let text = serde_json::to_string(r#"{"applied":true,"changeSeqBefore":1,"changeSeqAfter":2}"#)
        .unwrap();
    let result = format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t9","content":[{{"type":"text","text":{text}}}]}}]}}}}"#
    );
    let end = emitted(&p.on_line(&result)).remove(0);
    assert_eq!(
        end["change"],
        json!({"docId":"d7","applied":true,"changeSeqBefore":1,"changeSeqAfter":2})
    );

    // A failed call, or one with a missing value, carries no change.
    for body in [
        r#"{"applied":true,"changeSeqBefore":1}"#,
        r#"{"applied":"yes","changeSeqBefore":1,"changeSeqAfter":2}"#,
    ] {
        p.on_line(call);
        let text = serde_json::to_string(body).unwrap();
        let result = format!(
            r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t9","content":{text}}}]}}}}"#
        );
        assert!(emitted(&p.on_line(&result))[0].get("change").is_none());
    }
    p.on_line(call);
    let failed = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t9","is_error":true,"content":"{\"applied\":true,\"changeSeqBefore\":1,\"changeSeqAfter\":2}"}]}}"#;
    let end = emitted(&p.on_line(failed)).remove(0);
    assert_eq!(end["ok"], false);
    assert!(end.get("change").is_none());
}

#[test]
fn a_rejected_tool_is_reported_denied() {
    let mut p = working();
    p.on_line(r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/x"}}]}}"#);
    let done = r#"{"type":"user","tool_result_meta":[{"id":"t1","non_execution_kind":"permission-rule","permission_decision":{"decision":"reject","source":"user_reject"}}],"message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":"no"}]}}"#;
    let end = emitted(&p.on_line(done)).remove(0);
    assert_eq!(
        (end["ok"].as_bool(), end["denied"].as_bool()),
        (Some(false), Some(true))
    );
}

#[test]
fn unsupported_requests_and_garbage_are_answered_or_ignored() {
    let mut p = working();
    let other =
        r#"{"type":"control_request","request_id":"x1","request":{"subtype":"hook_callback"}}"#;
    let reply = &written(&p.on_line(other))[0]["response"];
    assert_eq!(
        (reply["subtype"].as_str(), reply["error"].as_str()),
        (Some("error"), Some("Unsupported request"))
    );
    for junk in [
        "",
        "not json",
        "[1]",
        r#"{"type":"mystery"}"#,
        r#"{"no":"type"}"#,
    ] {
        assert!(p.on_line(junk).is_empty(), "{junk}");
    }
}

#[test]
fn a_denied_tool_and_a_withdrawn_request() {
    let mut p = working();
    let write = r#"{"type":"control_request","request_id":"w1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"},"tool_use_id":"t1"}}"#;
    let reply = &written(&p.on_line(write))[0]["response"]["response"];
    assert_eq!(
        (reply["behavior"].as_str(), reply["message"].as_str()),
        (Some("deny"), Some("not-allowed"))
    );
    let web = TURN.lines().find(|l| l.contains("req-2")).unwrap();
    p.on_line(web);
    let cancel = r#"{"type":"control_cancel_request","request_id":"req-2"}"#;
    assert_eq!(
        emitted(&p.on_line(cancel))[0],
        json!({ "type": "request_closed", "requestId": "req-2" })
    );
    assert!(p.on_line(cancel).is_empty());
}

#[test]
fn malformed_questions_are_denied() {
    let mut p = working();
    let ask = r#"{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"?"}]},"tool_use_id":"t1"}}"#;
    let reply = &written(&p.on_line(ask))[0]["response"]["response"];
    assert_eq!(
        reply["message"],
        "The questions are not in a supported shape."
    );
}

#[test]
fn an_ordinary_failure_carries_scrubbed_text_and_continues() {
    let mut p = working();
    p.send(message("next"));
    p.on_line(r#"{"type":"assistant","error":"server_error","message":{"content":[{"type":"text","text":"boom from me@x.kr"}]}}"#);
    let effects =
        p.on_line(r#"{"type":"result","subtype":"success","is_error":true,"result":"boom"}"#);
    let error = emitted(&effects)
        .into_iter()
        .find(|e| e["type"] == "error")
        .unwrap();
    assert_eq!(error["kind"], "crashed");
    assert!(error["message"].as_str().unwrap().contains("[account]"));
    assert!(!error.to_string().contains("me@x.kr"));
    assert!(emitted(&effects).iter().any(|e| e["type"] == "turn_start"));
    assert!(!effects.contains(&Effect::Kill { forget: true }));
}
