//! `--mcp-stdio`: 바깥 에이전트의 MCP stdio를 실행 중인 앱의 loopback HTTP로 옮긴다.
//!
//! 포트와 토큰은 앱을 켤 때마다 바뀌므로 에이전트 설정 파일에는 이 실행 파일만 적고,
//! 주소는 여기서 `endpoint.json`을 읽어 얻는다. 토큰은 어디에도 출력하지 않는다.
//! 앱이 죽으면 파일이 남는다: 적힌 pid가 살아 있지 않거나 그 포트가 닫혀 있으면 없는 것으로
//! 치고(`clear_dead`) 앱을 켠다 — 앱이 켜질 때 같은 파일을 덮어쓴다.
//! 다시 잇는 규칙(서버에 닿지 않은 요청만 다시 보낸다) 참고:
// 출처: stablyai/orca src/main/mcp-servers/agent-files/mcp-http-bridge.ts (MIT)

use std::io::{self, BufRead, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::external;

pub const STDIO_FLAG: &str = "--mcp-stdio";
/// tauri.conf.json의 identifier(시험이 맞는지 본다).
const BUNDLE_ID: &str = "io.rchemist.doorwest";

/// Windows의 저사양 PC(4코어)에서 첫 실행이 23초 넘게 걸린 일이 있다.
const LAUNCH_WAIT: Duration = Duration::from_secs(if cfg!(windows) { 60 } else { 20 });
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// 서버의 도구 제한 시간(120초)과 준비 대기(30초)보다 넉넉하게.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_LINE: usize = 16 * 1024 * 1024;
const APP_MISSING: &str =
    "DoorWest is not running and could not be started. Open the DoorWest app, then try again.";

#[derive(Clone, PartialEq)]
struct Endpoint {
    port: u16,
    token: String,
    pid: u32,
}

/// loopback의 `/mcp`만 받는다(토큰을 다른 곳으로 보내지 않게).
fn parse_endpoint(bytes: &[u8]) -> Option<Endpoint> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let port = v["url"]
        .as_str()?
        .strip_prefix("http://127.0.0.1:")?
        .strip_suffix("/mcp")?
        .parse()
        .ok()?;
    let token = v["token"].as_str()?;
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(Endpoint {
        port,
        token: token.to_string(),
        pid: u32::try_from(v["pid"].as_u64()?).ok()?,
    })
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // 신호 0은 있는지만 본다. 0 이하 pid는 프로세스 묶음이라 거른다.
    // 다른 사용자의 프로세스는 권한 없음(EPERM)으로 답하지만 살아 있다.
    let Some(pid) = i32::try_from(pid).ok().filter(|pid| *pid > 0) else {
        return false;
    };
    unsafe {
        kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

#[cfg(windows)]
use crate::proc::alive;

/// 살아 있는 앱의 주소와, 읽은 파일의 바이트.
fn read_live(path: &Path) -> Option<(Endpoint, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let endpoint = parse_endpoint(&bytes)?;
    alive(endpoint.pid).then_some((endpoint, bytes))
}

/// 끝난 앱이 남긴 파일(pid가 죽었다)을 지운다. 지웠으면 true. 읽은 뒤 바뀐 파일은 두고,
/// 모양이 다른 파일도 두다(앱이 켜질 때 덮어쓴다).
pub(crate) fn clear_dead(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Some(pid) = parse_endpoint(&bytes).map(|e| e.pid) else {
        return false;
    };
    if alive(pid) || std::fs::read(path).ok().as_deref() != Some(bytes.as_slice()) {
        return false;
    }
    eprintln!("DW relay: removing the endpoint file of an app that is not running");
    std::fs::remove_file(path).is_ok()
}

enum SendError {
    /// 서버가 요청을 받지 못했다. 다시 보내도 두 번 실행되지 않는다.
    NotDelivered,
    /// 보낸 뒤에 끊겼다. 도구가 이미 돌았을 수 있어 다시 보내지 않는다.
    Lost,
}

/// 요청 하나를 POST하고 (상태, 본문)을 받는다.
fn post(
    endpoint: &Endpoint,
    client: Option<&str>,
    body: &[u8],
) -> Result<(u16, Vec<u8>), SendError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream =
        TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| SendError::NotDelivered)?;
    stream
        .set_read_timeout(Some(ANSWER_TIMEOUT))
        .map_err(|_| SendError::NotDelivered)?;
    // 요청마다 새 연결이라, 앱이 권한 카드에 적을 이름을 매번 싣는다.
    let client = client
        .map(|name| format!("Mcp-Session-Id: {}\r\n", external::session_id(name)))
        .unwrap_or_default();
    let head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nAccept: application/json\r\n\
         {client}Content-Length: {}\r\nConnection: close\r\n\r\n",
        endpoint.port,
        endpoint.token,
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .map_err(|_| SendError::Lost)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|_| SendError::Lost)?;
    parse_response(&raw).ok_or(SendError::Lost)
}

/// 우리 서버(hyper)의 답: Content-Length를 가진 HTTP/1.1.
fn parse_response(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let body = &raw[split + 4..];
    let length = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok());
    if length.is_some_and(|n| n != body.len()) {
        return None;
    }
    Some((status, body.to_vec()))
}

type Launch = Box<dyn Fn() -> bool + Send + Sync>;

struct Relay {
    endpoint: PathBuf,
    launch: Launch,
    wait: Duration,
    /// 한 번 켜기에 실패하면 앱이 보일 때까지 다시 켜지 않는다.
    launch_failed: Mutex<bool>,
    /// `initialize`가 밝힌 클라이언트 이름.
    client: Mutex<Option<String>>,
}

impl Relay {
    /// 살아 있는 앱의 주소. 없으면 앱을 켜고 기다린다. `refused`는 방금 연결이 거절된 주소다 —
    /// 파일이 그대로라면 그 파일은 믿을 수 없다(끝난 앱의 pid를 다른 프로세스가 다시 쓰고 있다).
    fn locate(&self, refused: Option<&Endpoint>) -> Option<Endpoint> {
        let mut failed = self.launch_failed.lock().unwrap();
        clear_dead(&self.endpoint);
        if let Some((found, _)) = read_live(&self.endpoint) {
            *failed = false;
            if refused != Some(&found) {
                return Some(found);
            }
            eprintln!("DW relay: the endpoint file names an app that is not answering");
        }
        if *failed {
            return None;
        }
        eprintln!("DW relay: app is not running, starting it");
        if (self.launch)() {
            let deadline = Instant::now() + self.wait;
            while Instant::now() < deadline {
                if let Some(found) = read_live(&self.endpoint).map(|(found, _)| found) {
                    return Some(found);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        *failed = true;
        None
    }

    /// 메시지 하나를 보낸다. `Ok(None)`은 답할 것이 없다(202).
    fn exchange(&self, body: &[u8]) -> Result<Option<Value>, &'static str> {
        let mut endpoint = self.locate(None).ok_or(APP_MISSING)?;
        let client = self.client.lock().unwrap().clone();
        let mut retried = false;
        loop {
            match post(&endpoint, client.as_deref(), body) {
                Ok((202, _)) => return Ok(None),
                Ok((401, _)) if !retried => {
                    // 앱이 다시 켜졌을 수 있다: 파일을 다시 읽어 한 번만 더.
                    retried = true;
                    endpoint = self.locate(None).ok_or(APP_MISSING)?;
                }
                Err(SendError::NotDelivered) if !retried => {
                    // 서버가 그 포트에 없다. 파일이 그대로면 믿을 수 없는 파일이니 없는 것으로 친다.
                    retried = true;
                    endpoint = self.locate(Some(&endpoint)).ok_or(APP_MISSING)?;
                }
                Ok((status, reply)) => {
                    return serde_json::from_slice(&reply).map(Some).map_err(|_| {
                        eprintln!("DW relay: http status {status}");
                        "DoorWest rejected the request."
                    })
                }
                Err(SendError::NotDelivered) => return Err(APP_MISSING),
                Err(SendError::Lost) => {
                    return Err("The connection to DoorWest was lost before it answered.")
                }
            }
        }
    }

    /// stdin 한 줄의 답(없으면 None).
    fn answer(&self, line: &[u8]) -> Option<String> {
        match self.exchange(line) {
            // JSON 값을 다시 적어 한 줄로 만든다(개행이 끼지 않게).
            Ok(reply) => reply.map(|v| v.to_string()),
            Err(message) => {
                eprintln!("DW relay: {message}");
                let msg: Value = serde_json::from_slice(line).ok()?;
                // 알림과 클라이언트의 응답에는 답하지 않는다.
                msg.get("method")?;
                let id = msg.get("id")?;
                Some(
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": message } })
                        .to_string(),
                )
            }
        }
    }
}

/// 개행으로 나뉜 JSON-RPC를 읽어 요청마다 스레드 하나로 옮긴다(긴 도구 호출이 ping·취소를
/// 막지 않게). 입력이 끝나면 남은 답을 다 쓰고 돌아온다.
fn serve<R, W>(relay: Arc<Relay>, mut input: R, output: Arc<Mutex<W>>) -> io::Result<()>
where
    R: BufRead,
    W: Write + Send + 'static,
{
    let mut running = Vec::new();
    loop {
        let mut line = Vec::new();
        if Read::take(&mut input, MAX_LINE as u64 + 1).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.len() > MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
        }
        let line = line.trim_ascii().to_vec();
        if line.is_empty() {
            continue;
        }
        // 뒤 요청보다 먼저 적도록 읽는 스레드에서 본다.
        if let Some(name) = serde_json::from_slice::<Value>(&line)
            .ok()
            .filter(|m| m["method"] == "initialize")
            .and_then(|m| external::declared_name(&m))
        {
            *relay.client.lock().unwrap() = Some(name);
        }
        let relay = relay.clone();
        let output = output.clone();
        running.retain(|t: &std::thread::JoinHandle<()>| !t.is_finished());
        running.push(std::thread::spawn(move || {
            if let Some(reply) = relay.answer(&line) {
                let mut out = output.lock().unwrap();
                if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                    eprintln!("DW relay: stdout closed");
                }
            }
        }));
    }
    for thread in running {
        let _ = thread.join();
    }
    Ok(())
}

/// Tauri `app_data_dir`과 같은 자리(맥: `~/Library/Application Support/<identifier>`,
/// Windows: `%APPDATA%\<identifier>`).
fn endpoint_path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    #[cfg(windows)]
    let base = var("APPDATA")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(var("USERPROFILE")?).join("AppData").join("Roaming")))?;
    #[cfg(not(windows))]
    let base = PathBuf::from(var("HOME")?).join("Library/Application Support");
    Some(base.join(BUNDLE_ID).join("mcp").join("endpoint.json"))
}

/// 앱을 켠다. stdout은 MCP 흐름이라 자식에게 물려주지 않는다.
#[cfg(windows)]
fn launch_app() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    // 탐색기에 맡긴다: 앱이 중계기의 자식이 아니게 되어, 에이전트가 중계기를 job이나
    // `taskkill /T`로 끝내도 앱은 남고 MCP 파이프 핸들도 물려받지 않는다.
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Command::new(Path::new(&root).join("explorer.exe"))
        .arg(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// 앱을 켠다. stdout은 MCP 흐름이라 자식에게 물려주지 않는다.
#[cfg(not(windows))]
fn launch_app() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let bundled = exe.to_string_lossy().contains(".app/Contents/MacOS/");
    let mut command = if bundled {
        let mut c = Command::new("/usr/bin/open");
        c.args(["-b", BUNDLE_ID]);
        c
    } else if cfg!(debug_assertions) {
        Command::new(exe)
    } else {
        return false;
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // 에이전트가 중계기를 묶음째 끝내도 앱은 남는다.
    crate::proc::own_group(&mut command).spawn().is_ok()
}

/// `--mcp-stdio`의 본체. 끝낼 때의 종료 코드를 돌려준다.
pub fn run() -> i32 {
    let Some(endpoint) = endpoint_path() else {
        eprintln!("DW relay: the app data folder is unknown");
        return 1;
    };
    let relay = Arc::new(Relay {
        endpoint,
        launch: Box::new(launch_app),
        wait: LAUNCH_WAIT,
        launch_failed: Mutex::new(false),
        client: Mutex::new(None),
    });
    match serve(
        relay,
        io::stdin().lock(),
        Arc::new(Mutex::new(io::stdout())),
    ) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("DW relay: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-relay-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_endpoint(path: &Path, port: u16, pid: u32) {
        let body =
            json!({ "url": format!("http://127.0.0.1:{port}/mcp"), "token": "abc123", "pid": pid });
        std::fs::write(path, body.to_string()).unwrap();
    }

    /// 끝난 프로세스의 pid.
    fn dead_pid() -> u32 {
        let mut child = if cfg!(windows) {
            Command::new("cmd").args(["/c", "exit"]).spawn().unwrap()
        } else {
            Command::new("true").spawn().unwrap()
        };
        let dead = child.id();
        child.wait().unwrap();
        dead
    }

    /// 요청의 id를 그대로 돌려주고, id가 없으면 202를 주는 가짜 서버.
    fn fake_server() -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let mut length = 0usize;
                let mut authorized = false;
                let mut client = None;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    authorized |= line == "Authorization: Bearer abc123\r\n";
                    if let Some(id) = line.strip_prefix("Mcp-Session-Id: ") {
                        client = external::name_from_session_id(id.trim());
                    }
                    if let Some(n) = line.strip_prefix("Content-Length: ") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let msg: Value = serde_json::from_slice(&body).unwrap();
                let response = match msg.get("id") {
                    _ if !authorized => {
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_string()
                    }
                    None => "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n".to_string(),
                    Some(id) => {
                        let reply =
                            json!({ "jsonrpc": "2.0", "id": id, "result": { "client": client } })
                                .to_string();
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{reply}",
                            reply.len()
                        )
                    }
                };
                reader.into_inner().write_all(response.as_bytes()).unwrap();
            }
        });
        port
    }

    fn relay(endpoint: PathBuf, launch: Launch) -> Arc<Relay> {
        Arc::new(Relay {
            endpoint,
            launch,
            wait: Duration::from_millis(300),
            launch_failed: Mutex::new(false),
            client: Mutex::new(None),
        })
    }

    fn run_lines(relay: Arc<Relay>, input: &str) -> Vec<Value> {
        let out = Arc::new(Mutex::new(Vec::new()));
        serve(relay, Cursor::new(input.to_string()), out.clone()).unwrap();
        let bytes = out.lock().unwrap().clone();
        let mut replies: Vec<Value> = String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        replies.sort_by_key(|v| v["id"].as_i64());
        replies
    }

    #[test]
    fn bundle_id_matches_tauri_conf() {
        let conf: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], BUNDLE_ID);
    }

    #[test]
    fn lines_are_framed_and_notifications_stay_silent() {
        let dir = temp("frame");
        let file = dir.join("endpoint.json");
        write_endpoint(&file, fake_server(), std::process::id());
        // CRLF, 빈 줄, 202 알림, 개행 없는 마지막 줄.
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\r\n",
            "\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}",
        );
        let replies = run_lines(relay(file, Box::new(|| panic!("no launch"))), input);
        let ids: Vec<_> = replies.iter().map(|v| v["id"].as_i64()).collect();
        assert_eq!(ids, [Some(1), Some(2)]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn calls_after_initialize_carry_the_client_name() {
        let dir = temp("client");
        let file = dir.join("endpoint.json");
        write_endpoint(&file, fake_server(), std::process::id());
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",",
            "\"params\":{\"clientInfo\":{\"name\":\"claude-code\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\"}\n",
        );
        let replies = run_lines(relay(file, Box::new(|| panic!("no launch"))), input);
        assert_eq!(replies[1]["result"]["client"], "claude-code");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_app_is_an_error_after_one_launch() {
        let dir = temp("missing");
        let launches = Arc::new(AtomicUsize::new(0));
        let count = launches.clone();
        let relay = relay(
            dir.join("endpoint.json"),
            Box::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                true
            }),
        );
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\"}\n",
        );
        let replies = run_lines(relay, input);
        assert_eq!(replies.len(), 2);
        for reply in replies {
            assert_eq!(reply["error"]["code"], -32000);
            assert!(reply["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Open the DoorWest app"));
        }
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 죽은 앱이 남긴 파일(pid가 끝난 프로세스)은 지우고, 앱을 켜고, 새 파일을 쓴다.
    #[test]
    fn dead_pid_file_is_removed_then_the_app_is_launched() {
        let dir = temp("launch");
        let file = dir.join("endpoint.json");
        let dead = dead_pid();
        write_endpoint(&file, 1, dead);
        let stale = std::fs::read(&file).unwrap();
        let port = fake_server();
        let fresh = file.clone();
        let stale_at_launch = Arc::new(Mutex::new(None));
        let seen = stale_at_launch.clone();
        let relay = relay(
            file,
            Box::new(move || {
                *seen.lock().unwrap() = std::fs::read(&fresh).ok();
                write_endpoint(&fresh, port, std::process::id());
                true
            }),
        );
        let replies = run_lines(
            relay,
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n",
        );
        assert_eq!(replies[0]["id"], 7);
        assert!(replies[0].get("result").is_some(), "the fresh file is used");
        let left = stale_at_launch.lock().unwrap().clone();
        assert!(
            left.is_none() || left.as_deref() != Some(stale.as_slice()),
            "the dead file is gone before the app is started"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// pid는 살아 있지만 그 포트에 서버가 없다(끝난 앱의 번호를 다른 프로세스가 쓰고 있다):
    /// 파일을 믿지 않고 앱을 켠다.
    #[test]
    fn a_live_pid_with_no_server_is_treated_as_absent() {
        let dir = temp("reused");
        let file = dir.join("endpoint.json");
        // 닫힌 포트와 이 시험의 pid.
        let unused = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        write_endpoint(
            &file,
            unused.local_addr().unwrap().port(),
            std::process::id(),
        );
        drop(unused);
        let port = fake_server();
        let fresh = file.clone();
        let launches = Arc::new(AtomicUsize::new(0));
        let count = launches.clone();
        let relay = relay(
            file,
            Box::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                write_endpoint(&fresh, port, std::process::id());
                true
            }),
        );
        let replies = run_lines(
            relay,
            "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"ping\"}\n",
        );
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        assert_eq!(replies[0]["id"], 8, "{replies:?}");
        assert!(replies[0].get("result").is_some(), "the fresh file is used");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 살아 있는 앱의 파일과 모양이 다른 파일은 두고, 죽은 앱의 파일만 지운다.
    #[test]
    fn only_the_file_of_a_dead_app_is_removed() {
        let dir = temp("clear");
        let file = dir.join("endpoint.json");
        std::fs::write(&file, b"not json").unwrap();
        assert!(!clear_dead(&file), "an unreadable file is left alone");
        assert!(file.exists());
        write_endpoint(&file, 1, std::process::id());
        assert!(!clear_dead(&file), "a running app is left alone");
        assert!(file.exists());
        let dead = dead_pid();
        write_endpoint(&file, 1, dead);
        assert!(clear_dead(&file));
        assert!(!file.exists());
        assert!(!clear_dead(&file), "nothing left to remove");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_loopback_endpoints_are_used() {
        let ok = br#"{"url":"http://127.0.0.1:5/mcp","token":"ab","pid":1}"#;
        assert!(parse_endpoint(ok).is_some());
        for bad in [
            r#"{"url":"http://example.com/mcp","token":"ab","pid":1}"#,
            r#"{"url":"http://127.0.0.1:5@example.com/mcp","token":"ab","pid":1}"#,
            r#"{"url":"http://127.0.0.1:5/mcp","token":"a\r\nX: y","pid":1}"#,
        ] {
            assert!(parse_endpoint(bad.as_bytes()).is_none(), "{bad}");
        }
    }
}
