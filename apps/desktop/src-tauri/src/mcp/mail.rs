//! 우편함: 에이전트끼리, 그리고 사용자에게 남기는 메시지. 문서마다 한 묶음을
//! `<app_data>/mail/<열쇠>.json`에 둔다(서버 없음). 열쇠는 저장한 문서면 파일 경로에서 정해 앱을
//! 다시 켜도 같고, 저장 전 새 문서면 docId다(첫 저장 때 옮긴다). 보낸 쪽 이름은 MCP 토큰으로 정하므로
//! 에이전트가 남의 이름을 쓸 수 없다. 메시지 종류는 Orca 오케스트레이션(MIT)을 따랐다.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::protocol::{Bridge, BridgeFuture};

/// 앱이 정하는 이름. 바깥 에이전트의 이름은 `ext:`를 붙여 이것들과 겹치지 않게 한다.
pub const USER: &str = "user";
pub const ASSISTANT: &str = "assistant";
pub const DRAFTER: &str = "drafter";
pub const REVIEWER: &str = "reviewer";
pub const TERMINAL: &str = "terminal";
const ROLES: [&str; 5] = [USER, ASSISTANT, DRAFTER, REVIEWER, TERMINAL];

const TYPES: [&str; 6] = [
    "status",
    "question",
    "handoff",
    "worker_done",
    "escalation",
    "decision_gate",
];
const MAX_SUBJECT: usize = 200;
const MAX_BODY: usize = 8_000;
/// 문서 하나에 남기는 메시지 수. 넘으면 오래된 것부터 버린다.
const KEEP: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    pub id: u64,
    pub from: String,
    pub to: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub subject: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<u64>,
    /// 1970년부터의 밀리초.
    pub at: u64,
    #[serde(default)]
    pub read: bool,
}

type Changed = Box<dyn Fn(&str) + Send + Sync>;

pub struct Mailbox {
    dir: PathBuf,
    /// 파일 읽고 고쳐 쓰기를 한 번에 하나만. 값은 docId → 열쇠(저장한 문서만).
    keys: Mutex<HashMap<String, String>>,
    changed: Changed,
}

/// 파일 이름이 되는 값이라 모양을 좁게 본다.
fn valid_thread(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 경로로 정하는 열쇠(FNV-1a 64비트: 실행과 판에 기대지 않는다). docId와 겹치지 않는 `p-`.
fn path_key(path: &str) -> String {
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("p-{hash:016x}")
}

fn key_of<'a>(keys: &'a HashMap<String, String>, doc: &'a str) -> &'a str {
    keys.get(doc).map_or(doc, String::as_str)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn text<'a>(args: &'a Value, key: &str, max: usize) -> Result<&'a str, String> {
    let value = args[key].as_str().map(str::trim).unwrap_or_default();
    if value.is_empty() {
        return Err(format!("{key} is required."));
    }
    if value.chars().count() > max {
        return Err(format!("{key} is longer than {max} characters."));
    }
    Ok(value)
}

impl Mailbox {
    pub fn new(dir: PathBuf, changed: Changed) -> Self {
        Mailbox {
            dir,
            keys: Mutex::default(),
            changed,
        }
    }

    /// 문서 하나의 메시지(오래된 것부터).
    pub fn thread(&self, doc: &str) -> Vec<Letter> {
        if !valid_thread(doc) {
            return Vec::new();
        }
        let keys = self.keys.lock().unwrap();
        self.load(key_of(&keys, doc))
    }

    /// 탭 `doc`이 `path` 파일을 가리킨다(열기·저장 때 화면이 알린다).
    pub fn bind(&self, doc: &str, path: &str) {
        if !valid_thread(doc) || path.is_empty() {
            return;
        }
        let key = path_key(path);
        let moved = {
            let mut keys = self.keys.lock().unwrap();
            let old = keys.insert(doc.into(), key.clone());
            let old = old.unwrap_or_else(|| doc.into());
            old != key && self.carry(&old, &key)
        };
        if moved {
            (self.changed)(doc);
        }
    }

    /// `from`의 메시지를 `to`로 가져간다. 저장한 문서를 다른 이름으로 저장하면 그 파일의 것이
    /// 되도록 복사하고(원본 파일의 것은 남는다), 새 문서의 첫 저장이면 옮긴다.
    fn carry(&self, from: &str, to: &str) -> bool {
        let mut letters = self.load(from);
        if letters.is_empty() {
            return false;
        }
        let copy = from.starts_with("p-");
        if !copy {
            let mut kept = self.load(to);
            let offset = kept.last().map_or(0, |l| l.id);
            for letter in &mut letters {
                letter.id += offset;
                letter.reply_to = letter.reply_to.map(|id| id + offset);
            }
            kept.append(&mut letters);
            letters = kept;
        }
        if self.save(to, &letters).is_err() {
            return false;
        }
        if !copy {
            let _ = fs::remove_file(self.dir.join(format!("{from}.json")));
        }
        true
    }

    fn load(&self, doc: &str) -> Vec<Letter> {
        fs::read(self.dir.join(format!("{doc}.json")))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, doc: &str, letters: &[Letter]) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&self.dir)?;
            let tmp = self.dir.join(format!("{doc}.json.tmp"));
            crate::agent::write_private(&tmp, &serde_json::to_vec(letters)?)?;
            fs::rename(tmp, self.dir.join(format!("{doc}.json")))
        };
        write().map_err(|_| "Could not store the message.".to_string())
    }

    fn post(&self, doc: &str, mut letter: Letter) -> Result<u64, String> {
        let id = {
            let keys = self.keys.lock().unwrap();
            let key = key_of(&keys, doc);
            let mut letters = self.load(key);
            // 오타 난 받는 쪽은 아무도 읽지 않는다: 아는 이름만 받는다.
            if !ROLES.contains(&letter.to.as_str()) && !letters.iter().any(|l| l.from == letter.to)
            {
                return Err(format!(
                    "Unknown recipient \"{}\". One of: {}.",
                    letter.to,
                    ROLES.join(", ")
                ));
            }
            letter.id = letters.last().map_or(1, |l| l.id + 1);
            let id = letter.id;
            letters.push(letter);
            let extra = letters.len().saturating_sub(KEEP);
            letters.drain(..extra);
            self.save(key, &letters)?;
            id
        };
        (self.changed)(doc);
        Ok(id)
    }

    /// 내게 온 것. `all`이면 내가 주고받은 전부, 아니면 안 읽은 것만 읽음으로 바꾸며 준다.
    fn check(&self, doc: &str, me: &str, all: bool) -> Result<Vec<Letter>, String> {
        let (found, marked) = {
            let keys = self.keys.lock().unwrap();
            let key = key_of(&keys, doc);
            let mut letters = self.load(key);
            let mut found = Vec::new();
            let mut marked = false;
            for letter in &mut letters {
                let mine = letter.to == me;
                if all && (mine || letter.from == me) {
                    found.push(letter.clone());
                } else if !all && mine && !letter.read {
                    found.push(letter.clone());
                    letter.read = true;
                    marked = true;
                }
            }
            if marked {
                self.save(key, &letters)?;
            }
            (found, marked)
        };
        if marked {
            (self.changed)(doc);
        }
        Ok(found)
    }

    fn run(&self, me: &str, name: &str, args: &Value) -> Result<Value, String> {
        let doc = text(args, "docId", 64)?;
        if !valid_thread(doc) {
            return Err("docId must come from open_documents.".into());
        }
        let letter = |to: &str, kind: &str, subject: &str, body: &str| Letter {
            id: 0,
            from: me.into(),
            to: to.into(),
            kind: kind.into(),
            subject: subject.into(),
            body: body.into(),
            outcome: None,
            reply_to: None,
            at: now(),
            read: false,
        };
        match name {
            "mail_send" => {
                let kind = text(args, "type", 40)?;
                if !TYPES.contains(&kind) {
                    return Err(format!("type must be one of: {}.", TYPES.join(", ")));
                }
                let mut sent = letter(
                    text(args, "to", 60)?,
                    kind,
                    text(args, "subject", MAX_SUBJECT)?,
                    text(args, "body", MAX_BODY)?,
                );
                if kind == "worker_done" {
                    let outcome = args["outcome"].as_str().unwrap_or_default();
                    if outcome != "succeeded" && outcome != "failed" {
                        return Err("worker_done needs outcome \"succeeded\" or \"failed\".".into());
                    }
                    sent.outcome = Some(outcome.into());
                }
                let id = self.post(doc, sent)?;
                Ok(json!({ "id": id }))
            }
            "mail_check" => {
                let found = self.check(doc, me, args["all"] == true)?;
                Ok(json!({ "you": me, "messages": found }))
            }
            "mail_reply" => {
                let to_id = args["id"].as_u64().ok_or("id is required.")?;
                let body = text(args, "body", MAX_BODY)?;
                let original = self
                    .thread(doc)
                    .into_iter()
                    .find(|l| l.id == to_id && l.to == me)
                    .ok_or("No message with that id was sent to you.")?;
                let mut sent = letter(&original.from, "status", &original.subject, body);
                sent.reply_to = Some(to_id);
                let id = self.post(doc, sent)?;
                Ok(json!({ "id": id }))
            }
            "task_update" => {
                let status = text(args, "status", 20)?;
                if !["in_progress", "done", "blocked"].contains(&status) {
                    return Err("status must be in_progress, done or blocked.".into());
                }
                let note = text(args, "note", MAX_SUBJECT)?;
                let id = self.post(doc, letter(USER, "task", status, note))?;
                Ok(json!({ "id": id }))
            }
            _ => Err("Unknown tool.".into()),
        }
    }

    /// MCP CallToolResult.
    fn call(&self, me: &str, name: &str, args: &Value) -> Value {
        match self.run(me, name, args) {
            Ok(data) => json!({
                "content": [{ "type": "text", "text": data.to_string() }],
                "structuredContent": data,
            }),
            Err(message) => {
                json!({ "content": [{ "type": "text", "text": message }], "isError": true })
            }
        }
    }
}

const NAMES: [&str; 4] = ["mail_send", "mail_check", "mail_reply", "task_update"];

/// 도구 정의. 모델이 읽는 영어라 번역하지 않는다.
fn definitions() -> Vec<Value> {
    let doc =
        json!({ "type": "string", "description": "docId of the document the message is about." });
    let line = |text: &str| json!({ "type": "string", "description": text });
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object", "properties": properties,
                "required": required, "additionalProperties": false,
            },
        })
    };
    vec![
        tool(
            "mail_send",
            "Leave a message about a document for another agent session or the user. The user sees every \
             message. Recipients: user, assistant (the chat panel), drafter, reviewer, terminal.",
            json!({
                "docId": doc,
                "to": line("Recipient name."),
                "type": { "type": "string", "enum": TYPES },
                "subject": line("One line."),
                "body": line("The message."),
                "outcome": { "type": "string", "enum": ["succeeded", "failed"],
                    "description": "Required for worker_done. failed means only that you could not finish." },
            }),
            &["docId", "to", "type", "subject", "body"],
        ),
        tool(
            "mail_check",
            "Read the unread messages addressed to you about a document (they are then marked read). \
             all:true lists everything you sent or received.",
            json!({ "docId": doc, "all": { "type": "boolean" } }),
            &["docId"],
        ),
        tool(
            "mail_reply",
            "Answer a message that was sent to you.",
            json!({ "docId": doc, "id": { "type": "integer", "minimum": 1 }, "body": line("The answer.") }),
            &["docId", "id", "body"],
        ),
        tool(
            "task_update",
            "Tell the user where your task on a document stands.",
            json!({
                "docId": doc,
                "status": { "type": "string", "enum": ["in_progress", "done", "blocked"] },
                "note": line("One line."),
            }),
            &["docId", "status", "note"],
        ),
    ]
}

/// 우편함 도구를 문서 도구 옆에 내놓고, 그 호출은 여기서 끝낸다. `me`는 토큰에서 온 이름이다.
pub struct WithMail<'a> {
    pub inner: &'a dyn Bridge,
    pub mail: &'a Mailbox,
    pub me: String,
}

impl Bridge for WithMail<'_> {
    fn tools(&self) -> BridgeFuture<'_, Vec<Value>> {
        Box::pin(async move {
            let mut tools = self.inner.tools().await?;
            tools.extend(definitions());
            Ok(tools)
        })
    }
    fn call<'a>(
        &'a self,
        client: Option<&'a str>,
        name: &'a str,
        args: Value,
        request: String,
    ) -> BridgeFuture<'a, Value> {
        if NAMES.contains(&name) {
            return Box::pin(async move { Ok(self.mail.call(&self.me, name, &args)) });
        }
        self.inner.call(client, name, args, request)
    }
    fn cancel(&self, request: &str) {
        self.inner.cancel(request)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;

    fn mailbox(tag: &str) -> (Mailbox, Arc<AtomicUsize>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("dw-mail-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let mail = Mailbox::new(
            dir.clone(),
            Box::new(move |_| {
                seen.fetch_add(1, Ordering::SeqCst);
            }),
        );
        (mail, count, dir)
    }

    fn send(mail: &Mailbox, me: &str, to: &str, kind: &str) -> Value {
        mail.call(
            me,
            "mail_send",
            &json!({ "docId": "d1", "to": to, "type": kind, "subject": "s", "body": "b" }),
        )
    }

    fn send_to(mail: &Mailbox, doc: &str, me: &str, to: &str) {
        let args = json!({ "docId": doc, "to": to, "type": "status", "subject": "s", "body": "b" });
        assert!(mail.call(me, "mail_send", &args)["isError"].is_null());
    }

    fn unread(mail: &Mailbox, me: &str) -> usize {
        let v = mail.call(me, "mail_check", &json!({ "docId": "d1" }));
        v["structuredContent"]["messages"].as_array().unwrap().len()
    }

    #[test]
    fn messages_reach_only_their_recipient_once_and_survive_reopening() {
        let (mail, changed, dir) = mailbox("addr");
        assert!(send(&mail, DRAFTER, REVIEWER, "handoff")["isError"].is_null());
        assert_eq!(unread(&mail, DRAFTER), 0);
        assert_eq!(unread(&mail, TERMINAL), 0);
        assert_eq!(unread(&mail, REVIEWER), 1);
        assert_eq!(unread(&mail, REVIEWER), 0, "read once");
        // 보냄과 읽음 표시.
        assert_eq!(changed.load(Ordering::SeqCst), 2);
        let reply = mail.call(
            REVIEWER,
            "mail_reply",
            &json!({ "docId": "d1", "id": 1, "body": "ok" }),
        );
        assert_eq!(reply["structuredContent"]["id"], 2);
        // 남의 메시지에는 답하지 못한다.
        let other = mail.call(
            TERMINAL,
            "mail_reply",
            &json!({ "docId": "d1", "id": 1, "body": "x" }),
        );
        assert_eq!(other["isError"], true);
        let again = Mailbox::new(dir.clone(), Box::new(|_| {}));
        let letters = again.thread("d1");
        assert_eq!(letters.len(), 2);
        assert_eq!(
            (letters[1].to.as_str(), letters[1].reply_to),
            (DRAFTER, Some(1))
        );
        assert!(again.thread("d2").is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_input_is_refused_and_stores_nothing() {
        let (mail, changed, dir) = mailbox("bad");
        assert_eq!(send(&mail, DRAFTER, "Codex", "status")["isError"], true);
        assert_eq!(send(&mail, DRAFTER, USER, "gossip")["isError"], true);
        assert_eq!(send(&mail, DRAFTER, USER, "worker_done")["isError"], true);
        for doc in ["", "../x", "a/b"] {
            let v = mail.call(DRAFTER, "mail_check", &json!({ "docId": doc }));
            assert_eq!(v["isError"], true, "{doc}");
        }
        assert_eq!(changed.load(Ordering::SeqCst), 0);
        assert!(!dir.exists());
    }

    #[test]
    fn a_saved_document_keeps_its_thread_after_a_restart() {
        let (mail, _, dir) = mailbox("bind");
        send(&mail, DRAFTER, USER, "status");
        // 새 문서 d1의 첫 저장, 이어서 다른 이름으로 저장.
        mail.bind("d1", "/nx/a.hwpx");
        assert_eq!(mail.thread("d1").len(), 1);
        send(&mail, DRAFTER, USER, "status");
        assert!(!dir.join("d1.json").exists());
        mail.bind("d1", "/nx/b.hwpx");
        assert_eq!(mail.thread("d1").len(), 2);
        // 다시 켜면 docId가 달라도 파일로 찾는다.
        let again = Mailbox::new(dir.clone(), Box::new(|_| {}));
        for (doc, path) in [("x1", "/nx/a.hwpx"), ("x2", "/nx/b.hwpx")] {
            again.bind(doc, path);
            assert_eq!(again.thread(doc).len(), 2, "{path}");
        }
        again.bind("x3", "/nx/c.hwpx");
        assert!(again.thread("x3").is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_thread_kept_under_a_document_id_is_adopted_by_its_file() {
        let (mail, _, dir) = mailbox("adopt");
        send(&mail, DRAFTER, USER, "status");
        mail.bind("d2", "/nx/a.hwpx");
        send_to(&mail, "d2", DRAFTER, USER);
        let again = Mailbox::new(dir.clone(), Box::new(|_| {}));
        again.bind("d1", "/nx/a.hwpx");
        let ids: Vec<u64> = again.thread("d1").iter().map(|l| l.id).collect();
        assert_eq!(ids, [1, 2]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_sender_outside_the_roles_can_be_answered() {
        let (mail, _, dir) = mailbox("ext");
        send(&mail, "ext:codex", USER, "question");
        assert!(send(&mail, ASSISTANT, "ext:codex", "status")["isError"].is_null());
        fs::remove_dir_all(dir).unwrap();
    }
}
