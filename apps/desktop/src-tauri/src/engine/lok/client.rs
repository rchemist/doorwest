//! 앱 쪽: 엔진 도우미를 띄우고, 요청·답·알림을 잇고, 죽음을 알아챈다.
//!
//! 문서 번호는 `세대 << 32 | 도우미의 번호`다. 도우미를 다시 띄우면 세대가 올라, 죽은 도우미의
//! 번호가 새 문서를 가리키는 일이 없다.
//!
//! 도우미가 살아 있으면서 답하지 않는 경우(멈춤)도 여기서 알아챈다: 요청마다 종류별 기한을 두고
//! (`wire::Request::limit`) 지키는 스레드가 기한을 넘기면 그 도우미를 끝낸다. 죽은 것과 같은
//! 길을 쓰므로 화면은 같은 "다시 열기" 패널을 보인다.

use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Stdio;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::oneshot;

use crate::proc;

use super::office::{LokError, LokResult};
use super::wire::{self, Frame, Kind, Request, Stream};

/// 요청의 상한을 정하는 함수. 시험은 짧게 바꾼다.
pub type Limits = fn(&Request) -> Duration;

/// 도우미를 가려내는 명령줄 인자.
pub const HELPER_ARG: &str = "--lok-helper";

const GENERATION: u64 = 1 << 32;

/// 새로 띄운 도우미의 첫 요청에 더 주는 시간. 첫 요청은 엔진을 메모리에 올리는 일까지 담는데,
/// Rosetta에서 77~87초 걸렸다. 더 느린 컴퓨터의 멀쩡한 엔진을 멈춘 것으로 보고 끊지 않게 한다.
/// 아직 연 문서가 없을 때라, 정말 멈췄을 때 늦게 알아채도 잃을 글이 없다.
const ENGINE_START: Duration = Duration::from_secs(180);

/// 앱이 받는 소식.
#[derive(Debug)]
pub enum Notice {
    /// 문서가 알려 온 변화(`key`는 앱의 문서 번호).
    Doc(Value),
    /// 도우미가 죽었다. 번호가 `below`보다 작은 문서는 모두 사라졌다.
    Stopped { below: u64 },
}

type Notify = Arc<dyn Fn(Notice) + Send + Sync>;

/// 도우미를 띄우는 법.
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<std::ffi::OsString>,
    pub envs: Vec<(String, String)>,
    /// 띄운 도우미의 번호를 적어 두는 폴더(다음 시작 때 남은 것을 치운다).
    pub pid_dir: PathBuf,
}

/// 요청 하나의 답. 오류는 도우미가 보낸 글이다.
pub type Answer = Result<(Value, Vec<u8>), String>;
pub struct Pending(oneshot::Receiver<Answer>);

impl Pending {
    pub async fn wait(self) -> Answer {
        self.0.await.unwrap_or_else(|_| Err(crashed()))
    }

    #[cfg(test)]
    pub fn blocking_wait(self) -> Answer {
        self.0.blocking_recv().unwrap_or_else(|_| Err(crashed()))
    }
}

fn crashed() -> String {
    "engine_crashed".into()
}

/// 도우미가 보낸 오류 글을 화면이 아는 코드로.
pub fn error_code(text: &str) -> LokError {
    const CODES: [&str; 12] = [
        "closed",
        "bad_argument",
        "io",
        "write_denied",
        "engine_missing",
        "engine_load",
        "engine_unsupported",
        "engine_stopped",
        "engine_crashed",
        "load_failed",
        "save_failed",
        "sheets_unsupported",
    ];
    LokError(
        CODES
            .into_iter()
            .find(|code| *code == text)
            .unwrap_or("engine_stopped"),
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

struct Waiting {
    last: u64,
    foreground: bool,
    replies: HashMap<u64, Due>,
    /// 도우미가 마지막으로 답한 때(없으면 연결한 때). 도우미는 요청을 차례로 하나씩
    /// 처리하므로, 줄 맨 앞의 요청은 그때부터 돌고 있다.
    free: Instant,
    dead: bool,
}

impl Waiting {
    /// 줄 맨 앞 요청(번호가 가장 작은 것)과 그 기한. 맨 앞만 본다 — 뒤의 요청은 맨 앞이
    /// 끝난 뒤에야 시작되므로 맨 앞이 기한 안이면 뒤도 기한 안이다.
    fn head(&self) -> Option<(Instant, &Due)> {
        self.replies
            .iter()
            .min_by_key(|(id, _)| *id)
            .map(|(_, due)| (due.at(self.free), due))
    }
}

/// 답을 기다리는 요청 하나.
struct Due {
    sent: Instant,
    limit: Duration,
    reply: oneshot::Sender<Answer>,
}

impl Due {
    /// 줄에서 앞 요청을 기다린 시간은 세지 않는다: 도우미가 놓인 뒤 보낸 때부터 센다.
    fn at(&self, free: Instant) -> Instant {
        self.sent.max(free) + self.limit
    }
}

impl Default for Waiting {
    fn default() -> Self {
        Waiting {
            last: 0,
            foreground: false,
            replies: HashMap::new(),
            free: Instant::now(),
            dead: false,
        }
    }
}

/// 요청들과 기한 감시 스레드가 나누는 상태.
struct Watch {
    waiting: Mutex<Waiting>,
    signal: Condvar,
}

/// 살아 있는 도우미 하나.
pub struct Connection {
    /// 이 도우미가 준 번호에 더하는 값.
    base: u64,
    outbox: mpsc::Sender<Frame>,
    watch: Arc<Watch>,
    pid: Option<i32>,
    limits: Limits,
    /// 첫 요청의 상한에 더하는 시간.
    warm_up: Duration,
}

impl Connection {
    fn start(
        stream: Stream,
        base: u64,
        pid: Option<i32>,
        notify: Notify,
        quitting: Arc<AtomicBool>,
        limits: Limits,
        warm_up: Duration,
    ) -> std::io::Result<Arc<Connection>> {
        wire::widen_buffers(&stream);
        let reader = stream.try_clone()?;
        // 멈춘 도우미를 끝낼 때 소켓을 닫는 손.
        let closer = stream.try_clone()?;
        let (outbox, frames) = mpsc::channel::<Frame>();
        // 쓰기를 따로 두어 부르는 쪽(창의 주 스레드 포함)이 막히지 않게 하고 순서를 지킨다.
        std::thread::Builder::new()
            .name("lok-send".into())
            .spawn(move || {
                let mut out = BufWriter::new(stream);
                for frame in frames {
                    if frame.write(&mut out).is_err() {
                        break;
                    }
                }
                let _ = out.get_ref().shutdown(Shutdown::Both);
            })?;
        let watch = Arc::new(Watch {
            waiting: Mutex::new(Waiting {
                free: Instant::now(),
                ..Waiting::default()
            }),
            signal: Condvar::new(),
        });
        let shared = watch.clone();
        std::thread::Builder::new()
            .name("lok-receive".into())
            .spawn(move || {
                let mut input = BufReader::new(reader);
                while let Ok(frame) = Frame::read(&mut input) {
                    match frame.kind {
                        Kind::Event => {
                            // 예열용 빈 문서의 알림은 화면의 대기 목록에 쌓지 않는다.
                            if !lock(&shared.waiting).foreground {
                                continue;
                            }
                            let mut event = frame.value();
                            if let Some(key) = event["key"].as_u64() {
                                event["key"] = (base + key).into();
                                notify(Notice::Doc(event));
                            }
                        }
                        Kind::Ok | Kind::Error => {
                            let due = {
                                let mut waiting = lock(&shared.waiting);
                                waiting.free = Instant::now();
                                waiting.replies.remove(&frame.id)
                            };
                            shared.signal.notify_one();
                            let Some(due) = due else {
                                continue;
                            };
                            let answer = if frame.kind == Kind::Ok {
                                Ok((frame.value(), frame.data))
                            } else {
                                Err(frame.value().as_str().unwrap_or_default().to_owned())
                            };
                            // 답을 기다리지 않는 요청(입력)의 실패는 화면이 아니라 로그에 남긴다.
                            match answer {
                                Ok(answer) => {
                                    let _ = due.reply.send(Ok(answer));
                                }
                                Err(text) => {
                                    if due.reply.send(Err(text.clone())).is_err() {
                                        crate::log_dw(&format!("office input failed: {text}"));
                                    }
                                }
                            }
                        }
                        Kind::Request => break,
                    }
                }
                let (lost, foreground) = {
                    let mut waiting = lock(&shared.waiting);
                    waiting.dead = true;
                    (waiting.replies.drain().collect::<Vec<_>>(), waiting.foreground)
                };
                shared.signal.notify_all();
                for (_, due) in lost {
                    let _ = due.reply.send(Err(crashed()));
                }
                if !quitting.load(Ordering::SeqCst) {
                    crate::log_dw("office helper stopped");
                    if !foreground {
                        return;
                    }
                    notify(Notice::Stopped {
                        below: base + GENERATION,
                    });
                }
            })?;
        // 기한 감시: 답이 상한을 넘기면 죽은 것으로 본다.
        let guarded = watch.clone();
        let end = move || {
            if let Some(pid) = pid {
                kill_group(pid);
            }
            let _ = closer.shutdown(Shutdown::Both);
        };
        std::thread::Builder::new()
            .name("lok-watch".into())
            .spawn(move || guard(&guarded, end))?;
        Ok(Arc::new(Connection {
            base,
            outbox,
            watch,
            pid,
            limits,
            warm_up,
        }))
    }

    fn alive(&self) -> bool {
        !lock(&self.watch.waiting).dead
    }

    /// 줄에 세운다. 도우미가 이미 끝났으면 답은 바로 `engine_crashed`.
    fn enqueue(
        &self,
        request: &Request,
        reply: oneshot::Sender<Answer>,
        data: Vec<u8>,
        expected: Option<u64>,
    ) -> LokResult<()> {
        let mut waiting = lock(&self.watch.waiting);
        if waiting.dead {
            let _ = reply.send(Err(crashed()));
            return Err(LokError("engine_crashed"));
        }
        // 번호 확인과 삽입을 같은 잠금 안에서 한다. 다른 요청이 앞서면 예열을 끝낸다.
        if let Some(last) = expected {
            if waiting.last != last {
                return Ok(());
            }
        } else {
            waiting.foreground = true;
        }
        waiting.last += 1;
        let id = waiting.last;
        let mut limit = (self.limits)(request);
        if id == 1 {
            limit = limit.saturating_add(self.warm_up);
        }
        waiting.replies.insert(
            id,
            Due {
                sent: Instant::now(),
                limit,
                reply,
            },
        );
        // 잠근 채 넣어 번호 순서와 보내는 순서를 맞춘다. 보낼 곳이 없으면 받는 쪽이 죽음을
        // 알아채고 답을 채운다.
        let sent = self
            .outbox
            .send(Frame::new(Kind::Request, id, request, data));
        self.watch.signal.notify_one();
        sent.map_err(|_| LokError("engine_crashed"))
    }

    // 첫 요청만 예열을 시작할 수 있어 같은 연결에서는 한 번만 돈다.
    pub async fn warm(&self, formats: Vec<String>) -> Result<(), String> {
        let steps = std::iter::once(Request::Warm)
            .chain(formats.into_iter().map(|format| Request::Blank { format }));
        for (last, request) in steps.enumerate() {
            let (reply, answer) = oneshot::channel();
            self.enqueue(&request, reply, Vec::new(), Some(last as u64))
                .map_err(|e| e.to_string())?;
            // 다른 요청이 먼저 들어와 송신자가 사라졌으면 조용히 끝낸다.
            let Ok(result) = answer.await else { break };
            result?;
        }
        Ok(())
    }

    /// 요청을 줄에 세운다. 답은 `Pending`으로 받는다.
    pub fn request(&self, request: &Request, data: Vec<u8>) -> Pending {
        let (reply, answer) = oneshot::channel();
        let _ = self.enqueue(request, reply, data, None);
        Pending(answer)
    }

    /// 답을 기다리지 않는 요청(입력). 기한은 다른 요청과 같이 지킨다 — 그래서 줄에 번호으로
    /// 서고, 도우미는 짧은 답을 준다.
    pub fn post(&self, request: &Request) -> LokResult<()> {
        let (reply, _) = oneshot::channel();
        self.enqueue(request, reply, Vec::new(), None)
    }

    /// 도우미의 문서 번호를 앱의 번호로.
    pub fn public_key(&self, key: u64) -> u64 {
        self.base + key
    }
}

#[derive(Default)]
struct State {
    connection: Option<Arc<Connection>>,
    generation: u64,
}

pub struct Client {
    launch: Launch,
    notify: Notify,
    quitting: Arc<AtomicBool>,
    state: Mutex<State>,
    limits: Limits,
    warm_up: Duration,
}

impl Client {
    pub fn new(launch: Launch, notify: impl Fn(Notice) + Send + Sync + 'static) -> Client {
        Client {
            launch,
            notify: Arc::new(notify),
            quitting: Arc::new(AtomicBool::new(false)),
            state: Mutex::new(State::default()),
            limits: Request::limit,
            warm_up: ENGINE_START,
        }
    }

    /// 시험: 요청의 상한을 짧게 바꾼다.
    #[cfg(test)]
    pub fn with_limits(mut self, limits: Limits) -> Client {
        self.limits = limits;
        self.warm_up = Duration::ZERO;
        self
    }

    /// 살아 있는 도우미. 없으면 띄운다(새 문서를 여는 길에서만 부른다).
    pub fn connect(&self) -> LokResult<Arc<Connection>> {
        let mut state = lock(&self.state);
        if let Some(connection) = state.connection.as_ref().filter(|c| c.alive()) {
            return Ok(connection.clone());
        }
        let connection = self.spawn(state.generation * GENERATION).map_err(|e| {
            crate::log_dw(&format!("office helper did not start: {e}"));
            LokError("engine_load")
        })?;
        state.generation += 1;
        state.connection = Some(connection.clone());
        Ok(connection)
    }

    /// 그 문서를 가진 도우미와 도우미 쪽 번호. 그 도우미가 죽었으면 `engine_crashed`.
    pub fn document(&self, key: u64) -> LokResult<(Arc<Connection>, u64)> {
        let state = lock(&self.state);
        match state.connection.as_ref() {
            Some(c) if c.alive() && key & !(GENERATION - 1) == c.base => {
                Ok((c.clone(), key - c.base))
            }
            Some(_) => Err(LokError("engine_crashed")),
            None => Err(LokError("closed")),
        }
    }

    fn spawn(&self, base: u64) -> std::io::Result<Arc<Connection>> {
        let mut command = Command::new(&self.launch.program);
        command
            .args(&self.launch.args)
            .envs(self.launch.envs.iter().map(|(k, v)| (k, v)));
        // 앱과 따로 묶어, 끝낼 때 엔진이 띄운 것까지 한꺼번에 끝낸다.
        let (mine, mut child) = spawn_linked(proc::own_group(&mut command))?;
        let pid = child.id() as i32;
        crate::log_dw(&format!("office helper pid={pid}"));
        let pid_file = self.launch.pid_dir.join(pid.to_string());
        let _ = std::fs::create_dir_all(&self.launch.pid_dir);
        let _ = std::fs::write(&pid_file, b"");
        let closer = mine.try_clone()?;
        let connection = Connection::start(
            mine,
            base,
            Some(pid),
            self.notify.clone(),
            self.quitting.clone(),
            self.limits,
            self.warm_up,
        );
        if connection.is_err() {
            kill_group(pid);
        }
        std::thread::Builder::new()
            .name("lok-wait".into())
            .spawn(move || {
                let status = child.wait();
                crate::log_dw(&format!("office helper exit pid={pid} status={status:?}"));
                // 엔진이 남긴 자식이 소켓을 붙들고 있어도 읽기가 끝나게 한다.
                kill_group(pid);
                let _ = closer.shutdown(Shutdown::Both);
                let _ = std::fs::remove_file(pid_file);
            })?;
        connection
    }

    /// 앱을 끝낼 때.
    pub fn shutdown(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        if let Some(connection) = lock(&self.state).connection.take() {
            if let Some(pid) = connection.pid.filter(|_| connection.alive()) {
                kill_group(pid);
                let _ = std::fs::remove_file(self.launch.pid_dir.join(pid.to_string()));
            }
        }
    }

    /// 시험: 프로세스 없이 소켓 반대쪽을 손으로 움직인다.
    #[cfg(test)]
    pub fn adopt(&self, stream: Stream, limits: Limits) -> Arc<Connection> {
        self.adopt_cold(stream, limits, Duration::ZERO)
    }

    /// 시험: 첫 요청에 엔진 준비 시간을 더 주는 연결.
    #[cfg(test)]
    pub fn adopt_cold(&self, stream: Stream, limits: Limits, warm_up: Duration) -> Arc<Connection> {
        let mut state = lock(&self.state);
        let connection = Connection::start(
            stream,
            state.generation * GENERATION,
            None,
            self.notify.clone(),
            self.quitting.clone(),
            limits,
            warm_up,
        )
        .expect("connection");
        state.generation += 1;
        state.connection = Some(connection.clone());
        connection
    }

    #[cfg(test)]
    pub fn helper_pid(&self) -> Option<i32> {
        lock(&self.state).connection.as_ref().and_then(|c| c.pid)
    }
}

/// 기한을 지킨다. 답이 상한을 넘긴 요청이 있으면 도우미를 멈춘 것으로 보고 끝낸다 — 죽은
/// 것과 같은 길이라 화면은 같은 "다시 열기" 패널을 보인다. 기다리는 동안 다른 스레드(창의 주
/// 스레드 포함)는 막히지 않는다.
fn guard(watch: &Watch, end: impl Fn()) {
    let mut held = lock(&watch.waiting);
    while !held.dead {
        let Some((due, head)) = held.head() else {
            held = watch.signal.wait(held).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let left = due.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            held = watch
                .signal
                .wait_timeout(held, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
            continue;
        }
        let limit = head.limit;
        held.dead = true;
        let lost: Vec<_> = held.replies.drain().map(|(_, due)| due).collect();
        drop(held);
        crate::log_dw(&format!(
            "office helper hung: no answer for {} ms, {} request(s) in line",
            limit.as_millis(),
            lost.len()
        ));
        for due in lost {
            let _ = due.reply.send(Err(crashed()));
        }
        end();
        return;
    }
}

/// 도우미를 띄우고 이쪽 끝을 돌려준다.
#[cfg(unix)]
fn spawn_linked(command: &mut Command) -> std::io::Result<(Stream, Child)> {
    let (mine, theirs) = Stream::pair()?;
    let child = command
        .stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
        .spawn()?;
    // Command가 쥔 반대쪽 끝을 놓는다.
    command.stdin(Stdio::null());
    proc::track(child.id() as i32);
    Ok((mine, child))
}

#[cfg(windows)]
fn spawn_linked(command: &mut Command) -> std::io::Result<(Stream, Child)> {
    Stream::spawn(command, proc::track)
}

fn kill_group(pid: i32) {
    proc::signal_group(pid, proc::SIGKILL);
}

/// Windows의 도우미는 앱과 함께 끝난다(proc.rs).
#[cfg(windows)]
pub fn clean_stale(_pid_dir: &Path) {}

/// 지난 실행이 남긴 도우미를 치운다. 주인이 사라진(부모가 1인) 도우미만 끝낸다 — 같은 자료
/// 폴더를 쓰는 다른 실행의 도우미는 둔다.
#[cfg(unix)]
pub fn clean_stale(pid_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(pid_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<i32>().ok())
        else {
            continue;
        };
        let Ok(output) = Command::new("/bin/ps")
            .args(["-o", "ppid=,command=", "-p", &pid.to_string()])
            .output()
        else {
            continue;
        };
        let line = String::from_utf8_lossy(&output.stdout);
        let mut words = line.split_whitespace();
        let parent = words.next();
        if words.any(|w| w == HELPER_ARG) {
            if parent != Some("1") {
                continue;
            }
            crate::log_dw(&format!("office helper leftover pid={pid}"));
            kill_group(pid);
            // SAFETY: 위에서 도우미로 확인한 프로세스다.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = std::fs::remove_file(entry.path());
    }
}
