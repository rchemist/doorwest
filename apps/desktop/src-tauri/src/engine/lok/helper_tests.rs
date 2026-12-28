//! 도우미 프로세스 시험: 틀·알림·죽음 알아채기(가짜 상대), 멈춤 알아채기(답을 멈춘 가짜 상대와
//! 소켓을 보지 않는 프로세스), 남은 도우미 치우기, 그리고 설치된 LibreOffice를 올린 도우미를
//! 세션 중에 죽이고 되살리기. 도우미 자리는 시험 바이너리 자신이다.

use std::io::BufReader;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

#[cfg(unix)]
use super::client::{clean_stale, HELPER_ARG};
use super::client::{Client, Connection, Launch, Notice};
use super::engine_tests::{engine_env, in_child, installed, long_text};
use super::office::{Office, TILE_PX};
use super::wire::{Frame, Input, Kind, Request, Stream};

const HELPER_APP: &str = "DW_LOK_HELPER_APP";
const HELPER_DATA: &str = "DW_LOK_HELPER_DATA";
const WAIT: Duration = Duration::from_secs(60);

/// 바로 끝나는 프로그램.
const QUITS: &str = if cfg!(windows) {
    r"C:\Windows\System32\hostname.exe"
} else {
    "/usr/bin/true"
};
/// 줄을 보지 않고 30초쯤 사는 프로그램과 그 인자.
const SLEEPS: (&str, &[&str]) = if cfg!(windows) {
    (r"C:\Windows\System32\PING.EXE", &["-n", "30", "127.0.0.1"])
} else {
    ("/bin/sleep", &["30"])
};

#[cfg(unix)]
fn alive(pid: i32) -> bool {
    // SAFETY: 신호 0은 있는지만 본다.
    unsafe { libc::kill(pid, 0) == 0 }
}
#[cfg(windows)]
fn alive(pid: i32) -> bool {
    crate::proc::alive(pid as u32)
}

/// 프로세스를 멈춰 세운다(살아 있지만 답하지 않게).
#[cfg(unix)]
fn freeze(pid: i32) {
    // SAFETY: 이 시험이 띄운 도우미다.
    unsafe { libc::kill(pid, libc::SIGSTOP) };
}
#[cfg(unix)]
fn kill(pid: i32) {
    // SAFETY: 이 시험이 띄운 도우미다.
    unsafe { libc::kill(pid, libc::SIGKILL) };
}
#[cfg(windows)]
fn freeze(pid: i32) {
    on_process(pid, |process| {
        #[link(name = "ntdll")]
        extern "system" {
            fn NtSuspendProcess(process: windows_sys::Win32::Foundation::HANDLE) -> i32;
        }
        // SAFETY: 이 시험이 띄운 도우미의 살아 있는 핸들이다.
        assert_eq!(unsafe { NtSuspendProcess(process) }, 0);
    });
}
#[cfg(windows)]
fn kill(pid: i32) {
    on_process(pid, |process| {
        // SAFETY: 위와 같다.
        let ended = unsafe { windows_sys::Win32::System::Threading::TerminateProcess(process, 9) };
        assert_ne!(ended, 0);
    });
}
#[cfg(windows)]
fn on_process(pid: i32, act: impl FnOnce(windows_sys::Win32::Foundation::HANDLE)) {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_ALL_ACCESS};
    // SAFETY: 성공한 호출이 준 핸들만 OwnedHandle에 넘긴다.
    let process = unsafe {
        let process = OpenProcess(PROCESS_ALL_ACCESS, 0, pid as u32);
        assert!(!process.is_null(), "{}", std::io::Error::last_os_error());
        OwnedHandle::from_raw_handle(process)
    };
    act(process.as_raw_handle());
}

fn temp(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("dw-helper-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn client(launch: Launch) -> (Client, mpsc::Receiver<Notice>) {
    let (sender, notices) = mpsc::channel();
    let client = Client::new(launch, move |notice| {
        let _ = sender.send(notice);
    });
    (client, notices)
}

/// 답을 기다리되, 끝나지 않으면 시험 스레드까지 멈추지 않게.
fn answered(pending: super::client::Pending) -> super::client::Answer {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(pending.blocking_wait());
    });
    receiver.recv_timeout(WAIT).expect("the request ends")
}

fn input() -> Request {
    Request::Input {
        key: 1,
        inputs: vec![Input::Key { char: 97, code: 0 }],
    }
}

fn nothing(program: &str) -> Launch {
    Launch {
        program: program.into(),
        args: Vec::new(),
        envs: Vec::new(),
        // 프로세스를 띄우는 시험만 이 폴더가 생기고, 그 시험이 지운다.
        pid_dir: std::env::temp_dir().join(format!("dw-helper-none-{}", std::process::id())),
    }
}

/// 문서 알림은 건너뛰고 죽음 소식까지.
fn stopped(notices: &mpsc::Receiver<Notice>) -> u64 {
    loop {
        match notices.recv_timeout(WAIT).expect("stopped notice") {
            Notice::Stopped { below } => return below,
            Notice::Doc(_) => {}
        }
    }
}

#[test]
fn replies_match_ids_events_carry_public_keys_and_a_closed_socket_is_a_crash() {
    let (client, notices) = client(nothing(""));
    let (mine, theirs) = Stream::pair().unwrap();
    let peer = std::thread::spawn(move || {
        let mut input = BufReader::new(theirs.try_clone().unwrap());
        let mut out = theirs;
        let first = Frame::read(&mut input).unwrap();
        let second = Frame::read(&mut input).unwrap();
        // 입력은 답을 기다리지 않지만 기한을 세려고 줄에 번호으로 선다.
        let posted = Frame::read(&mut input).unwrap();
        assert!(posted.id > 0, "an input stands in line like any request");
        assert!(matches!(
            serde_json::from_slice::<Request>(&posted.json).unwrap(),
            Request::Input { key: 1, .. }
        ));
        let event = json!({"key": 1, "kind": "size"});
        Frame::new(Kind::Event, 0, &event, Vec::new())
            .write(&mut out)
            .unwrap();
        // 답은 거꾸로.
        Frame::new(Kind::Error, second.id, &"load_failed", Vec::new())
            .write(&mut out)
            .unwrap();
        Frame::new(Kind::Ok, first.id, &json!({"n": 1}), vec![0, 255, 7])
            .write(&mut out)
            .unwrap();
        // 셋째 요청은 답 없이 끊는다.
        Frame::read(&mut input).unwrap();
    });
    let connection = client.adopt(mine, |_| WAIT);
    let tile = connection.request(&Request::Info { key: 1 }, Vec::new());
    let other = connection.request(&Request::Info { key: 2 }, Vec::new());
    connection
        .post(&Request::Input {
            key: 1,
            inputs: vec![Input::Key { char: 97, code: 0 }],
        })
        .unwrap();
    assert_eq!(tile.blocking_wait(), Ok((json!({"n": 1}), vec![0, 255, 7])));
    assert_eq!(other.blocking_wait(), Err("load_failed".into()));
    let lost = connection.request(&Request::Info { key: 1 }, Vec::new());
    assert_eq!(lost.blocking_wait(), Err("engine_crashed".into()));
    peer.join().unwrap();

    let Notice::Doc(event) = notices.recv_timeout(WAIT).unwrap() else {
        panic!("document event first");
    };
    assert_eq!(
        event,
        json!({"key": connection.public_key(1), "kind": "size"})
    );
    let below = stopped(&notices);
    assert!(connection.public_key(1) < below);
    let dead = client.document(connection.public_key(1));
    assert_eq!(dead.err().map(|e| e.0), Some("engine_crashed"));
    let late = connection.request(&Request::Info { key: 1 }, Vec::new());
    assert_eq!(late.blocking_wait(), Err("engine_crashed".into()));

    // 새 세대의 번호는 죽은 문서의 번호와 겹치지 않는다.
    let (mine, _theirs) = Stream::pair().unwrap();
    let next = client.adopt(mine, |_| WAIT);
    assert!(next.public_key(1) > below);
    let old = client.document(connection.public_key(1));
    assert_eq!(old.err().map(|e| e.0), Some("engine_crashed"));
    client.shutdown();
}

#[test]
fn a_helper_that_exits_at_once_fails_its_requests() {
    let (client, notices) = client(nothing(QUITS));
    let connection = client.connect().unwrap();
    let blank = Request::Blank {
        format: "docx".into(),
    };
    let answer = connection.request(&blank, Vec::new());
    assert_eq!(answer.blocking_wait(), Err("engine_crashed".into()));
    stopped(&notices);
    let _ = std::fs::remove_dir_all(nothing("").pid_dir);
}

/// 살아 있지만 답하지 않는 도우미(멈춤)는 기한이 지나면 끝난다 — 죽은 것과 같은 길이다.
/// 답을 기다리는 요청과 기다리지 않는 입력 둘 다에서 그렇다.
#[test]
fn a_helper_that_stops_answering_is_hung_after_the_deadline() {
    const LIMIT: Duration = Duration::from_millis(200);
    let (client, notices) = client(nothing(""));
    let (mine, theirs) = Stream::pair().unwrap();
    let peer = std::thread::spawn(move || {
        // 첫 요청에는 답하고, 그 뒤는 받기만 한다.
        let mut input = BufReader::new(theirs.try_clone().unwrap());
        let mut out = theirs;
        let first = Frame::read(&mut input).unwrap();
        Frame::new(Kind::Ok, first.id, &json!({ "n": 1 }), Vec::new())
            .write(&mut out)
            .unwrap();
        let mut silent = Vec::new();
        while let Ok(frame) = Frame::read(&mut input) {
            silent.push(frame.id);
        }
        silent
    });
    let connection = client.adopt(mine, |_| LIMIT);
    let info = Request::Info { key: 1 };
    assert_eq!(
        connection.request(&info, Vec::new()).blocking_wait(),
        Ok((json!({ "n": 1 }), Vec::new()))
    );
    let started = Instant::now();
    assert_eq!(
        answered(connection.request(&info, Vec::new())),
        Err("engine_crashed".into())
    );
    assert!(started.elapsed() >= LIMIT, "the deadline passes first");
    // 죽은 것과 같은 길: 문서는 사라졌고 끝난 도우미에게는 아무것도 보내지 않는다.
    assert_eq!(
        client.document(connection.public_key(1)).err().map(|e| e.0),
        Some("engine_crashed")
    );
    assert_eq!(
        connection.post(&input()).err().map(|e| e.0),
        Some("engine_crashed")
    );
    let below = stopped(&notices);
    assert!(connection.public_key(1) < below);
    assert_eq!(peer.join().unwrap(), [2], "the request that got no answer");

    // 입력(답을 기다리지 않는 요청)에 답이 없어도 같다.
    let (mine, theirs) = Stream::pair().unwrap();
    let peer = std::thread::spawn(move || {
        let mut input = BufReader::new(theirs.try_clone().unwrap());
        assert!(Frame::read(&mut input).unwrap().id > 0);
    });
    let connection = client.adopt(mine, |_| LIMIT);
    assert_eq!(connection.post(&input()).map(|_| ()), Ok(()));
    assert!(stopped(&notices) > below);
    peer.join().unwrap();
    assert_eq!(
        client.document(connection.public_key(1)).err().map(|e| e.0),
        Some("engine_crashed")
    );

    // 멈춘 뒤에도 새 도우미를 띄울 수 있다.
    let (mine, _theirs) = Stream::pair().unwrap();
    let next = client.adopt(mine, |_| LIMIT);
    assert!(next.public_key(1) > below);
    client.shutdown();
}

/// 도우미는 요청을 차례로 하나씩 처리한다. 앞 요청 뒤에서 줄 선 시간은 그 요청의 기한에
/// 들어가지 않는다 — 아니면 큰 문서를 여는 동안 뒤에 온 입력이 모두 멈춤이 된다.
#[test]
fn time_waiting_behind_another_request_is_not_counted() {
    // 둘째 요청의 상한은 보낸 때가 아니라 첫째가 끝난 때부터 센다.
    const QUICK: Duration = Duration::from_millis(700);
    const SLOW: Duration = Duration::from_secs(5);
    let limits = |request: &Request| match request {
        Request::Info { key: 1 } => SLOW,
        _ => QUICK,
    };
    let (client, notices) = client(nothing(""));
    let (mine, theirs) = Stream::pair().unwrap();
    let (hold, held) = mpsc::channel::<()>();
    let peer = std::thread::spawn(move || {
        let mut input = BufReader::new(theirs.try_clone().unwrap());
        let mut out = theirs;
        let first = Frame::read(&mut input).unwrap();
        let second = Frame::read(&mut input).unwrap();
        // 첫째는 둘째의 상한보다 오래 걸린다.
        std::thread::sleep(QUICK + Duration::from_millis(300));
        for id in [second.id, first.id] {
            Frame::new(Kind::Ok, id, &json!({ "n": id }), Vec::new())
                .write(&mut out)
                .unwrap();
        }
        // 시험이 다 볼 때까지 소켓을 열어 둔다.
        let _ = held.recv();
    });
    let connection = client.adopt(mine, limits);
    let slow = connection.request(&Request::Info { key: 1 }, Vec::new());
    let quick = connection.request(&Request::Info { key: 2 }, Vec::new());
    assert_eq!(quick.blocking_wait(), Ok((json!({ "n": 2 }), Vec::new())));
    assert_eq!(slow.blocking_wait(), Ok((json!({ "n": 1 }), Vec::new())));
    assert!(
        notices.try_recv().is_err(),
        "a slow helper is not a hung one"
    );
    drop(hold);
    peer.join().unwrap();
    client.shutdown();
}

/// 첫 요청은 엔진을 올리는 시간을 더 받는다. 그 뒤 요청은 제 기한만 받는다.
#[test]
fn only_the_first_request_waits_for_the_engine_to_start() {
    const LIMIT: Duration = Duration::from_millis(200);
    let (client, notices) = client(nothing(""));
    let (mine, theirs) = Stream::pair().unwrap();
    let peer = std::thread::spawn(move || {
        let mut input = BufReader::new(theirs.try_clone().unwrap());
        let mut out = theirs;
        let first = Frame::read(&mut input).unwrap();
        // 엔진 준비가 요청의 상한보다 오래 걸린다.
        std::thread::sleep(LIMIT * 3);
        Frame::new(Kind::Ok, first.id, &json!({ "n": 1 }), Vec::new())
            .write(&mut out)
            .unwrap();
        while Frame::read(&mut input).is_ok() {}
    });
    let connection = client.adopt_cold(mine, |_| LIMIT, WAIT);
    let info = Request::Info { key: 1 };
    assert_eq!(
        answered(connection.request(&info, Vec::new())),
        Ok((json!({ "n": 1 }), Vec::new()))
    );
    let started = Instant::now();
    assert_eq!(
        answered(connection.request(&info, Vec::new())),
        Err("engine_crashed".into())
    );
    assert!(started.elapsed() < WAIT, "no extra time after the first");
    stopped(&notices);
    peer.join().unwrap();
    client.shutdown();
}

/// 소켓을 아예 보지 않는 진짜 프로세스도 기한이 지나면 끝낸다.
#[test]
fn a_hung_helper_process_is_killed() {
    const LIMIT: Duration = Duration::from_millis(300);
    let dir = temp("hang");
    let launch = Launch {
        program: SLEEPS.0.into(),
        args: SLEEPS.1.iter().map(Into::into).collect(),
        envs: Vec::new(),
        pid_dir: dir.clone(),
    };
    let (sender, notices) = mpsc::channel();
    let client = Client::new(launch, move |notice| {
        let _ = sender.send(notice);
    })
    .with_limits(|_| LIMIT);
    let connection = client.connect().unwrap();
    let pid = client.helper_pid().unwrap();
    let blank = Request::Blank {
        format: "docx".into(),
    };
    assert_eq!(
        answered(connection.request(&blank, Vec::new())),
        Err("engine_crashed".into())
    );
    stopped(&notices);
    let deadline = Instant::now() + WAIT;
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(pid), "the hung helper is killed");
    client.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Windows의 도우미는 Job Object로 앱과 함께 끝나 치울 것이 남지 않는다(proc.rs).
#[cfg(unix)]
#[test]
fn only_orphaned_helpers_are_cleaned() {
    let dir = temp("stale");
    // 자식을 더 띄우지 않고 기다리는 프로세스에 도우미 인자만 붙인다.
    const SLEEP: &str = "sleep 30";
    // 주인(이 시험)이 있는 도우미.
    let mut owned = Command::new("/usr/bin/perl")
        .args(["-e", SLEEP, "--", HELPER_ARG])
        .spawn()
        .unwrap();
    // 주인이 먼저 끝난 도우미.
    let script = format!("/usr/bin/perl -e '{SLEEP}' -- {HELPER_ARG} >/dev/null 2>&1 & echo $!");
    let output = Command::new("/bin/sh")
        .args(["-c", &script])
        .output()
        .unwrap();
    let orphan: i32 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap();
    for pid in [owned.id() as i32, orphan, i32::MAX - 1] {
        std::fs::write(dir.join(pid.to_string()), b"").unwrap();
    }
    std::thread::sleep(Duration::from_millis(200));
    clean_stale(&dir);
    let deadline = Instant::now() + WAIT;
    while alive(orphan) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(orphan), "orphan killed");
    assert!(
        owned.try_wait().unwrap().is_none(),
        "owned helper left alone"
    );
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, [owned.id().to_string()]);
    owned.kill().unwrap();
    owned.wait().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 아래 시험들이 띄우는 도우미 자리. 환경 변수가 없으면(평소 실행) 아무것도 하지 않는다.
#[test]
fn helper_process() {
    let (Some(app), Some(data)) = (std::env::var_os(HELPER_APP), std::env::var_os(HELPER_DATA))
    else {
        return;
    };
    super::run_helper(app.into(), data.into());
}

fn real(app: &Path, root: &Path) -> Launch {
    let text = |path: &Path| path.to_str().unwrap().to_owned();
    Launch {
        program: std::env::current_exe().unwrap(),
        args: [
            "engine::lok::helper_tests::helper_process",
            "--exact",
            "--nocapture",
        ]
        .map(Into::into)
        .to_vec(),
        envs: [
            (HELPER_APP.into(), text(app)),
            (HELPER_DATA.into(), text(root)),
        ]
        .into_iter()
        .chain(engine_env(root, app))
        .collect(),
        pid_dir: root.join("pids"),
    }
}

fn ask(connection: &Connection, request: Request, data: Vec<u8>) -> (Value, Vec<u8>) {
    connection
        .request(&request, data)
        .blocking_wait()
        .expect("answer")
}

fn open(connection: &Connection, bytes: &[u8], name: &str) -> u64 {
    let request = Request::Open { name: name.into() };
    ask(connection, request, bytes.to_vec()).0["key"]
        .as_u64()
        .unwrap()
}

fn export(connection: &Connection, key: u64, format: &str) -> Vec<u8> {
    let format = format.into();
    ask(connection, Request::Export { key, format }, Vec::new()).1
}

fn type_text(connection: &Connection, key: u64, text: &str) {
    let text = |end| Input::Text {
        end,
        text: text.into(),
    };
    connection
        .post(&Request::Input {
            key,
            inputs: vec![text(false), text(true)],
        })
        .unwrap();
}

/// 저장한 뒤 더 고치고 도우미를 `kill -9` 한다. 저장한 것은 되살아나고 그 뒤 것은 없다.
#[test]
fn a_killed_helper_recovers_from_the_last_saved_bytes() {
    let Some(app) = installed() else { return };
    let root = temp("kill");
    // 지난 실행이 지우지 못하고 남긴 작업 사본은 다음에 켤 때 치운다.
    let leftover = root.join("office-work").join("1");
    std::fs::create_dir_all(leftover.join("2")).unwrap();
    std::fs::write(leftover.join("2").join("남은 문서.docx"), b"PK").unwrap();
    let (client, notices) = client(real(&app, &root));

    let connection = client.connect().unwrap();
    let blank = Request::Blank {
        format: "docx".into(),
    };
    let (_, blank) = ask(&connection, blank, Vec::new());
    assert!(!leftover.exists(), "work left by an earlier run is removed");
    let key = open(&connection, &blank, "새 문서.docx");
    type_text(&connection, key, "저장한 글");
    let saved = export(&connection, key, "docx");
    assert_eq!(&saved[..2], b"PK");
    type_text(&connection, key, "잃을 글");
    let shown = String::from_utf8(export(&connection, key, "fodt")).unwrap();
    assert!(shown.contains("저장한 글") && shown.contains("잃을 글"));
    let public = connection.public_key(key);
    assert!(
        std::iter::from_fn(|| notices.try_recv().ok())
            .any(|n| matches!(n, Notice::Doc(e) if e["key"] == public)),
        "document events arrive"
    );

    // 멈춘 도우미에 보낸 요청은 죽는 순간 답을 잃는다.
    let pid = client.helper_pid().unwrap();
    freeze(pid);
    let in_flight = connection.request(&Request::Info { key }, Vec::new());
    kill(pid);
    assert_eq!(in_flight.blocking_wait(), Err("engine_crashed".into()));
    let below = stopped(&notices);
    assert!(public < below);
    assert_eq!(
        client.document(public).err().map(|e| e.0),
        Some("engine_crashed")
    );

    let connection = client.connect().unwrap();
    assert_ne!(client.helper_pid().unwrap(), pid);
    let key = open(&connection, &saved, "새 문서.docx");
    assert!(connection.public_key(key) > below);
    let shown = String::from_utf8(export(&connection, key, "fodt")).unwrap();
    assert!(shown.contains("저장한 글"), "last saved text is back");
    assert!(!shown.contains("잃을 글"), "unsaved text is gone");
    type_text(&connection, key, "다시 고침");
    let shown = String::from_utf8(export(&connection, key, "fodt")).unwrap();
    let body = shown.find("<office:body").map_or("", |at| &shown[at..]);
    assert!(shown.contains("다시 고침"), "typed after recovery: {body}");

    let pid = client.helper_pid().unwrap();
    client.shutdown();
    let deadline = Instant::now() + WAIT;
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(pid), "helper ends with the app");
    let _ = std::fs::remove_dir_all(&root);
}

/// 엔진의 주 루프가 밀려 있을 때 친 글도 바로 이은 저장에 들어간다. 고치기 전에는 "할 일 없음"
/// 알림이 마지막 글보다 먼저 와서 거의 늘 빠졌다(apartment.rs). 도우미를 되살린 뒤에도 같다.
#[cfg(windows)]
#[test]
fn text_typed_while_the_engine_is_behind_is_saved() {
    let Some(app) = installed() else { return };
    let root = temp("behind");
    let (client, notices) = client(real(&app, &root));
    let connection = client.connect().unwrap();
    let blank = Request::Blank {
        format: "docx".into(),
    };
    let (_, blank) = ask(&connection, blank, Vec::new());
    let mut lost = Vec::new();
    for round in 0..10 {
        if round == 5 {
            kill(client.helper_pid().unwrap());
            stopped(&notices);
        }
        let connection = client.connect().unwrap();
        let key = open(&connection, &blank, "새 문서.docx");
        for n in 0..5 {
            type_text(&connection, key, &format!("앞{n} "));
        }
        delay_main_loop(client.helper_pid().unwrap());
        type_text(&connection, key, "마지막 글");
        let saved = export(&connection, key, "docx");
        let again = open(&connection, &saved, "다시.docx");
        let shown = String::from_utf8(export(&connection, again, "fodt")).unwrap();
        if !shown.contains("마지막 글") {
            lost.push(round);
        }
        for key in [again, key] {
            ask(&connection, Request::Close { key }, Vec::new());
        }
    }
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        lost.is_empty(),
        "the last text is missing in rounds {lost:?}"
    );
}

/// 도우미의 주 스레드 큐에 아무 일도 하지 않는 메시지를 쌓는다.
#[cfg(windows)]
fn delay_main_loop(pid: i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, PostMessageW, HWND_MESSAGE, WM_NULL,
    };
    let class: Vec<u16> = "SALCOMWND\0".encode_utf16().collect();
    // SAFETY: 이 시험이 띄운 도우미의 창에 무시되는 메시지만 보낸다.
    unsafe {
        for parent in [std::ptr::null_mut(), HWND_MESSAGE] {
            let mut window = std::ptr::null_mut();
            loop {
                window = FindWindowExW(parent, window, class.as_ptr(), std::ptr::null());
                if window.is_null() {
                    break;
                }
                let mut process = 0;
                GetWindowThreadProcessId(window, &mut process);
                if process == pid as u32 {
                    for _ in 0..500 {
                        assert_ne!(PostMessageW(window, WM_NULL, 0, 0), 0);
                    }
                    return;
                }
            }
        }
    }
    panic!("the helper has no main window");
}

/// 시트는 그려지거나, 그리지 못하는 엔진이면 열리지 않는다. 검은 시트를 보이지 않는다.
#[cfg(windows)]
#[test]
fn sheets_are_painted_or_refused() {
    let Some(app) = installed() else { return };
    let root = temp("sheets");
    let (client, _notices) = client(real(&app, &root));
    let connection = client.connect().unwrap();
    let blank = Request::Blank {
        format: "xlsx".into(),
    };
    let (_, blank) = ask(&connection, blank, Vec::new());
    let request = Request::Open {
        name: "표.xlsx".into(),
    };
    match connection.request(&request, blank).blocking_wait() {
        Err(code) => {
            println!("sheets refused");
            assert_eq!(code, "sheets_unsupported");
        }
        Ok((opened, _)) => {
            println!("sheets painted");
            let tile = Request::Tile {
                key: opened["key"].as_u64().unwrap(),
                part: 0,
                x: 0,
                y: 0,
                twips: 3840,
            };
            let (_, pixels) = ask(&connection, tile, Vec::new());
            let white = pixels.chunks_exact(4).filter(|px| px[..3] == [255; 3]);
            assert!(white.count() > pixels.len() / 8, "cells are white");
        }
    }
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
}

/// 왼쪽 위를 검게 채운 시트도 그릴 수 있는 엔진에서는 열린다. 첫 타일만 보고 거부하지 않는다.
/// 그리지 못하는 엔진이면 이 문서도 거부된다(xlsx를 만들 수 없어 원본 fods로 본다).
#[cfg(windows)]
#[test]
fn a_black_filled_sheet_opens() {
    let Some(app) = installed() else { return };
    let root = temp("black");
    let (client, _notices) = client(real(&app, &root));
    let connection = client.connect().unwrap();
    let fods = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document "#,
        r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
        r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
        r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" "#,
        r#"xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" "#,
        r#"office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">"#,
        r##"<office:automatic-styles><style:style style:name="b" style:family="table-cell">"##,
        r##"<style:table-cell-properties fo:background-color="#000000"/></style:style>"##,
        r#"</office:automatic-styles><office:body><office:spreadsheet><table:table table:name="검정">"#,
        r#"<table:table-row table:number-rows-repeated="100"><table:table-cell table:style-name="b" "#,
        r#"table:number-columns-repeated="30"/></table:table-row></table:table>"#,
        r#"</office:spreadsheet></office:body></office:document>"#
    );
    let request = |name: &str| Request::Open { name: name.into() };
    let black = |key| {
        let tile = Request::Tile {
            key,
            part: 0,
            x: 0,
            y: 0,
            twips: 3840,
        };
        let (_, pixels) = ask(&connection, tile, Vec::new());
        pixels.chunks_exact(4).all(|px| px[..3] == [0; 3])
    };
    match connection
        .request(&request("검정.fods"), fods.into())
        .blocking_wait()
    {
        Err(code) => {
            println!("sheets refused");
            assert_eq!(code, "sheets_unsupported");
        }
        Ok((opened, _)) => {
            let source = opened["key"].as_u64().unwrap();
            let xlsx = export(&connection, source, "xlsx");
            // 두 번째는 기억한 답을 쓴다.
            for name in ["검정.xlsx", "검정2.xlsx"] {
                let key = open(&connection, &xlsx, name);
                assert!(black(key), "the probe leaves the document alone");
            }
            assert!(black(source));
        }
    }
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
}

/// 멈춘(살아 있지만 답하지 않는) 도우미: 기한이 지나면 죽은 것으로 보고 끝낸다.
#[test]
fn a_stopped_helper_is_killed_after_the_deadline() {
    let Some(app) = installed() else { return };
    let root = temp("stopped");
    let (client, notices) = client(real(&app, &root));
    // 여는·저장하는 상한은 그대로 두고(엔진 올리기가 부하 아래 수 초) 나머지만 5초로.
    let client = client.with_limits(|request: &Request| match request {
        Request::Open { .. } | Request::Blank { .. } => request.limit(),
        _ => Duration::from_secs(5),
    });
    let connection = client.connect().unwrap();
    let key = open(&connection, &long_text(3), "long.fodt");
    let public = connection.public_key(key);
    let pid = client.helper_pid().unwrap();
    freeze(pid);
    let started = Instant::now();
    assert_eq!(
        answered(connection.request(&Request::Info { key }, Vec::new())),
        Err("engine_crashed".into())
    );
    assert!(
        started.elapsed() >= Duration::from_secs(5),
        "the deadline passes first"
    );
    assert!(public < stopped(&notices));
    // 다음 도우미는 바로 돈다.
    let connection = client.connect().unwrap();
    assert_ne!(client.helper_pid().unwrap(), pid);
    let key = open(&connection, &long_text(3), "long.fodt");
    assert!(connection.public_key(key) > public);
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
}

// ── 재기: `cargo test lok_latency -- --ignored --nocapture` ─────────
const TWIPS: i32 = 3840;
const PAGES: usize = 100;
/// 화면 하나를 덮는 타일(가로 5 × 세로 6).
const SCREEN: (i32, i32) = (5, 6);
const SCREENS: i32 = 30;

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// 첫 타일과, 아래로 넘기며 화면마다 타일을 다시 그리는 시간의 가운데값.
fn measure(label: &str, mut tile: impl FnMut(i32, i32) -> usize) {
    let t0 = Instant::now();
    assert_eq!(tile(0, 0), TILE_PX * TILE_PX * 4);
    let first = t0.elapsed().as_secs_f64() * 1000.0;
    let mut screens = Vec::new();
    for screen in 0..SCREENS {
        let t0 = Instant::now();
        for row in 0..SCREEN.1 {
            for column in 0..SCREEN.0 {
                tile(column * TWIPS, (screen * SCREEN.1 + row) * TWIPS);
            }
        }
        screens.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    println!(
        "lok latency {label} first_tile_ms={first:.1} screen_ms_median={:.1}",
        median(screens)
    );
}

fn measure_in_process(app: &Path, root: &Path) {
    let mut office =
        Office::init(app, &root.join("profile"), &root.join("work"), |_, _| {}).expect("init");
    let (key, _) = office.open(&long_text(PAGES), "long.fodt").expect("open");
    office.set_view(key, TWIPS, [0, 0, 20000, 15000]).unwrap();
    measure("in_process", |x, y| {
        office.paint(key, 0, x, y, TWIPS).unwrap().len()
    });
}

#[test]
#[ignore = "timing"]
fn lok_latency_in_process() {
    in_child("helper_tests::lok_latency_in_process", measure_in_process);
}

#[test]
#[ignore = "timing"]
fn lok_latency_helper() {
    let Some(app) = installed() else { return };
    let root = temp("latency");
    let (client, _notices) = client(real(&app, &root));
    let connection = client.connect().unwrap();
    let key = open(&connection, &long_text(PAGES), "long.fodt");
    let view = Request::SetView {
        key,
        tile_twips: TWIPS,
        visible: [0, 0, 20000, 15000],
    };
    ask(&connection, view, Vec::new());
    measure("helper", |x, y| {
        let request = Request::Tile {
            key,
            part: 0,
            x,
            y,
            twips: TWIPS,
        };
        ask(&connection, request, Vec::new()).1.len()
    });
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn warm_failure_is_quiet_and_open_reconnects() {
    let Some(app) = installed() else { return };
    for hang in [false, true] {
        let root = temp(if hang { "warm-hang" } else { "warm-crash" });
        let (client, notices) = client(real(&app, &root));
        let (mine, mut peer) = Stream::pair().unwrap();
        let connection = client.adopt(mine, |_| Duration::from_millis(200));
        let reader = std::thread::spawn(move || {
            Frame::read(&mut peer).unwrap();
            if hang {
                assert!(Frame::read(&mut peer).is_err());
            }
        });
        assert!(tauri::async_runtime::block_on(connection.warm(vec!["docx".into()])).is_err());
        reader.join().unwrap();
        let fresh = client.connect().unwrap();
        assert_ne!(fresh.public_key(1), connection.public_key(1));
        open(&fresh, &long_text(1), "test.fodt");
        assert!(!notices.try_iter().any(|n| matches!(n, Notice::Stopped { .. })));
        client.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn first_open_with_and_without_warm() {
    let Some(app) = installed() else { return };
    let root = temp("first-open");
    let (maker, _) = client(real(&app, &root));
    let source = maker.connect().unwrap();
    let formats = ["docx", "xlsx", "pptx"];
    let fixtures = formats.map(|format| {
        ask(&source, Request::Blank { format: format.into() }, Vec::new()).1
    });
    maker.shutdown();
    for (format, bytes) in formats.into_iter().zip(fixtures) {
        for warm in [false, true] {
            let dir = root.join(format!("{format}-{warm}"));
            std::fs::create_dir_all(&dir).unwrap();
            let (client, notices) = client(real(&app, &dir));
            let start = Instant::now();
            let connection = client.connect().unwrap();
            if warm {
                let modules = formats.map(String::from).to_vec();
                tauri::async_runtime::block_on(connection.warm(modules.clone())).unwrap();
                tauri::async_runtime::block_on(connection.warm(modules)).unwrap();
            } else {
                ask(&connection, Request::Warm, Vec::new());
            }
            let init = start.elapsed().as_millis();
            assert!(notices.try_recv().is_err());
            #[cfg(target_os = "macos")]
            if warm {
                let rss = Command::new("/bin/ps")
                    .args(["-o", "rss=", "-p", &client.helper_pid().unwrap().to_string()])
                    .output().unwrap();
                println!("{format} idle rss KiB={}", String::from_utf8_lossy(&rss.stdout).trim());
            }
            let start = Instant::now();
            let key = open(&connection, &bytes, &format!("fixture.{format}"));
            println!("{format} warm={warm} init_or_warm_ms={init} first_open_ms={}", start.elapsed().as_millis());
            ask(&connection, Request::Close { key }, Vec::new());
            client.shutdown();
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn warm_yields_to_open_and_runs_once() {
    let (client, _) = client(nothing(""));
    let (mine, mut peer) = Stream::pair().unwrap();
    let connection = client.adopt(mine, |_| WAIT);
    let first = connection.clone();
    let worker = std::thread::spawn(move || {
        let warm = Frame::read(&mut peer).unwrap();
        assert!(matches!(serde_json::from_slice(&warm.json), Ok(Request::Warm)));
        let pending = first.request(&Request::Open { name: "a.docx".into() }, Vec::new());
        for id in [warm.id, Frame::read(&mut peer).unwrap().id] {
            Frame::new(Kind::Ok, id, &Value::Null, Vec::new())
                .write(&mut peer)
                .unwrap();
        }
        pending.blocking_wait().unwrap();
        let last = Frame::read(&mut peer).unwrap();
        assert!(matches!(serde_json::from_slice(&last.json), Ok(Request::Info { .. })));
        Frame::new(Kind::Ok, last.id, &Value::Null, Vec::new()).write(&mut peer).unwrap();
    });
    let formats = vec!["docx".into()];
    connection.warm(formats.clone()).await.unwrap();
    connection.warm(formats).await.unwrap();
    connection.request(&Request::Info { key: 1 }, Vec::new()).wait().await.unwrap();
    worker.join().unwrap();
}
