//! 엔진 도우미 프로세스. LibreOfficeKit은 여기에만 올라온다 — 엔진이 죽어도 앱(HWP 탭)은 산다.
//! 표준 입력으로 받은 소켓에서 요청을 읽고 엔진 스레드 하나가 차례로 처리한다.

use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::{json, Value};

use super::agent;
use super::office::{DocEvent, LokError, LokResult, Office};
use super::wire::{self, Frame, Input, Kind, Request, Stream};

/// 엔진이 쓰는 자리.
pub struct Paths {
    /// LibreOffice.app
    pub app: PathBuf,
    /// 작업대 자료 폴더(`<app_data>/desktop`).
    pub data: PathBuf,
}

type Writer = Arc<Mutex<Stream>>;
/// 답의 JSON과 바이너리.
type Answer = Result<(Value, Vec<u8>), String>;

fn send(writer: &Writer, frame: Frame) {
    let mut stream = writer.lock().unwrap_or_else(|e| e.into_inner());
    if frame.write(&mut *stream).is_err() {
        // 앱이 없어졌다.
        exit(0);
    }
}

/// LibreOffice의 스레드가 돈 채 C++ 정적 객체가 지워지면 죽으므로 정리를 건너뛴다.
pub(super) fn exit(code: u8) -> ! {
    // SAFETY: 프로세스를 끝낼 뿐이다.
    #[cfg(unix)]
    unsafe {
        libc::_exit(code.into())
    }
    // SAFETY: 위와 같다. process::exit는 DLL 정리를 돌리므로 쓰지 않는다.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code.into());
        std::process::abort()
    }
}

#[cfg(windows)]
fn take_socket() -> std::io::Result<Stream> {
    Stream::take()
}

/// 앱이 표준 입력 자리에 준 소켓을 가져온다. LibreOffice가 띄우는 자식이 물려받지 않게
/// 옮기고 표준 입력은 비운다.
#[cfg(unix)]
fn take_socket() -> std::io::Result<Stream> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // SAFETY: 0번은 앱이 넘긴 소켓이고, 복제본의 주인은 돌려주는 UnixStream 하나다.
    unsafe {
        let fd = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let null = std::fs::File::open("/dev/null")?;
        libc::dup2(null.as_raw_fd(), 0);
        Ok(Stream::from_raw_fd(fd))
    }
}

/// 앱이 소켓을 닫을 때까지 돈다. 돌아오지 않는다.
pub fn run(paths: Paths) -> ! {
    let socket = match take_socket() {
        Ok(socket) => socket,
        Err(e) => {
            crate::log_dw(&format!("office helper has no socket: {e}"));
            std::process::exit(2);
        }
    };
    wire::widen_buffers(&socket);
    let Ok(reader) = socket.try_clone() else {
        std::process::exit(2);
    };
    let writer: Writer = Arc::new(Mutex::new(socket));
    let (jobs, queue) = mpsc::channel::<(u64, Request, Vec<u8>)>();
    let engine = std::thread::Builder::new()
        .name("lok-engine".into())
        // 문서 배치의 깊은 재귀에 대비해 메인 스레드보다 넉넉히 잡는다.
        .stack_size(32 << 20)
        .spawn(move || {
            // 사용자가 기다리는 일이다. 낮은 우선순위로 밀리지 않게 한다.
            // SAFETY: 지금 스레드의 QoS만 바꾼다.
            #[cfg(target_os = "macos")]
            unsafe {
                libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
            }
            let mut office = None;
            // 입력처럼 답을 기다리지 않는 요청도 짧은 답을 준다 — 앱은 그 답으로 기한을 센다.
            for (id, request, data) in queue {
                let answer = handle(&mut office, &paths, &writer, request, data);
                let frame = match answer {
                    Ok((value, data)) => Frame::new(Kind::Ok, id, &value, data),
                    Err(e) => Frame::new(Kind::Error, id, &e, Vec::new()),
                };
                send(&writer, frame);
            }
        });
    if engine.is_err() {
        std::process::exit(2);
    }
    // 읽기는 엔진과 따로 — 엔진이 오래 걸려도 앱이 막히지 않고, 앱이 사라지면 바로 끝난다.
    let mut reader = BufReader::new(reader);
    while let Ok(frame) = Frame::read(&mut reader) {
        match serde_json::from_slice::<Request>(&frame.json) {
            Ok(request) if frame.kind == Kind::Request => {
                if jobs.send((frame.id, request, frame.data)).is_err() {
                    break;
                }
            }
            _ => break,
        }
    }
    exit(0)
}

#[derive(Serialize)]
struct DocEventPayload {
    key: u64,
    #[serde(flatten)]
    event: DocEvent,
}

fn start(paths: &Paths, writer: &Writer) -> LokResult<Office> {
    let t0 = Instant::now();
    let writer = writer.clone();
    let office = Office::init(
        &paths.app,
        &paths.data.join("lo-profile"),
        &paths.data.join("office-work"),
        move |key, event| {
            send(
                &writer,
                Frame::new(Kind::Event, 0, &DocEventPayload { key, event }, Vec::new()),
            );
        },
    )?;
    crate::log_dw(&format!("office init ms={}", t0.elapsed().as_millis()));
    Ok(office)
}

/// 첫 문서를 여는 일이면 엔진을 올린다.
fn started<'a>(
    slot: &'a mut Option<Office>,
    paths: &Paths,
    writer: &Writer,
) -> LokResult<&'a mut Office> {
    if slot.is_none() {
        *slot = Some(start(paths, writer)?);
    }
    slot.as_mut().ok_or(LokError("engine_load"))
}

fn json_only(value: impl Serialize) -> Answer {
    Ok((
        serde_json::to_value(value).map_err(|e| e.to_string())?,
        Vec::new(),
    ))
}

fn handle(
    slot: &mut Option<Office>,
    paths: &Paths,
    writer: &Writer,
    request: Request,
    data: Vec<u8>,
) -> Answer {
    let fail = |e: LokError| e.to_string();
    let office = match &request {
        Request::Warm | Request::Open { .. } | Request::Blank { .. } => started(slot, paths, writer),
        _ => slot.as_mut().ok_or(LokError("closed")),
    }
    .map_err(fail)?;
    match request {
        Request::Warm => json_only(()),
        Request::Open { name } => {
            let t0 = Instant::now();
            let (key, info) = office.open(&data, &name).map_err(fail)?;
            crate::log_dw(&format!(
                "office open ms={} bytes={} type={} parts={}",
                t0.elapsed().as_millis(),
                data.len(),
                info.doc_type,
                info.parts
            ));
            // 그리지 못하는 엔진이면 검은 시트를 보이는 대신 열지 않는다.
            #[cfg(windows)]
            if info.doc_type == "sheet" {
                let paints = office.paints_sheets(key);
                if paints != Ok(true) {
                    office.close(key);
                    paints.map_err(fail)?;
                    return Err("sheets_unsupported".into());
                }
            }
            json_only(json!({ "key": key, "info": info }))
        }
        Request::Info { key } => json_only(office.info(key).map_err(fail)?),
        Request::SetPart { key, part } => json_only(office.set_part(key, part).map_err(fail)?),
        Request::SetView {
            key,
            tile_twips,
            visible,
        } => json_only(office.set_view(key, tile_twips, visible).map_err(fail)?),
        Request::Tile {
            key,
            part,
            x,
            y,
            twips,
        } => {
            let pixels = office.paint(key, part, x, y, twips).map_err(fail)?;
            Ok((Value::Null, pixels))
        }
        Request::Export { key, format } => {
            Ok((Value::Null, office.export(key, &format).map_err(fail)?))
        }
        Request::ExportPdf { key, path } => {
            export_pdf(office, key, Path::new(&path)).map_err(fail)?;
            json_only(())
        }
        Request::Input { key, inputs } => {
            for input in inputs {
                if let Err(e) = apply(office, key, input) {
                    crate::log_dw(&format!("office input failed: {e}"));
                }
            }
            json_only(())
        }
        Request::Copy { key } => {
            office.settle(key).map_err(fail)?;
            let text = office
                .selection(key, "text/plain;charset=utf-8")
                .map_err(fail)?;
            let html = office.selection(key, "text/html").map_err(fail)?;
            json_only(json!({ "text": text, "html": html }))
        }
        Request::Paste { key, mime } => json_only(office.paste(key, &mime, &data).map_err(fail)?),
        Request::Values { key, command } => {
            json_only(office.command_values(key, &command).map_err(fail)?)
        }
        Request::Agent {
            key,
            name,
            input,
            apply,
        } => json_only(agent::call(office, key, &name, &input, apply).map_err(fail)?),
        Request::Render { key, page } => {
            let picture = agent::render(office, key, page).map_err(fail)??;
            Ok((
                json!([picture.width, picture.height, picture.page, picture.pages]),
                picture.rgba,
            ))
        }
        Request::Blank { format } => {
            Ok((Value::Null, agent::blank(office, &format).map_err(fail)?))
        }
        Request::Close { key } => {
            office.close(key);
            json_only(())
        }
    }
}

/// 실패해도 있던 파일이 남게 곁에 만든 뒤 옮긴다.
fn export_pdf(office: &mut Office, key: u64, target: &Path) -> LokResult<()> {
    let bytes = office.export(key, "pdf")?;
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".dwtmp");
    std::fs::write(&tmp, bytes)
        .and_then(|_| std::fs::rename(&tmp, target))
        .map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            LokError("io")
        })
}

fn apply(office: &mut Office, key: u64, input: Input) -> LokResult<()> {
    match input {
        Input::Key { char, code } => {
            office.post_key(key, false, char, code)?;
            office.post_key(key, true, char, code)
        }
        Input::Text { end, text } => office.ext_text(key, end, &text),
        Input::Mouse {
            kind,
            x,
            y,
            count,
            buttons,
            modifier,
        } => office.post_mouse(key, kind, x, y, count, buttons, modifier),
        Input::Uno { command, args } => office.uno(key, &command, args.as_deref()),
    }
}
