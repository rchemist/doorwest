//! PTY 하나와 그 상태 판정. Tauri를 모른다.
//!
//! 상태는 출력 신호로 정한다: 출력이 있으면 실행 중, 2분 동안 조용하거나 CLI가 알림(BEL·OSC 9·
//! OSC 777)을 보내면 대기, 우리 권한 카드가 떠 있으면 확인 필요.
// 출처: stablyai/orca src/shared/program-status/osc-scanner.ts, terminal-agent-status-processor.ts
// (MIT) — 제목·알림 신호를 상태로 읽는 방식을 옮겨 새로 씀.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::proc::{self, signal_group};
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};

pub const SILENCE: Duration = Duration::from_secs(2 * 60);
/// 대기로 이만큼 지나면 프로세스를 내린다.
pub const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);
const TICK: Duration = Duration::from_millis(500);
/// 끝난 뒤 남은 출력을 읽을 시간.
const DRAIN: Duration = Duration::from_millis(200);
const OSC_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Running,
    Waiting,
    Idle,
    Exited,
}

impl Phase {
    pub fn id(self) -> &'static str {
        match self {
            Phase::Running => "running",
            Phase::Waiting => "waiting",
            Phase::Idle => "idle",
            Phase::Exited => "exited",
        }
    }
}

/// 바뀐 상태와 그 까닭(`output`·`signal`·`silence`·`permission`·`exit`).
pub type Change = (Phase, &'static str);

#[derive(Debug, Default, Clone, PartialEq)]
enum Escape {
    #[default]
    Ground,
    Esc,
    Osc(Vec<u8>),
    OscEsc(Vec<u8>),
}

/// 출력 조각에서 읽은 것.
#[derive(Debug, Default, PartialEq)]
struct Signals {
    /// 화면에 쓰는 바이트나 도는 중 표시(점자 회전 제목)가 있었다.
    activity: bool,
    /// 그 뒤에 알림이 왔다(차례가 끝났거나 사용자를 부른다).
    notice: bool,
}

fn end_osc(body: &[u8], signals: &mut Signals) {
    // OSC 9;4는 진행 막대라 알림이 아니다.
    let notice =
        (body.starts_with(b"9;") && !body.starts_with(b"9;4;")) || body.starts_with(b"777;notify");
    let spinner = body
        .strip_prefix(b"0;")
        .or_else(|| body.strip_prefix(b"2;"))
        .and_then(|title| std::str::from_utf8(title).ok())
        .and_then(|title| title.chars().next())
        .is_some_and(|c| matches!(c, '\u{2801}'..='\u{28ff}'));
    if notice {
        signals.notice = true;
    } else if spinner {
        *signals = Signals {
            activity: true,
            notice: false,
        };
    }
}

/// 조각 경계를 넘는 이스케이프를 이어 읽는다.
fn scan(state: &mut Escape, bytes: &[u8]) -> Signals {
    let mut signals = Signals::default();
    let draw = |signals: &mut Signals| {
        *signals = Signals {
            activity: true,
            notice: false,
        }
    };
    for &b in bytes {
        *state = match std::mem::take(state) {
            Escape::Ground => match b {
                0x1b => Escape::Esc,
                0x07 => {
                    signals.notice = true;
                    Escape::Ground
                }
                _ => {
                    draw(&mut signals);
                    Escape::Ground
                }
            },
            Escape::Esc if b == b']' => Escape::Osc(Vec::new()),
            Escape::Esc => {
                draw(&mut signals);
                Escape::Ground
            }
            Escape::Osc(body) if b == 0x07 => {
                end_osc(&body, &mut signals);
                Escape::Ground
            }
            Escape::Osc(body) if b == 0x1b => Escape::OscEsc(body),
            Escape::Osc(mut body) => {
                if body.len() < OSC_LIMIT {
                    body.push(b);
                }
                Escape::Osc(body)
            }
            Escape::OscEsc(body) => {
                end_osc(&body, &mut signals);
                Escape::Ground
            }
        };
    }
    signals
}

#[derive(Debug)]
pub struct Tracker {
    phase: Phase,
    /// 마지막 출력·입력.
    last: Instant,
    /// 떠 있는 권한 카드 수.
    held: u32,
    escape: Escape,
}

impl Tracker {
    pub fn new(now: Instant) -> Self {
        Tracker {
            phase: Phase::Running,
            last: now,
            held: 0,
            escape: Escape::Ground,
        }
    }

    #[cfg(test)]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    fn to(&mut self, phase: Phase, reason: &'static str) -> Option<Change> {
        if self.phase == phase || self.phase == Phase::Exited {
            return None;
        }
        self.phase = phase;
        Some((phase, reason))
    }

    pub fn output(&mut self, bytes: &[u8], now: Instant) -> Option<Change> {
        let signals = scan(&mut self.escape, bytes);
        if signals.activity {
            self.last = now;
        }
        if self.held > 0 {
            return None;
        }
        if signals.notice {
            self.to(Phase::Idle, "signal")
        } else if signals.activity {
            self.to(Phase::Running, "output")
        } else {
            None
        }
    }

    pub fn input(&mut self, now: Instant) {
        self.last = now;
    }

    pub fn tick(&mut self, now: Instant) -> Option<Change> {
        let quiet = now.saturating_duration_since(self.last);
        if self.phase == Phase::Running && quiet >= SILENCE {
            return self.to(Phase::Idle, "silence");
        }
        None
    }

    /// 쓰지 않는 채로 오래돼 내릴 때가 됐는가.
    pub fn expired(&self, now: Instant) -> bool {
        self.phase == Phase::Idle && now.saturating_duration_since(self.last) >= IDLE_LIMIT
    }

    pub fn hold(&mut self) -> Option<Change> {
        self.held += 1;
        self.to(Phase::Waiting, "permission")
    }

    pub fn release(&mut self, now: Instant) -> Option<Change> {
        self.held = self.held.saturating_sub(1);
        if self.held > 0 || self.phase != Phase::Waiting {
            return None;
        }
        self.last = now;
        self.to(Phase::Running, "permission")
    }

    pub fn exit(&mut self) -> Option<Change> {
        self.to(Phase::Exited, "exit")
    }
}

pub enum Event<'a> {
    Output(&'a [u8]),
    State(Change),
    Exited(Option<u32>),
}

pub type Sink = Arc<dyn Fn(Event<'_>) + Send + Sync>;

pub struct Launch<'a> {
    pub program: &'a Path,
    pub args: &'a [String],
    pub env: &'a [(String, String)],
    pub cwd: &'a Path,
    pub cols: u16,
    pub rows: u16,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(20, 500),
        rows: rows.clamp(5, 300),
        pixel_width: 0,
        pixel_height: 0,
    }
}

pub struct Pty {
    /// 자식은 새 세션의 우두머리라 pid가 곧 프로세스 그룹이다.
    pid: i32,
    /// 끝난 뒤 Windows에서는 비운다(ConPTY를 닫아야 conhost와 읽기 스레드가 끝난다).
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    input: Sender<Vec<u8>>,
    tracker: Mutex<Tracker>,
    dead: AtomicBool,
    sink: Sink,
}

impl Pty {
    pub fn spawn(launch: Launch<'_>, sink: Sink) -> io::Result<Arc<Pty>> {
        let other = |e: &dyn std::fmt::Display| io::Error::other(e.to_string());
        let pair = native_pty_system()
            .openpty(size(launch.cols, launch.rows))
            .map_err(|e| other(&e))?;
        let mut command = CommandBuilder::new(launch.program);
        command.args(launch.args);
        command.env_clear();
        for (name, value) in launch.env {
            command.env(name, value);
        }
        command.cwd(launch.cwd);
        let mut child = pair.slave.spawn_command(command).map_err(|e| other(&e))?;
        drop(pair.slave);
        let pid = child.process_id().unwrap_or_default() as i32;
        proc::track(pid);
        let mut reader = pair.master.try_clone_reader().map_err(|e| other(&e))?;
        let mut writer = pair.master.take_writer().map_err(|e| other(&e))?;
        let (input, typed) = channel::<Vec<u8>>();
        let pty = Arc::new(Pty {
            pid,
            master: Mutex::new(Some(pair.master)),
            input,
            tracker: Mutex::new(Tracker::new(Instant::now())),
            dead: AtomicBool::new(false),
            sink,
        });
        // 자식이 읽지 않아 쓰기가 막혀도 부른 쪽은 멈추지 않는다.
        std::thread::spawn(move || {
            for bytes in typed {
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let reading = pty.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(n @ 1..) = reader.read(&mut chunk) {
                (reading.sink)(Event::Output(&chunk[..n]));
                reading.change(|t| t.output(&chunk[..n], Instant::now()));
            }
        });
        let waiting = pty.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|s| s.exit_code());
            waiting.dead.store(true, Ordering::SeqCst);
            // 남긴 손자 프로세스가 있으면 함께 끝낸다.
            signal_group(waiting.pid, proc::SIGKILL);
            std::thread::sleep(DRAIN);
            if cfg!(windows) {
                // 닫는 일은 남은 출력을 읽는 동안 끝나므로 잠금 밖에서 한다.
                let master = waiting.master.lock().unwrap().take();
                drop(master);
            }
            waiting.change(Tracker::exit);
            (waiting.sink)(Event::Exited(code));
        });
        let ticking = pty.clone();
        std::thread::spawn(move || {
            while !ticking.dead() {
                std::thread::sleep(TICK);
                ticking.change(|t| t.tick(Instant::now()));
                if ticking.tracker.lock().unwrap().expired(Instant::now()) {
                    ticking.kill();
                }
            }
        });
        Ok(pty)
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }

    pub fn dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub fn phase(&self) -> Phase {
        self.tracker.lock().unwrap().phase()
    }

    /// 상태를 바꾸고, 바뀌었으면 알린다(잠금을 푼 뒤에).
    pub fn change(&self, job: impl FnOnce(&mut Tracker) -> Option<Change>) {
        let change = job(&mut self.tracker.lock().unwrap());
        if let Some(change) = change {
            (self.sink)(Event::State(change));
        }
    }

    pub fn write(&self, bytes: Vec<u8>) {
        self.tracker.lock().unwrap().input(Instant::now());
        let _ = self.input.send(bytes);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Some(master) = self.master.lock().unwrap().as_ref() {
            let _ = master.resize(size(cols, rows));
        }
    }

    /// 프로세스 그룹째 끝낸다. 2초 안에 안 끝나면 강제로.
    pub fn kill(&self) {
        if self.dead.swap(true, Ordering::SeqCst) {
            return;
        }
        let pid = self.pid;
        signal_group(pid, proc::SIGHUP);
        signal_group(pid, proc::SIGTERM);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            signal_group(pid, proc::SIGKILL);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn two_minutes_of_silence_make_a_running_session_idle() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert_eq!(t.output(b"working", at(t0, 1)), None);
        assert_eq!(t.tick(at(t0, 120)), None);
        assert_eq!(t.tick(at(t0, 121)), Some((Phase::Idle, "silence")));
        // 제목만 바뀌는 출력은 일이 아니다.
        assert_eq!(
            t.output(b"\x1b]0;\xe2\x9c\xb3 title\x07", at(t0, 130)),
            None
        );
        assert_eq!(
            t.output(b"more", at(t0, 140)),
            Some((Phase::Running, "output"))
        );
        assert!(!t.expired(at(t0, 140 + 3600)), "running never expires");
        t.tick(at(t0, 260));
        assert!(t.expired(at(t0, 140 + 30 * 60)));
    }

    #[test]
    fn notices_end_a_turn_and_spinners_start_one() {
        let t0 = Instant::now();
        for notice in [
            &b"done\x07"[..],
            b"\x1b]9;Task done\x07",
            b"\x1b]777;notify;a;b\x1b\\",
        ] {
            let mut t = Tracker::new(t0);
            assert_eq!(t.output(notice, t0), Some((Phase::Idle, "signal")));
        }
        let mut t = Tracker::new(t0);
        assert_eq!(t.output(b"\x1b]9;4;1;50\x07", t0), None, "progress bar");
        t.tick(at(t0, 120));
        // 조각이 나뉘어 와도 읽는다(U+2802).
        assert_eq!(t.output(b"\x1b]0;\xe2", at(t0, 121)), None);
        assert_eq!(
            t.output(b"\xa0\x82 busy\x07", at(t0, 121)),
            Some((Phase::Running, "output"))
        );
    }

    #[test]
    fn a_held_card_outranks_output_and_silence() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert_eq!(t.hold(), Some((Phase::Waiting, "permission")));
        assert_eq!(t.output(b"x\x07", at(t0, 1)), None);
        assert_eq!(t.tick(at(t0, 999)), None);
        assert_eq!(t.release(at(t0, 999)), Some((Phase::Running, "permission")));
        assert_eq!(t.exit(), Some((Phase::Exited, "exit")));
        assert_eq!(t.output(b"late", at(t0, 1000)), None);
    }

    #[cfg(unix)]
    mod shell_tests {
        use std::sync::mpsc::{channel, Receiver};

        use super::*;

        enum Seen {
            Output(String),
            Exited(Option<u32>),
        }

        fn shell(script: &str) -> (Arc<Pty>, Receiver<Seen>) {
            let (send, seen) = channel();
            let send = Mutex::new(send);
            let sink: Sink = Arc::new(move |event| {
                let send = send.lock().unwrap();
                let _ = match event {
                    Event::Output(bytes) => {
                        send.send(Seen::Output(String::from_utf8_lossy(bytes).into()))
                    }
                    Event::Exited(code) => send.send(Seen::Exited(code)),
                    Event::State(_) => Ok(()),
                };
            });
            let args = ["-c".to_string(), script.to_string()];
            let env = [("PATH".to_string(), "/usr/bin:/bin".to_string())];
            let launch = Launch {
                program: Path::new("/bin/sh"),
                args: &args,
                env: &env,
                cwd: Path::new("/"),
                cols: 80,
                rows: 24,
            };
            (Pty::spawn(launch, sink).unwrap(), seen)
        }

        /// 출력에 `want`가 나올 때까지(끝나면 끝난 코드를).
        fn until(seen: &Receiver<Seen>, want: Option<&str>) -> Option<u32> {
            let mut all = String::new();
            loop {
                match seen
                    .recv_timeout(Duration::from_secs(10))
                    .expect("pty event")
                {
                    Seen::Output(text) => {
                        all.push_str(&text);
                        if want.is_some_and(|w| all.contains(w)) {
                            return None;
                        }
                    }
                    Seen::Exited(code) => {
                        assert!(want.is_none(), "exited before {want:?}: {all}");
                        return code;
                    }
                }
            }
        }

        fn group_alive(pid: i32) -> bool {
            // 안전: 신호 0은 아무것도 보내지 않고 있는지만 본다.
            unsafe { libc::kill(-pid, 0) == 0 }
        }

        #[test]
        fn input_reaches_the_child_and_kill_takes_the_group() {
            let (pty, seen) =
                shell("test -t 0 && echo tty; read line; echo got:$line; sleep 60 & sleep 60");
            until(&seen, Some("tty"));
            pty.resize(100, 30);
            pty.write(b"hello\n".to_vec());
            until(&seen, Some("got:hello"));
            let pid = pty.pid();
            assert!(group_alive(pid));
            pty.kill();
            until(&seen, None);
            assert_eq!(pty.phase(), Phase::Exited);
            for _ in 0..100 {
                if !group_alive(pid) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(!group_alive(pid), "children outlived the session");
        }

        #[test]
        fn a_child_that_ends_reports_its_code() {
            let (pty, seen) = shell("exit 3");
            assert_eq!(until(&seen, None), Some(3));
            assert!(pty.dead());
        }
    }

    /// ConPTY: 화면이 커서 자리 물음(ESC[6n)에 답하면 돌고, 끝내면 손자까지 남지 않으며
    /// 읽기 스레드도 끝난다(ConPTY를 닫는다).
    #[cfg(windows)]
    #[test]
    fn a_conpty_session_stops_with_its_grandchildren() {
        let dir = std::env::temp_dir().join(format!("dw pty {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = "$p = Start-Process ping -ArgumentList '-n 60 127.0.0.1' -NoNewWindow \
                      -PassThru; Set-Content grandchild $p.Id; Write-Output ('rea' + 'dy'); Start-Sleep 60";
        let system = std::env::var("SystemRoot").unwrap();
        let program = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let args = ["-NoProfile".into(), "-Command".into(), script.to_string()];
        let env = crate::agent::env::system_env();
        let (send, seen) = std::sync::mpsc::channel();
        let send = Mutex::new(send);
        let sink: Sink = Arc::new(move |event| {
            if let Event::Output(bytes) = event {
                let _ = send.lock().unwrap().send(bytes.to_vec());
            }
        });
        let pty = Pty::spawn(
            Launch {
                program: &program,
                args: &args,
                env: &env,
                cwd: &dir,
                cols: 80,
                rows: 24,
            },
            sink,
        )
        .unwrap();
        let mut screen = Vec::new();
        let mut answered = false;
        let limit = Instant::now() + Duration::from_secs(30);
        while !String::from_utf8_lossy(&screen).contains("ready") {
            assert!(Instant::now() < limit, "{}", String::from_utf8_lossy(&screen));
            if let Ok(chunk) = seen.recv_timeout(Duration::from_millis(100)) {
                screen.extend(chunk);
            }
            if !answered && screen.windows(4).any(|w| w == b"\x1b[6n") {
                pty.write(b"\x1b[1;1R".to_vec());
                answered = true;
            }
        }
        let grandchild: u32 = std::fs::read_to_string(dir.join("grandchild"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let leader = pty.pid() as u32;
        assert!(proc::alive(grandchild) && proc::alive(leader));
        pty.resize(100, 30);
        pty.kill();
        while proc::alive(grandchild) || proc::alive(leader) || Arc::strong_count(&pty) > 1 {
            assert!(
                Instant::now() < limit,
                "left: {} {} {}",
                proc::alive(grandchild),
                proc::alive(leader),
                Arc::strong_count(&pty)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        while std::fs::remove_dir_all(&dir).is_err() {
            assert!(Instant::now() < limit, "folder in use");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
