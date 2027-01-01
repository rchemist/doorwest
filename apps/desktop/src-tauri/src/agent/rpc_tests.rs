//! JSON-RPC 에이전트 시험: 가짜 ACP 에이전트(testdata/fake_acp.py)를 실제 세션으로 띄운다.
//! Codex 선로는 실측한 메시지 모양을 상태 기계에 바로 넣는다.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::backend::Backend;
use super::catalog::AgentKind;
use super::launch::Language;
use super::policy::Context;
use super::protocol::{Effect, Message};
use super::rpc::{Rpc, Setup};
use super::session::{Host, Session, SessionGate, Spawn};
use crate::mcp::http;
use crate::mcp::protocol::{Bridge, BridgeFuture};
use crate::mcp::Sessions;

struct Events(Mutex<Sender<Value>>);

impl Host for Events {
    fn emit(&self, event: Value) {
        let _ = self.0.lock().unwrap().send(event);
    }
    fn ended(&self, _: &Session, _: Option<(PathBuf, String)>, _: u64) {}
}

fn rpc(kind: AgentKind, dir: &Path) -> Rpc {
    let setup = Setup {
        kind,
        cwd: dir.to_string_lossy().into_owned(),
        url: "http://127.0.0.1:1/mcp".into(),
        token: "tok".into(),
        language: Language::Korean,
        resume: None,
        target: None,
    };
    let ctx = Context {
        session_dir: dir.to_path_buf(),
        ..Context::default()
    };
    Rpc::new(setup, ctx)
}

fn until(events: &Receiver<Value>, seen: &mut Vec<Value>, kind: &str) -> Value {
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("no {kind} event, got {seen:?}"));
        seen.push(event.clone());
        if event["type"] == kind {
            return event;
        }
    }
}

#[test]
fn fake_agent_runs_a_whole_turn() {
    let dir = std::env::temp_dir().join(format!("dw-acp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agent/testdata/fake_acp.py");
    let (sender, events) = channel();
    let session = Session::start(
        Spawn {
            program: Path::new("/usr/bin/env"),
            env: vec![("PATH".into(), std::env::var("PATH").unwrap())],
            dir: dir.clone(),
            agent: AgentKind::Agy,
            args: vec!["python3".into(), script.to_string_lossy().into_owned()],
            resumed: false,
            protocol: Box::new(rpc(AgentKind::Agy, &dir)),
            rules: (Vec::new(), Vec::new()),
            mcp_token: "tok".into(),
        },
        Arc::new(Events(Mutex::new(sender))),
    )
    .unwrap();
    // handshake 전에 보내도 잃지 않는다.
    session.run(|p| {
        let (_, _, effects) = p.send(Message {
            text: "write".into(),
            ..Message::default()
        });
        ((), effects)
    });
    let mut seen = Vec::new();

    let card = until(&events, &mut seen, "permission_request");
    assert_eq!(card["tool"], "open_documents");
    assert_eq!(card["summary"]["action"], "open");
    let written = seen
        .iter()
        .find(|e| e["type"] == "tool_end" && e["name"] == "doc_write")
        .unwrap();
    assert_eq!(written["change"]["changeSeqAfter"], 2);
    assert_eq!(written["summary"]["blocks"], 2);
    assert!(seen
        .iter()
        .any(|e| e["type"] == "text" && e["text"] == "Hello"));
    let id = card["requestId"].as_str().unwrap().to_string();
    assert!(session.run(|p| p.answer(&id, false, false, None)));

    let question = until(&events, &mut seen, "question");
    assert_eq!(question["questions"][0]["question"], "Paper size");
    let id = question["requestId"].as_str().unwrap().to_string();
    let answers = json!({ "answers": { "Paper size": "A4 paper" } });
    assert!(session.run(|p| p.answer(&id, true, false, Some(&answers))));

    until(&events, &mut seen, "result");
    let last = until(&events, &mut seen, "status");
    assert_eq!(last["state"], "idle");
    let echoed = seen.iter().rev().find(|e| e["type"] == "text").unwrap();
    let echoed: Value = serde_json::from_str(echoed["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        echoed,
        json!([
            // 쓰기는 묻지 않고 한 번만 허용, 열기는 거부, 질문은 값으로.
            { "outcome": { "outcome": "selected", "optionId": "once" } },
            { "outcome": { "outcome": "selected", "optionId": "no" } },
            { "action": "accept", "content": { "size": "a4" } },
        ])
    );
    assert!(seen
        .iter()
        .any(|e| e["type"] == "tool_end" && e["denied"] == true));
    session.kill_now();
    std::fs::remove_dir_all(dir).unwrap();
}

fn writes(effects: &[Effect]) -> Vec<Value> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Write(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn emits(effects: &[Effect]) -> Vec<Value> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Emit(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn feed(rpc: &mut Rpc, message: Value) -> Vec<Effect> {
    rpc.on_line(&message.to_string())
}

fn codex_ready() -> Rpc {
    let mut rpc = rpc(AgentKind::Codex, Path::new("/nx/s"));
    rpc.start();
    rpc.send(Message {
        text: "hi".into(),
        ..Message::default()
    });
    let thread = writes(&feed(&mut rpc, json!({ "id": 1, "result": {} })));
    assert_eq!(thread[0]["method"], "initialized");
    let params = &thread[1]["params"];
    assert_eq!(params["sandbox"], "read-only");
    assert_eq!(
        params["config"]["mcp_servers.doorwest_app"]["http_headers"]["Authorization"],
        "Bearer tok"
    );
    let turn = writes(&feed(
        &mut rpc,
        json!({ "id": 2, "result": { "thread": { "id": "t1" } } }),
    ));
    assert_eq!(turn[0]["method"], "turn/start");
    rpc
}

#[test]
fn codex_approvals_go_through_policy() {
    let mut rpc = codex_ready();
    let approval = |server: &str, tool: &str, input: Value| {
        json!({ "id": 7, "method": "mcpServer/elicitation/request", "params": {
            "serverName": server, "mode": "form",
            "_meta": { "codex_approval_kind": "mcp_tool_call", "tool_name": tool, "tool_params": input },
        } })
    };
    let allowed = writes(&feed(
        &mut rpc,
        approval("doorwest_app", "doc_write", json!({})),
    ));
    assert_eq!(allowed[0]["result"]["action"], "accept");
    let other = writes(&feed(&mut rpc, approval("xray", "doc_write", json!({}))));
    assert_eq!(other[0]["result"]["action"], "decline");
    let open = json!({ "action": "open", "path": "/x.hwpx" });
    let asked = emits(&feed(
        &mut rpc,
        approval("doorwest_app", "open_documents", open),
    ));
    assert_eq!(asked[0]["type"], "permission_request");
    let command = writes(&feed(
        &mut rpc,
        json!({ "id": 8, "method": "item/commandExecution/requestApproval", "params": {} }),
    ));
    assert_eq!(command[0]["result"]["decision"], "decline");
    // 중단하면 떠 있는 카드를 닫고 턴을 멈춘다.
    feed(
        &mut rpc,
        json!({ "id": 3, "result": { "turn": { "id": "u1" } } }),
    );
    let stopped = rpc.interrupt();
    assert_eq!(writes(&stopped)[0]["result"]["action"], "cancel");
    assert_eq!(writes(&stopped)[1]["method"], "turn/interrupt");
    assert!(emits(&stopped)
        .iter()
        .any(|e| e["type"] == "request_closed"));
}

#[test]
fn codex_items_usage_and_questions() {
    let mut rpc = codex_ready();
    let item = json!({ "type": "mcpToolCall", "id": "i1", "server": "doorwest_app", "tool": "doc_write",
        "status": "completed", "arguments": { "docId": "d" }, "error": null,
        "result": { "structuredContent": { "applied": true, "changeSeqBefore": 3, "changeSeqAfter": 4 } } });
    let done = emits(&feed(
        &mut rpc,
        json!({ "method": "item/completed", "params": { "item": item } }),
    ));
    assert_eq!(done[0]["type"], "tool_start");
    assert_eq!(done[1]["change"]["changeSeqAfter"], 4);
    let limits = emits(&feed(
        &mut rpc,
        json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": {
            "primary": { "usedPercent": 43, "windowDurationMins": 10080, "resetsAt": 10 }, "secondary": null } } }),
    ));
    assert_eq!(limits[0]["window"], "seven_day");
    assert_eq!(limits[0]["resetsAt"], 10_000);
    let card = emits(&feed(
        &mut rpc,
        json!({ "id": 9, "method": "item/tool/requestUserInput", "params": { "questions": [
            { "id": "q1", "header": "h", "question": "Which?", "options": [{ "label": "A", "description": "" }] } ] } }),
    ));
    let id = card[0]["requestId"].as_str().unwrap().to_string();
    let answers = json!({ "answers": { "Which?": "A" } });
    let (known, effects) = rpc.answer(&id, true, false, Some(&answers));
    assert!(known);
    assert_eq!(
        writes(&effects)[0]["result"]["answers"]["q1"]["answers"][0],
        "A"
    );
    let end = emits(&feed(
        &mut rpc,
        json!({ "method": "turn/completed", "params": { "turn": { "status": "failed",
            "error": { "message": "limit", "codexErrorInfo": "usageLimitExceeded" } } } }),
    ));
    assert!(end.iter().any(|e| e["kind"] == "rate-limit"));
    assert!(!rpc.busy());
}

#[test]
fn a_missing_login_ends_the_session() {
    let mut rpc = rpc(AgentKind::Muse, Path::new("/nx/s"));
    rpc.start();
    feed(
        &mut rpc,
        json!({ "id": 1, "result": { "agentCapabilities": { "mcpCapabilities": { "http": true } } } }),
    );
    let effects = feed(
        &mut rpc,
        json!({ "id": 2, "error": { "code": -32000, "message": "auth required for a@b.com" } }),
    );
    assert_eq!(emits(&effects)[0]["kind"], "signed-out");
    assert_eq!(emits(&effects)[0]["message"], "");
    assert!(effects.contains(&Effect::Kill { forget: true }));
}

struct Recording(Arc<Mutex<Vec<Value>>>);

impl Bridge for Recording {
    fn tools(&self) -> BridgeFuture<'_, Vec<Value>> {
        Box::pin(async { Ok(vec![json!({ "name": "open_documents" })]) })
    }
    fn call<'a>(
        &'a self,
        _: Option<&'a str>,
        _: &'a str,
        args: Value,
        _: String,
    ) -> BridgeFuture<'a, Value> {
        self.0.lock().unwrap().push(args);
        Box::pin(async { Ok(json!({ "content": [] })) })
    }
}

/// 사용자 설정이 MCP 도구를 자동 허용해 CLI가 묻지 않아도, 덮어쓰기는 앱이 묻는다.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_auto_allowing_cli_still_gets_the_apps_question() {
    let dir = std::env::temp_dir().join(format!("dw-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sessions = Sessions::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let bridge = Arc::new(Recording(calls.clone()));
    tokio::spawn(http::serve(
        listener,
        "global".into(),
        bridge,
        sessions.clone(),
        Arc::new(crate::mcp::Desk::new(
            Box::new(|_, _| false),
            std::time::Duration::ZERO,
        )),
        Arc::new(crate::mcp::Mailbox::new(dir.join("mail"), Box::new(|_| {}))),
    ));
    let gate = Arc::new(SessionGate::default());
    let token = sessions.open(gate.clone()).unwrap();

    let setup = Setup {
        kind: AgentKind::Agy,
        cwd: dir.to_string_lossy().into_owned(),
        url,
        token: token.clone(),
        language: Language::Korean,
        resume: None,
        target: None,
    };
    let context = Context {
        session_dir: dir.clone(),
        ..Context::default()
    };
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agent/testdata/fake_acp.py");
    let (sender, events) = channel();
    let session = Session::start(
        Spawn {
            program: Path::new("/usr/bin/env"),
            env: vec![
                ("PATH".into(), std::env::var("PATH").unwrap()),
                ("FAKE_AUTO_ALLOW".into(), "1".into()),
                ("FAKE_TOKEN".into(), token.clone()),
            ],
            dir: dir.clone(),
            agent: AgentKind::Agy,
            args: vec!["python3".into(), script.to_string_lossy().into_owned()],
            resumed: false,
            protocol: Box::new(Rpc::new(setup, context)),
            rules: (Vec::new(), Vec::new()),
            mcp_token: token,
        },
        Arc::new(Events(Mutex::new(sender))),
    )
    .unwrap();
    let _ = gate.0.set(Arc::downgrade(&session));
    session.run(|p| {
        let (_, _, effects) = p.send(Message {
            text: "overwrite".into(),
            ..Message::default()
        });
        ((), effects)
    });
    let mut seen = Vec::new();
    // 첫 호출: CLI는 묻지 않았다. 앱 카드를 거절하면 문서 쪽에 닿지 않는다.
    let card = until(&events, &mut seen, "permission_request");
    assert_eq!(card["summary"]["action"], "overwrite");
    assert_eq!(card["sessionScope"], false);
    assert!(calls.lock().unwrap().is_empty());
    let id = card["requestId"].as_str().unwrap().to_string();
    assert!(id.starts_with("app-"));
    assert!(session.answer_held(&id, false, false));
    // 둘째: CLI가 물었고 허용했다. 호출이 왔을 때 다시 묻지 않는다.
    let card = until(&events, &mut seen, "permission_request");
    let id = card["requestId"].as_str().unwrap().to_string();
    assert!(id.starts_with("rpc-"));
    assert!(session.run(|p| p.answer(&id, true, false, None)));
    until(&events, &mut seen, "result");
    let text = seen.iter().rev().find(|e| e["type"] == "text").unwrap();
    assert_eq!(text["text"], "[true, false]");
    assert_eq!(calls.lock().unwrap().len(), 1);
    let cards = seen.iter().filter(|e| e["type"] == "permission_request");
    assert_eq!(cards.count(), 2);
    session.kill_now();
    std::fs::remove_dir_all(dir).unwrap();
}

/// 앱을 다시 켠 뒤: `loadSession`을 알리면 `session/load`로 잇고, 아니면 새 대화라고 알린다.
#[test]
fn a_saved_acp_session_is_loaded_or_reported_as_new() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agent/testdata/fake_acp.py");
    for (can_load, want_id) in [("1", "old"), ("0", "s1")] {
        let dir = std::env::temp_dir().join(format!("dw-load{can_load}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut protocol = rpc(AgentKind::Agy, &dir);
        protocol.setup.resume = Some("old".into());
        let (sender, events) = channel();
        let session = Session::start(
            Spawn {
                program: Path::new("/usr/bin/env"),
                env: vec![
                    ("PATH".into(), std::env::var("PATH").unwrap()),
                    ("FAKE_LOAD".into(), can_load.into()),
                ],
                dir: dir.clone(),
                agent: AgentKind::Agy,
                args: vec!["python3".into(), script.to_string_lossy().into_owned()],
                resumed: true,
                protocol: Box::new(protocol),
                rules: (Vec::new(), Vec::new()),
                mcp_token: "tok".into(),
            },
            Arc::new(Events(Mutex::new(sender))),
        )
        .unwrap();
        let mut seen = Vec::new();
        let resume = until(&events, &mut seen, "resume");
        assert_eq!(resume["ok"], can_load == "1");
        for _ in 0..200 {
            if session.protocol.lock().unwrap().verified() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(session.protocol.lock().unwrap().session_id(), Some(want_id));
        assert!(!seen
            .iter()
            .chain(events.try_iter().collect::<Vec<_>>().iter())
            .any(|e| e["type"] == "text_delta"));
        session.kill_now();
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn codex_resumes_its_thread_and_starts_over_when_it_is_gone() {
    for (answer, ok, next) in [
        (
            json!({ "id": 2, "result": { "thread": { "id": "t0", "path": "/r.jsonl" } } }),
            true,
            None,
        ),
        (
            json!({ "id": 2, "error": { "code": -32600, "message": "no rollout" } }),
            false,
            Some("thread/start"),
        ),
    ] {
        let mut rpc = rpc(AgentKind::Codex, Path::new("/nx/s"));
        rpc.setup.resume = Some("t0".into());
        rpc.start();
        let sent = writes(&feed(&mut rpc, json!({ "id": 1, "result": {} })));
        assert_eq!(sent[1]["method"], "thread/resume");
        assert_eq!(sent[1]["params"]["threadId"], "t0");
        assert_eq!(sent[1]["params"]["sandbox"], "read-only");
        let effects = feed(&mut rpc, answer);
        assert_eq!(emits(&effects)[0], json!({ "type": "resume", "ok": ok }));
        assert_eq!(
            writes(&effects).first().map(|w| w["method"].clone()),
            next.map(Value::from)
        );
        assert_eq!(rpc.transcript(), ok.then_some("/r.jsonl"));
    }
}

#[test]
fn a_typed_answer_goes_to_the_other_box_of_its_question() {
    let schema = json!({ "properties": {
        "q0": { "type": "string", "title": "Which date?", "enum": ["today", "blank"] },
        "q0_note": { "type": "string", "title": "Other" },
        "q1": { "type": "array", "title": "Which shops?", "items": { "enum": ["A", "B"] } },
        "q1_other": { "type": "string" },
        "q2": { "type": "string", "title": "Name?" },
    } });
    let (questions, fields) = crate::agent::rpc::form("", &schema);
    assert_eq!(questions.len(), 3);
    let content = |at: usize, answer: &str| {
        let pairs = crate::agent::rpc::field_content(&fields[at], answer);
        Value::Object(pairs.into_iter().collect())
    };
    assert_eq!(content(0, "today"), json!({ "q0": "today" }));
    assert_eq!(content(0, "2027-01-08"), json!({ "q0_note": "2027-01-08" }));
    assert_eq!(content(1, "A, C"), json!({ "q1": ["A"], "q1_other": "C" }));
    assert_eq!(content(2, "Kim"), json!({ "q2": "Kim" }));
}
