use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use serde_json::{json, Value};

use super::agent::{fit, settle, tools_for};
use super::chat::{self, body, calls_as_text, classify, to_ollama, Fail, Gather, Target, Visible};
use super::find::{self, address, Model};
use super::servers::{check, on_this_computer};
use super::Kind;

/// 요청마다 정해 둔 답을 하나씩 주는 서버. (주소, 받은 요청들)
fn server(answers: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for (status, answer) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut got = Vec::new();
            let mut part = [0u8; 4096];
            loop {
                let n = stream.read(&mut part).unwrap_or(0);
                got.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                let Some((head, rest)) = text.split_once("\r\n\r\n") else {
                    if n == 0 {
                        break;
                    }
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_lowercase()
                            .strip_prefix("content-length:")?
                            .trim()
                            .parse()
                            .ok()
                    })
                    .unwrap_or(0usize);
                if rest.len() >= length || n == 0 {
                    break;
                }
            }
            seen.push(String::from_utf8_lossy(&got).into_owned());
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nretry-after: 0\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
        seen
    });
    (url, seen)
}

fn target(kind: Kind, url: &str) -> Target {
    Target {
        kind,
        url: url.into(),
        model: "m".into(),
        key: None,
        context: 32_768,
        vision: false,
    }
}

fn send(target: &Target) -> (Result<chat::Reply, Fail>, String) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let client = super::client(Duration::from_secs(2), Duration::from_secs(5)).unwrap();
    let mut shown = String::new();
    let messages = [json!({ "role": "user", "content": "q" })];
    let reply = runtime.block_on(chat::send(&client, target, &messages, &[], 100, &mut |t| {
        shown.push_str(t)
    }));
    (reply, shown)
}

fn sse(chunks: &[Value]) -> String {
    let mut out: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    out.push_str("data: [DONE]\n\n");
    out
}

#[test]
fn a_streamed_tool_call_is_put_together() {
    let (url, seen) = server(vec![(
        200,
        sse(&[
            json!({ "choices": [{ "delta": { "reasoning_content": "음" } }] }),
            json!({ "choices": [{ "delta": { "content": "읽겠습니다" } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "a", "function": { "name": "doc_read", "arguments": "{\"docId\":" } }] } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "\"d1\"}" } }] } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 1, "id": "b", "function": { "name": "doc_info", "arguments": "{oops" } }] } }] }),
            json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] }),
            json!({ "choices": [], "usage": { "prompt_tokens": 900 } }),
        ]),
    )]);
    let mut to = target(Kind::Openai, &format!("{url}/v1"));
    to.key = Some("k1".into());
    let (reply, shown) = send(&to);
    let reply = reply.unwrap();
    assert_eq!(shown, "읽겠습니다");
    assert_eq!((reply.thinking.as_str(), reply.prompt_tokens), ("음", 900));
    assert_eq!(reply.calls[0].args, Ok(json!({ "docId": "d1" })));
    assert_eq!(reply.calls[1].args, Err("{oops".into()));
    let request = seen.join().unwrap().remove(0);
    assert!(
        request.starts_with("POST /v1/chat/completions "),
        "{request}"
    );
    assert!(request.to_lowercase().contains("authorization: bearer k1"));
}

#[test]
fn ollama_is_asked_for_its_context_and_never_cuts_silently() {
    let lines = [
        json!({ "message": { "content": "답" }, "done": false }),
        json!({ "message": { "content": "", "tool_calls": [{ "function": { "name": "doc_info", "arguments": { "docId": "d" } } }] }, "done": false }),
        json!({ "message": { "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 12 }),
    ];
    let (url, seen) = server(vec![(
        200,
        lines.iter().map(|l| format!("{l}\n")).collect(),
    )]);
    let (reply, _) = send(&target(Kind::Ollama, &url));
    let reply = reply.unwrap();
    assert_eq!(reply.calls[0].args, Ok(json!({ "docId": "d" })));
    let request = seen.join().unwrap().remove(0);
    assert!(request.starts_with("POST /api/chat "));
    let sent: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(sent["options"]["num_ctx"], 32_768);
    assert_eq!(
        (&sent["truncate"], &sent["shift"]),
        (&json!(false), &json!(false))
    );
}

#[test]
fn a_busy_server_is_tried_again_and_a_dead_one_is_named() {
    let fine =
        sse(&[json!({ "choices": [{ "delta": { "content": "ok" }, "finish_reason": "stop" }] })]);
    let (url, seen) = server(vec![(503, "busy".into()), (200, fine)]);
    assert_eq!(send(&target(Kind::Openai, &url)).0.unwrap().text, "ok");
    assert_eq!(seen.join().unwrap().len(), 2);

    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let gone = format!("http://{}", free.local_addr().unwrap());
    drop(free);
    assert_eq!(send(&target(Kind::Openai, &gone)).0, Err(Fail::Off));
}

#[test]
fn an_answer_that_breaks_off_is_an_error() {
    let half = "data: {\"choices\":[{\"delta\":{\"content\":\"반\"}}]}\n\n".to_string();
    let (url, _seen) = server(vec![(200, half)]);
    assert_eq!(send(&target(Kind::Openai, &url)).0, Err(Fail::Lost));
}

#[test]
fn a_redirect_is_not_followed() {
    // 답은 302이고 다음 주소로는 가지 않는다: 받은 요청은 하나뿐이다.
    let (url, seen) = server(vec![(302, String::new())]);
    assert!(matches!(
        send(&target(Kind::Openai, &url)).0,
        Err(Fail::Other(_))
    ));
    assert_eq!(seen.join().unwrap().len(), 1);
}

#[test]
fn failures_are_told_apart() {
    for (status, text, want) in [
        (
            400,
            r#"{"error":"registry.ollama.ai/library/gemma:2b does not support tools"}"#,
            Fail::NoTools,
        ),
        (
            400,
            r#""auto" tool choice requires --enable-auto-tool-choice and --tool-call-parser to be set"#,
            Fail::NoTools,
        ),
        (
            400,
            r#"{"error":{"type":"exceed_context_size_error","message":"the request exceeds the available context size"}}"#,
            Fail::TooLong,
        ),
        (
            400,
            "This model's maximum context length is 4096 tokens",
            Fail::TooLong,
        ),
        (404, r#"{"error":"model 'x' not found"}"#, Fail::NoModel),
        (401, "", Fail::Denied),
        (503, "", Fail::Busy),
    ] {
        assert_eq!(classify(status, text), want, "{text}");
    }
    assert!(matches!(classify(500, "boom"), Fail::Other(_)));
}

#[test]
fn thoughts_inside_the_answer_are_not_shown() {
    let run = |pieces: &[&str]| {
        let mut visible = Visible::default();
        let mut out: String = pieces.iter().map(|p| visible.push(p)).collect();
        out.push_str(&visible.end());
        out
    };
    assert_eq!(
        run(&["<th", "ink>속으로", " 생각</thi", "nk>\n답", "입니다"]),
        "답입니다"
    );
    assert_eq!(run(&["답", " <think> 그대로"]), "답 <think> 그대로");
    assert_eq!(run(&["<"]), "<");
    assert_eq!(run(&["<think>끝나지 않은"]), "");
}

#[test]
fn a_call_written_as_text_is_noticed() {
    assert!(calls_as_text("<tool_call>\n{\"name\": \"doc_read\"}"));
    assert!(calls_as_text("{\"name\": \"doc_read\", \"arguments\": {}}"));
    assert!(!calls_as_text("표를 채웠습니다."));
}

#[test]
fn ollama_messages_carry_objects_and_bare_images() {
    let out = to_ollama(&[
        json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": "c", "type": "function", "function": { "name": "f", "arguments": "{\"a\":1}" } }] }),
        json!({ "role": "tool", "tool_call_id": "c", "name": "f", "content": "r" }),
        json!({ "role": "user", "content": [{ "type": "text", "text": "t" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,QUJD" } }] }),
    ]);
    assert_eq!(
        out[0]["tool_calls"][0]["function"]["arguments"],
        json!({ "a": 1 })
    );
    assert_eq!(out[1]["tool_name"], "f");
    assert_eq!(out[2]["images"], json!(["QUJD"]));
    // 앱만 쓰는 칸은 다른 서버에 보내지 않는다.
    let sent = body(
        &target(Kind::Openai, "http://h/v1"),
        &[json!({ "role": "assistant", "content": "a", "thinking": "속" })],
        &[],
        10,
    );
    assert_eq!(
        sent["messages"][0],
        json!({ "role": "assistant", "content": "a" })
    );
}

#[test]
fn old_results_make_room_and_the_newest_stay() {
    let result = |n: usize| json!({ "role": "tool", "tool_call_id": n.to_string(), "name": "doc_read", "content": "x".repeat(1000) });
    let mut messages = vec![json!({ "role": "user", "content": "q" })];
    messages.extend((0..4).map(result));
    assert!(fit(&mut messages, 100, 2600));
    assert!(messages[1]["content"]
        .as_str()
        .unwrap()
        .starts_with("[This earlier result"));
    assert_eq!(messages[4]["content"].as_str().unwrap().len(), 1000);
    assert!(
        !fit(&mut messages, 100, 1500),
        "the two newest results alone are too long"
    );
}

#[test]
fn a_stopped_turn_leaves_no_open_call() {
    let mut messages = vec![
        json!({ "role": "assistant", "content": "", "tool_calls": [
            { "id": "a", "function": { "name": "doc_edit" } }, { "id": "b", "function": { "name": "doc_edit" } },
        ]}),
        json!({ "role": "tool", "tool_call_id": "a", "content": "ok" }),
    ];
    settle(&mut messages);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[2]["tool_call_id"], "b");
    settle(&mut messages);
    assert_eq!(messages.len(), 3);
}

#[test]
fn a_model_gets_only_the_tools_it_can_use() {
    let listed: Vec<Value> = ["doc_read", "doc_render", "mail_send", "task_update"]
        .iter()
        .map(|n| json!({ "name": n, "description": "", "inputSchema": {} }))
        .collect();
    let names = |mail, vision| -> Vec<String> {
        tools_for(&listed, mail, vision)
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(false, false), ["doc_read", "ask_user", "calculate"]);
    assert_eq!(
        names(true, true),
        [
            "doc_read",
            "doc_render",
            "mail_send",
            "task_update",
            "ask_user",
            "calculate"
        ]
    );
}

#[test]
fn addresses_are_cleaned_and_judged() {
    assert_eq!(
        address(" gpu.example:8000/v1/ ").as_deref(),
        Some("http://gpu.example:8000/v1")
    );
    assert_eq!(
        address("https://a.b/v1/chat/completions").as_deref(),
        Some("https://a.b/v1")
    );
    for bad in ["", "ftp://a", "http://u:p@a", "http://a/v1?key=1"] {
        assert_eq!(address(bad), None, "{bad}");
    }
    for here in [
        "http://127.0.0.1:1234/v1",
        "http://localhost:11434",
        "http://[::1]:80",
    ] {
        assert!(on_this_computer(here), "{here}");
    }
    for away in [
        "http://192.168.0.5:1234",
        "http://localhost.example.com",
        "http://127.0.0.1.nip.io",
    ] {
        assert!(!on_this_computer(away), "{away}");
    }
}

#[test]
fn model_lists_of_each_server_are_read() {
    let mut models = find::ollama_tags(&json!({ "models": [
        { "name": "gemma4:latest", "model": "gemma4:latest" },
        { "name": "big:cloud", "model": "big:cloud", "remote_host": "https://ollama.com" },
    ]}))
    .unwrap();
    assert_eq!(
        (models[0].name.as_str(), models[0].remote, models[1].remote),
        ("gemma4", false, true)
    );
    find::ollama_show(
        &mut models[0],
        &json!({ "capabilities": ["completion", "vision"], "model_info": { "gemma4.context_length": 131072 } }),
    );
    assert_eq!(
        (models[0].tools, models[0].vision, models[0].context),
        (Some(false), true, 131_072)
    );

    let studio = find::lm_studio(&json!({ "models": [
        { "type": "embedding", "key": "e" },
        { "type": "llm", "key": "q", "display_name": "Q", "max_context_length": 262144,
          "loaded_instances": [{ "config": { "context_length": 8192 } }],
          "capabilities": { "vision": false, "trained_for_tool_use": true } },
    ]}))
    .unwrap();
    assert_eq!(
        (studio.len(), studio[0].context, studio[0].tools),
        (1, 8192, Some(true))
    );

    let listed =
        find::openai(&json!({ "data": [{ "id": "a", "max_model_len": 40960 }, { "id": "b" }] }))
            .unwrap();
    assert_eq!((listed[0].context, listed[1].context), (40_960, 0));
}

#[test]
fn unfit_models_are_refused_with_the_reason() {
    let model = |context, tools, remote| Model {
        id: "m".into(),
        name: "m".into(),
        context,
        tools,
        remote,
        vision: false,
    };
    assert_eq!(
        check(Kind::Ollama, &model(131_072, Some(true), false), 0),
        Ok(32_768)
    );
    assert_eq!(
        check(Kind::Ollama, &model(131_072, Some(true), false), 65_536),
        Ok(65_536)
    );
    assert_eq!(
        check(Kind::Openai, &model(262_144, None, false), 0),
        Ok(262_144)
    );
    assert_eq!(check(Kind::Openai, &model(0, None, false), 0), Ok(0));
    assert_eq!(
        check(Kind::Openai, &model(8192, None, false), 0),
        Err("context")
    );
    assert_eq!(
        check(Kind::Ollama, &model(0, Some(false), false), 0),
        Err("local-no-tools")
    );
    assert_eq!(check(Kind::Ollama, &model(0, None, true), 0), Err("remote"));
}

#[test]
fn calls_without_an_index_stay_apart() {
    let mut gather = Gather::default();
    let call = |n: &str| json!({ "choices": [{ "delta": { "tool_calls": [{ "function": { "name": n, "arguments": "{}" } }] } }] });
    gather.openai(&call("a"), &mut |_| {});
    gather.openai(&call("b"), &mut |_| {});
    let names: Vec<String> = gather
        .finish(&mut |_| {})
        .calls
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn sums_are_exact_and_rounded_for_the_model() {
    let text = super::calc::answer("(4,200 − 3880) ÷ 3880 × 100");
    assert!(text.contains("one decimal: 8.2, two decimals: 8.25, whole: 8"), "{text}");
    assert!(super::calc::answer("1.25").contains("one decimal: 1.3"));
    assert!(super::calc::answer("1.005").contains("two decimals: 1.01"));
    assert!(super::calc::answer("-(2+3)*4").contains("= -20 ("));
    assert!(super::calc::answer("950-1050").contains("= -100 ("));
    for bad in ["1/0", "", "2+", "(1", "abc", "1.2.3", "2 3)"] {
        assert!(super::calc::evaluate(bad).is_err(), "{bad}");
    }
    assert!(super::calc::evaluate(&"(".repeat(300)).is_err());
}
