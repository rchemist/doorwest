//! 설치된 LibreOffice로 여는 통합 시험. 합성 문서를 임시 폴더에 만든다.
//! LibreOffice는 내려놓을 수 없어 시험 프로세스의 평소 끝내기에서 죽을 수 있다 —
//! 그래서 자식 프로세스에서 돌리고 `_exit`로 끝낸다. 설치돼 있지 않으면 건너뛴다.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::agent::{self, Reply};
use super::office::{library, DocEvent, Office, TILE_PX};

const CHILD: &str = "DW_LOK_TEST_CHILD";
const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.2""#;

fn flat(kind: &str, styles: &str, body: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NS} office:mimetype="application/vnd.oasis.opendocument.{kind}">{styles}<office:body><office:{kind}>{body}</office:{kind}></office:body></office:document>"#
    )
    .into_bytes()
}

/// 쪽마다 제목 한 줄과 문장 열두 줄.
pub(super) fn long_text(pages: usize) -> Vec<u8> {
    let styles = r#"<office:automatic-styles><style:style style:name="Break" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/></style:style></office:automatic-styles>"#;
    let mut body = String::new();
    for page in 1..=pages {
        let style = if page > 1 {
            r#" text:style-name="Break""#
        } else {
            ""
        };
        body.push_str(&format!(
            "<text:p{style}>합성 문서 {page}쪽 Synthetic page {page}</text:p>"
        ));
        for line in 0..12 {
            body.push_str(&format!(
                "<text:p>{page}-{line} 시험용으로 만든 문장입니다. The quick brown fox jumps over the lazy dog.</text:p>"
            ));
        }
    }
    flat("text", styles, &body)
}

fn sheets() -> Vec<u8> {
    let cell = |text: &str| {
        format!(
            r#"<table:table-row><table:table-cell office:value-type="string"><text:p>{text}</text:p></table:table-cell></table:table-row>"#
        )
    };
    flat(
        "spreadsheet",
        "",
        &format!(
            r#"<table:table table:name="첫째">{}</table:table><table:table table:name="Second">{}</table:table>"#,
            cell("항목"),
            cell("second sheet")
        ),
    )
}

fn slides(count: usize) -> Vec<u8> {
    let pages: String = (1..=count)
        .map(|i| format!(r#"<draw:page draw:name="p{i}"><draw:frame svg:x="2cm" svg:y="2cm" svg:width="20cm" svg:height="3cm"><draw:text-box><text:p>슬라이드 {i}</text:p></draw:text-box></draw:frame></draw:page>"#))
        .collect();
    flat("presentation", "", &pages)
}

fn painted(pixels: &[u8]) -> bool {
    pixels
        .chunks_exact(4)
        .any(|p| p[3] != 0 && p[..3] != [255, 255, 255])
}

fn run(app: &Path, root: &Path) {
    let events = Arc::new(Mutex::new(Vec::<(u64, DocEvent)>::new()));
    let sink = events.clone();
    let t0 = Instant::now();
    let mut office = Office::init(
        app,
        &root.join("profile"),
        &root.join("work"),
        move |k, e| sink.lock().unwrap().push((k, e)),
    )
    .expect("init");
    println!("lok init ms={}", t0.elapsed().as_millis());

    // 평평한 ODF를 열어 MS 형식으로 낸 뒤 그 파일을 다시 연다.
    let mut round = |name: &str, source: Vec<u8>, format: &str| -> (u64, Vec<u8>) {
        let (key, _) = office.open(&source, name).expect("open source");
        let bytes = office.export(key, format).expect("export");
        office.close(key);
        assert_eq!(&bytes[..2], b"PK", "{format} is a zip package");
        let t0 = Instant::now();
        let (key, _) = office
            .open(&bytes, &format!("합성 문서.{format}"))
            .expect("reopen");
        println!("lok open {format} ms={}", t0.elapsed().as_millis());
        (key, bytes)
    };

    let (docx, _) = round("long.fodt", long_text(300), "docx");
    let (xlsx, _) = round("book.fods", sheets(), "xlsx");
    let (pptx, _) = round("deck.fodp", slides(3), "pptx");

    let text = office.info(docx).unwrap();
    assert_eq!((text.doc_type, text.page_rects.len()), ("text", 300));
    let [px, py, ..] = text.page_rects[0];
    office.set_view(docx, 3840, [0, 0, 20000, 15000]).unwrap();
    let t0 = Instant::now();
    let first = office.paint(docx, 0, px as i32, py as i32, 3840).unwrap();
    println!("lok first tile ms={}", t0.elapsed().as_millis());
    assert_eq!(first.len(), TILE_PX * TILE_PX * 4);
    assert!(painted(&first), "first page has ink");
    let [lx, ly, ..] = text.page_rects[299];
    let t0 = Instant::now();
    assert!(
        painted(&office.paint(docx, 0, lx as i32, ly as i32, 3840).unwrap()),
        "last page has ink"
    );
    println!("lok last page tile ms={}", t0.elapsed().as_millis());

    // 문서가 여럿 열린 채로 시트·슬라이드를 오간다.
    let sheet = office.info(xlsx).unwrap();
    assert_eq!(sheet.doc_type, "sheet");
    assert_eq!(sheet.part_names, ["첫째", "Second"]);
    let one = office.paint(xlsx, 0, 0, 0, 3840).unwrap();
    assert_eq!(office.set_part(xlsx, 1).unwrap().part, 1);
    let two = office.paint(xlsx, 1, 0, 0, 3840).unwrap();
    assert!(
        painted(&one) && painted(&two) && one != two,
        "sheets differ"
    );

    let deck = office.info(pptx).unwrap();
    assert_eq!((deck.doc_type, deck.parts), ("slides", 3));
    let one = office.paint(pptx, 0, 0, 0, deck.width as i32).unwrap();
    let three = office.paint(pptx, 2, 0, 0, deck.width as i32).unwrap();
    assert!(
        painted(&one) && painted(&three) && one != three,
        "slides differ"
    );
    assert!(office.set_part(pptx, 3).is_err());

    let pdf = office.export(docx, "pdf").unwrap();
    assert_eq!(&pdf[..5], b"%PDF-");
    // 한글 글꼴을 찾지 못하면 네모로 그려진다 — PDF에 담긴 글꼴 이름으로 확인한다.
    let font: &[u8] = if cfg!(windows) {
        b"+MalgunGothic"
    } else {
        b"AppleSDGothicNeo-"
    };
    assert!(
        pdf.windows(font.len()).any(|w| w == font),
        "Korean text uses a Korean font"
    );
    assert!(office.open(b"PK\x03\x04 broken", "broken.docx").is_err());
    for key in [docx, xlsx, pptx] {
        office.close(key);
        assert!(office.info(key).is_err());
    }
    assert_eq!(
        std::fs::read_dir(root.join("work").join(std::process::id().to_string()))
            .unwrap()
            .count(),
        0,
        "working copies removed"
    );
    println!("lok events={}", events.lock().unwrap().len());
}

/// 시험에 쓸 LibreOffice. 없으면 까닭을 적고 건너뛴다.
pub(super) fn installed() -> Option<PathBuf> {
    let app = PathBuf::from(
        std::env::var_os("DOORWEST_LIBREOFFICE")
            .unwrap_or_else(|| super::commands::DEFAULT_APP.into()),
    );
    if library(&app).is_file() {
        return Some(app);
    }
    eprintln!("skipped: LibreOffice is not installed at {}", app.display());
    None
}

/// 엔진 프로세스에 주는 환경 변수.
pub(super) fn engine_env(_root: &Path, _app: &Path) -> Vec<(String, String)> {
    #[allow(unused_mut)]
    let mut envs: Vec<(String, String)> = super::profile::ENVS
        .iter()
        .map(|&(name, value)| (name.into(), value.into()))
        .collect();
    #[cfg(not(windows))]
    {
        let config = super::profile::write_font_config(_root, _app, super::profile::own_fonts().as_deref()).unwrap();
        envs.push(("FONTCONFIG_FILE".into(), config.to_str().unwrap().into()));
    }
    envs
}

/// LibreOffice를 내려놓을 수 없어 시험 하나마다 자식 프로세스를 띄운다.
pub(super) fn in_child(name: &str, run: fn(&Path, &Path)) {
    let Some(app) = installed() else { return };
    if let Some(root) = std::env::var_os(CHILD) {
        let result = std::panic::catch_unwind(|| run(&app, Path::new(&root)));
        super::helper::exit(if result.is_ok() { 0 } else { 1 })
    }
    let root = std::env::temp_dir().join(format!(
        "dw-lok-{}-{}",
        name.replace("::", "-"),
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("engine::lok::{name}"),
            "--nocapture",
            // 재기 시험(ignore)도 자식에서 돈다.
            "--include-ignored",
        ])
        .env(CHILD, &root)
        .envs(engine_env(&root, &app))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for line in text.lines().filter(|l| l.starts_with("lok ")) {
        println!("{line}");
    }
    assert!(output.status.success(), "{text}");
}

#[test]
fn open_paint_save_with_installed_libreoffice() {
    in_child(
        "engine_tests::open_paint_save_with_installed_libreoffice",
        run,
    );
}

#[test]
fn type_and_run_commands_with_installed_libreoffice() {
    in_child(
        "engine_tests::type_and_run_commands_with_installed_libreoffice",
        edit,
    );
}

const SHIFT: i32 = 0x1000;
const MOD1: i32 = 0x2000;
const END: i32 = 1029;
const LEFT: i32 = 1026;
const RETURN: i32 = 1280;
const TAB: i32 = 1282;
const BACKSPACE: i32 = 1283;

struct Session {
    office: Office,
    events: Arc<Mutex<Vec<(u64, DocEvent)>>>,
    /// 지난 [`Self::mark`] 때의 기록 수 — 알림은 그 뒤에 온 것만 센다.
    since: usize,
}

impl Session {
    /// 엔진의 알림은 그 주 루프에서 늦게 온다 — 올 때까지만 기다린다. 문서 `key`가 [`Self::mark`]
    /// 뒤에 보낸 알림만 센다. 앞서 온 같은 종류의 알림이나 닫은 문서의 늦은 알림은 세지 않는다.
    fn wait(&self, key: u64, what: &str, found: impl Fn(&DocEvent) -> bool) -> DocEvent {
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(event) = self.recorded(key).into_iter().find(|e| found(e)) {
                return event;
            }
            assert!(
                Instant::now() < limit,
                "no event: {what}{}",
                self.describe(key)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn state(&self, key: u64, text: &str) {
        self.wait(
            key,
            text,
            |e| matches!(e, DocEvent::State { text: t } if t == text),
        );
    }

    /// 이다음 동작이 일으킨 알림만 세도록 기록 위치를 옮긴다.
    fn mark(&mut self) {
        self.since = self.events.lock().unwrap().len();
    }

    /// 문서 `key`가 기록 위치 뒤에 보낸 알림.
    fn recorded(&self, key: u64) -> Vec<DocEvent> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .skip(self.since)
            .filter(|(k, _)| *k == key)
            .map(|(_, e)| e.clone())
            .collect()
    }

    /// 기다림에 실패한 문서의 알림을 차례로 — 실패한 경우에만 메시지에 들어간다.
    fn describe(&self, key: u64) -> String {
        self.recorded(key)
            .iter()
            .map(|e| format!("\nlok event {e:?}"))
            .collect()
    }

    fn open(&mut self, source: Vec<u8>, name: &str, format: &str) -> u64 {
        let (key, _) = self.office.open(&source, name).expect("open source");
        let bytes = self.office.export(key, format).expect("export");
        self.office.close(key);
        let (key, _) = self
            .office
            .open(&bytes, &format!("합성.{format}"))
            .expect("reopen");
        self.office
            .set_view(key, 3840, [0, 0, 20000, 15000])
            .unwrap();
        key
    }

    fn key(&mut self, key: u64, character: char, code: i32) {
        self.office
            .post_key(key, false, character as i32, code)
            .unwrap();
        self.office
            .post_key(key, true, character as i32, code)
            .unwrap();
    }

    /// 화면의 IME처럼: 조합 중인 글을 차례로 보이고 마지막 글을 확정한다.
    fn compose(&mut self, key: u64, steps: &[&str]) {
        for step in steps {
            self.office.ext_text(key, false, step).unwrap();
        }
        self.office
            .ext_text(key, true, steps.last().unwrap())
            .unwrap();
    }

    fn saved(&mut self, key: u64, format: &str) -> String {
        exported(&mut self.office, key, format)
    }

    /// `want`가 저장 결과에 나타날 때까지(입력은 비동기로 반영된다).
    fn saved_with(&mut self, key: u64, format: &str, want: &str) -> String {
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            let text = self.saved(key, format);
            if text.contains(want) {
                return text;
            }
            assert!(
                Instant::now() < limit,
                "{want:?} not in {text}{}",
                self.describe(key)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn edit(app: &Path, root: &Path) {
    let events = Arc::new(Mutex::new(Vec::<(u64, DocEvent)>::new()));
    let sink = events.clone();
    let office = Office::init(
        app,
        &root.join("profile"),
        &root.join("work"),
        move |k, e| sink.lock().unwrap().push((k, e)),
    )
    .expect("init");
    let mut s = Session {
        office,
        events,
        since: 0,
    };
    edit_text(&mut s);
    edit_sheet(&mut s);
    edit_slides(&mut s);
}

fn edit_text(s: &mut Session) {
    let doc = s.open(flat("text", "", "<text:p>Hello</text:p>"), "a.fodt", "docx");
    let page = s.office.info(doc).unwrap().page_rects[0];
    // 첫 배치가 "전부 무효"를 보내면 그린 기록이 지워진다 — 화면처럼 한 번 더 그린다.
    for _ in 0..2 {
        s.office
            .paint(doc, 0, page[0] as i32, page[1] as i32, 3840)
            .unwrap();
        s.office.settle(doc).unwrap();
    }
    s.mark();
    s.key(doc, '\0', END);
    s.compose(doc, &[" "]);
    // 한글 조합: ㅎ → 하 → 한, 다음 음절을 치다가 지우고 다시 친다.
    s.compose(doc, &["ㅎ", "하", "한"]);
    s.compose(doc, &["ㄱ", "그", "글", "그", "ㄱ", "그", "글"]);
    s.saved_with(doc, "txt", "Hello 한글");
    // 그린 타일에는 친 뒤 다시 그리라는 알림이 온다.
    s.wait(doc, "tiles", |e| matches!(e, DocEvent::Tiles { .. }));
    s.state(doc, ".uno:ModifiedStatus=true");
    s.wait(doc, "cursor", |e| {
        matches!(e, DocEvent::Cursor { rect: Some(_) })
    });
    s.key(doc, '\0', BACKSPACE);
    s.compose(doc, &["글"]);
    s.saved_with(doc, "txt", "Hello 한글");

    // 저장한 뒤에는 바뀜 표시를 내리고, 다음 편집에서 다시 올라온다.
    s.mark();
    s.office
        .uno(
            doc,
            ".uno:Modified",
            Some(r#"{"Modified":{"type":"boolean","value":false}}"#),
        )
        .unwrap();
    s.state(doc, ".uno:ModifiedStatus=false");

    // 낱말을 골라 굵게.
    s.key(doc, '\0', MOD1 | SHIFT | LEFT);
    s.wait(
        doc,
        "selection",
        |e| matches!(e, DocEvent::Selection { rects } if !rects.is_empty()),
    );
    assert_eq!(
        s.office.selection(doc, "text/plain;charset=utf-8").unwrap(),
        "한글"
    );
    s.office.uno(doc, ".uno:Bold", None).unwrap();
    s.state(doc, ".uno:Bold=true");
    s.state(doc, ".uno:ModifiedStatus=true");
    s.saved_with(doc, "fodt", r#"fo:font-weight="bold""#);
    s.office.uno(doc, ".uno:Undo", None).unwrap();
    let limit = Instant::now() + Duration::from_secs(30);
    while s.saved(doc, "fodt").contains(r#"fo:font-weight="bold""#) {
        assert!(Instant::now() < limit, "undo did not remove bold");
        std::thread::sleep(Duration::from_millis(50));
    }
    s.office.uno(doc, ".uno:Redo", None).unwrap();
    s.saved_with(doc, "fodt", r#"fo:font-weight="bold""#);

    s.key(doc, '\0', END);
    assert!(s
        .office
        .paste(doc, "text/plain;charset=utf-8", " 붙임".as_bytes())
        .unwrap());
    s.saved_with(doc, "txt", "한글 붙임");
    s.key(doc, '\r', RETURN);
    s.office
        .uno(
            doc,
            ".uno:InsertTable",
            Some(r#"{"Columns":{"type":"long","value":3},"Rows":{"type":"long","value":2}}"#),
        )
        .unwrap();
    s.saved_with(doc, "fodt", "<table:table ");
    let fonts = s.office.command_values(doc, ".uno:CharFontName").unwrap();
    assert!(fonts.contains("commandValues"), "{fonts:.200}");
    s.office.close(doc);
}

fn edit_sheet(s: &mut Session) {
    let doc = s.open(sheets(), "a.fods", "xlsx");
    s.mark();
    // A2에 11, Tab으로 B2에 22, Enter.
    s.key(doc, '\0', 1024);
    for c in ['1', '1'] {
        s.key(doc, c, 0);
    }
    s.key(doc, '\t', TAB);
    for c in ['2', '2'] {
        s.key(doc, c, 0);
    }
    s.key(doc, '\r', RETURN);
    s.saved_with(doc, "fods", "<text:p>22</text:p>");
    s.state(doc, ".uno:ModifiedStatus=true");
    let cell = s.wait(doc, "cell cursor", |e| {
        matches!(e, DocEvent::Cell { rect: Some(_) })
    });
    println!("lok cell {cell:?}");
    let headers = s
        .office
        .command_values(
            doc,
            ".uno:ViewRowColumnHeaders?x=0&y=0&width=20000&height=15000",
        )
        .unwrap();
    println!("lok headers {headers:.600}");
    assert!(headers.contains("columns"));
    // 칸을 고치는 중에 저장해도 그 값이 담기는가.
    for c in ['3', '3'] {
        s.key(doc, c, 0);
    }
    s.compose(doc, &["ㅎ", "하", "한"]);
    std::thread::sleep(Duration::from_millis(300));
    let saved = s.saved(doc, "fods");
    println!(
        "lok save while editing: digits={} hangul={}",
        saved.contains("33"),
        saved.contains("한")
    );
    s.office.close(doc);
}

fn edit_slides(s: &mut Session) {
    let doc = s.open(slides(2), "a.fodp", "pptx");
    s.mark();
    // 문서를 연 직후 글상자(2cm, 2cm, 20×3cm) 안 글을 누른다. 1cm = 567 twip.
    // 열기가 보기 활성화까지 기다리지 않으면 그 뒤에 끝난 활성화가 이 글 편집을 닫아버린다.
    let (x, y) = (2 * 567 + 400, 2 * 567 + 250);
    for (kind, buttons) in [(0, 1), (1, 1)] {
        s.office.post_mouse(doc, kind, x, y, 1, buttons, 0).unwrap();
    }
    for (kind, buttons) in [(0, 1), (1, 1)] {
        s.office.post_mouse(doc, kind, x, y, 2, buttons, 0).unwrap();
    }
    s.wait(doc, "cursor", |e| {
        matches!(e, DocEvent::Cursor { rect: Some(_) })
    });
    s.key(doc, '\0', END);
    s.compose(doc, &[" "]);
    s.compose(doc, &["ㅈ", "제", "젬", "제", "제", "제목"]);
    s.saved_with(doc, "fodp", "제목");
    s.state(doc, ".uno:ModifiedStatus=true");
    s.office.close(doc);
}

fn start(app: &Path, root: &Path) -> Office {
    Office::init(app, &root.join("profile"), &root.join("work"), |_, _| {}).expect("init")
}

/// 적어 둔 설정이 엔진을 올리고 문서를 연 뒤에도 프로필에 남아 있는지.
fn settings_hold(app: &Path, root: &Path) {
    let mut office = start(app, root);
    create(&mut office, "docx");
    let file = root.join("profile/user/registrymodifications.xcu");
    let held = |xml: &str| -> Vec<String> {
        super::profile::SETTINGS
            .iter()
            .filter(|(path, name, value)| {
                let item = format!("<item oor:path=\"{path}\"><prop oor:name=\"{name}\" ");
                let value = format!("<value>{value}</value>");
                !xml.lines()
                    .any(|line| line.starts_with(&item) && line.contains(&value))
            })
            .map(|(_, name, _)| name.to_string())
            .collect()
    };
    // LibreOffice는 설정을 늦게 적는다 — 제 항목(LastCompatibilityCheckID)이 보일 때까지 기다린다.
    let limit = Instant::now() + Duration::from_secs(30);
    let xml = loop {
        let xml = std::fs::read_to_string(&file).unwrap_or_default();
        if xml.contains("LastCompatibilityCheckID") {
            break xml;
        }
        assert!(Instant::now() < limit, "profile not rewritten");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(held(&xml), Vec::<String>::new(), "settings lost:\n{xml}");
}

#[test]
fn profile_settings_hold_with_installed_libreoffice() {
    in_child(
        "engine_tests::profile_settings_hold_with_installed_libreoffice",
        settings_hold,
    );
}

/// 빈 문서를 만들어 연다.
fn create(office: &mut Office, format: &str) -> u64 {
    let bytes = agent::blank(office, format).expect("blank");
    let (key, _) = office
        .open(&bytes, &format!("새 문서.{format}"))
        .expect("open");
    key
}

fn tool(office: &mut Office, key: u64, name: &str, input: Value) -> Reply {
    let reply = agent::call(office, key, name, &input, true).expect(name);
    println!(
        "lok {name} steps={} {:.400}",
        reply.undo_steps,
        reply.content.replace('\n', " ")
    );
    reply
}

fn ok(office: &mut Office, key: u64, name: &str, input: Value) -> Reply {
    let reply = tool(office, key, name, input);
    assert!(!reply.is_error, "{name}: {}", reply.content);
    reply
}

/// 읽기 결과의 JSON(`<document_content>` 안).
fn read(office: &mut Office, key: u64, name: &str, input: Value) -> Value {
    let reply = ok(office, key, name, input);
    assert!(!reply.applied);
    let body = reply
        .content
        .strip_prefix("<document_content>\n")
        .and_then(|c| c.strip_suffix("\n</document_content>"))
        .expect("wrapped");
    serde_json::from_str(body).unwrap()
}

fn step(office: &mut Office, key: u64, command: &str, times: u32) {
    for _ in 0..times {
        office.uno(key, command, None).unwrap();
        office.settle(key).unwrap();
    }
}

fn exported(office: &mut Office, key: u64, format: &str) -> String {
    let bytes = office.export(key, format).unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// 내보낸 파일을 다시 열어 같은 내용을 읽는다.
fn reopen(office: &mut Office, key: u64, format: &str) -> u64 {
    let bytes = office.export(key, format).expect("save");
    assert_eq!(&bytes[..2], b"PK", "{format}");
    office.close(key);
    let (key, _) = office
        .open(&bytes, &format!("다시.{format}"))
        .expect("reopen");
    key
}

fn rendered(office: &mut Office, key: u64, page: usize) {
    let picture = agent::render(office, key, page).unwrap().expect("render");
    if let Some(dir) = std::env::var_os("DW_RENDER_DUMP") {
        let name = format!("{}x{}-{}.rgba", picture.width, picture.height, key);
        std::fs::write(Path::new(&dir).join(name), &picture.rgba).unwrap();
    }
    assert_eq!(picture.rgba.len(), picture.width * picture.height * 4);
    assert!(painted(&picture.rgba), "page {page} has ink");
    println!("lok render {}x{}", picture.width, picture.height);
}

fn texts(value: &Value) -> Vec<String> {
    value["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["text"].as_str().unwrap().to_string())
        .collect()
}

fn agent_text(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let o = &mut office;
    let doc = create(o, "docx");
    let empty = exported(o, doc, "txt");
    let written = ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "end", "blocks": [
        { "type": "heading", "level": 1, "text": "사업 개요" },
        { "type": "paragraph", "text": "첫 문단입니다." },
        { "type": "paragraph", "text": "둘째 문단입니다." },
        { "type": "table", "header": true, "columnWidths": [1, 2, 1], "align": ["left", "left", "right"],
          "rows": [["항목", "내용", "금액"], ["인건비", "개발", "100"], ["경비", "출장", "20"]] },
    ] }),
    );
    assert!(written.applied && written.undo_steps >= 1);
    let outline = read(o, doc, "get_outline", json!({}));
    assert_eq!(outline["items"][0]["title"], "사업 개요");
    assert_eq!(outline["items"][0]["level"], 1);
    let body = read(o, doc, "read_paragraphs", json!({}));
    assert_eq!(
        texts(&body)[..3],
        ["사업 개요", "첫 문단입니다.", "둘째 문단입니다."]
    );
    let page = read(o, doc, "read_page_text", json!({ "page": 1 }));
    assert!(
        page["text"]
            .as_str()
            .unwrap()
            .contains("[table 1] 인건비 | 개발 | 100"),
        "{page}"
    );
    let info = read(o, doc, "get_document_info", json!({}));
    assert_eq!(info["tableCount"], 1);
    let hits = read(o, doc, "search_text", json!({ "query": "문단" }));
    assert_eq!(hits["totalHits"], 2);

    // 한 쓰기의 단계를 되돌리면 처음 상태, 다시 하면 돌아온다.
    step(o, doc, ".uno:Undo", written.undo_steps);
    assert_eq!(
        exported(o, doc, "txt"),
        empty,
        "undo restores the blank document"
    );
    step(o, doc, ".uno:Redo", written.undo_steps);
    assert!(exported(o, doc, "txt").contains("둘째 문단입니다."));

    // 자리: 끝(제목·쪽 나눔), 처음, 문단 뒤.
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "end", "blocks": [
        { "type": "page_break" },
        { "type": "heading", "level": 2, "text": "추진 일정" },
        { "type": "bullets", "items": ["착수", "종료"] },
    ] }),
    );
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "start", "blocks": [{ "type": "paragraph", "text": "머리말 문단" }] }),
    );
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "after", "after": "첫 문단입니다.", "blocks": [{ "type": "paragraph", "text": "끼운 문단" }] }),
    );
    let body = texts(&read(o, doc, "read_paragraphs", json!({})));
    println!("lok body {body:?}");
    let at = |t: &str| {
        body.iter()
            .position(|b| b == t)
            .unwrap_or_else(|| panic!("{t} in {body:?}"))
    };
    assert_eq!(at("머리말 문단"), 0);
    assert_eq!(at("끼운 문단"), at("첫 문단입니다.") + 1);
    assert!(at("추진 일정") > at("둘째 문단입니다.") && at("착수") > at("추진 일정"));
    let outline = read(o, doc, "get_outline", json!({}));
    assert_eq!(outline["items"].as_array().unwrap().len(), 2, "{outline}");
    assert_eq!(outline["items"][1]["page"], 2, "{outline}");

    // 고치기.
    let replaced = ok(
        o,
        doc,
        "replace_text",
        json!({ "find": "끼운", "replace": "넣은" }),
    );
    assert_eq!(replaced.undo_steps, 1);
    let refused = tool(
        o,
        doc,
        "replace_text",
        json!({ "find": "문단", "replace": "글" }),
    );
    assert!(refused.is_error && !refused.applied);
    ok(
        o,
        doc,
        "replace_text",
        json!({ "find": "문단", "replace": "단락", "occurrence": 2 }),
    );
    assert!(exported(o, doc, "txt").contains("첫 단락입니다."));
    let all = ok(
        o,
        doc,
        "replace_all",
        json!({ "find": "문단", "replace": "글월" }),
    );
    assert!(all.applied);
    assert!(!exported(o, doc, "txt").contains("문단"));
    let formatted = ok(
        o,
        doc,
        "format_text",
        json!({ "find": "둘째", "bold": true, "italic": true,
        "underline": true, "strikethrough": true, "fontSize": 17, "textColor": "#ff0000", "highlightColor": "#ffff00" }),
    );
    assert_eq!(formatted.undo_steps, 7);
    let fodt = exported(o, doc, "fodt");
    for want in [
        r#"fo:font-weight="bold""#,
        r#"fo:font-style="italic""#,
        r##"fo:color="#ff0000""##,
        r##"fo:background-color="#ffff00""##,
        r#"fo:font-size="17pt""#,
        "style:text-underline-style",
        "style:text-line-through-style",
    ] {
        assert!(fodt.contains(want), "{want}");
    }
    let styled = ok(
        o,
        doc,
        "set_style_format",
        json!({ "style": "Heading 1", "fontSize": 23, "alignment": "center" }),
    );
    assert!(styled.applied);
    let fodt = exported(o, doc, "fodt");
    let heading = fodt.split(r#"style:name="Heading_20_1""#).nth(1).unwrap();
    let heading = &heading[..heading.find("</style:style>").unwrap()];
    println!("lok heading style {heading}");
    assert!(heading.contains(r#"fo:font-size="23pt""#), "{heading}");
    let table = ok(
        o,
        doc,
        "insert_table",
        json!({ "position": "end", "columns": 2, "cells": ["a1", "b1", "a2", "b2"] }),
    );
    assert!(table.applied);
    assert_eq!(
        read(o, doc, "get_document_info", json!({}))["tableCount"],
        2
    );
    let proposal = agent::call(
        o,
        doc,
        "replace_all",
        &json!({ "find": "a1", "replace": "z" }),
        false,
    )
    .unwrap();
    assert!(!proposal.applied && !proposal.is_error);
    for name in ["set_cell_text", "run_command", "list_fields"] {
        let reply = tool(o, doc, name, json!({}));
        assert!(reply.is_error && !reply.applied, "{name}");
    }
    ok(o, doc, "get_selection", json!({}));

    rendered(o, doc, 1);
    assert!(agent::render(o, doc, 99).unwrap().is_err());
    let doc = reopen(o, doc, "docx");
    let outline = read(o, doc, "get_outline", json!({}));
    assert_eq!(outline["items"][0]["title"], "사업 개요", "{outline}");
    assert_eq!(&o.export(doc, "pdf").unwrap()[..5], b"%PDF-");
    o.close(doc);
}

fn agent_sheet(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let o = &mut office;
    let doc = create(o, "xlsx");
    let written = ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "start", "blocks": [{ "type": "table",
        "header": true, "rows": [["품목", "값"], ["연필", "10"], ["공책", "20"], ["합계", "=SUM(B2:B3)"]] }] }),
    );
    assert_eq!(written.undo_steps, 9);
    let bold = exported(o, doc, "fods");
    assert!(
        bold.contains(r#"fo:font-weight="bold""#),
        "header row is bold"
    );
    assert!(
        written.content.contains(r#""value":"30""#),
        "{}",
        written.content
    );
    let page = read(o, doc, "read_page_text", json!({ "page": 1 }));
    assert_eq!(page["usedRange"], "A1:B4");
    assert!(
        page["text"]
            .as_str()
            .unwrap()
            .contains("B4: 30 (=SUM(B2:B3))"),
        "{page}"
    );
    assert_eq!(
        read(o, doc, "get_outline", json!({}))["sheets"][0]["name"],
        "Sheet1"
    );
    assert_eq!(
        read(o, doc, "search_text", json!({ "query": "공책" }))["hits"][0]["cell"],
        "A3"
    );
    step(o, doc, ".uno:Undo", written.undo_steps);
    assert_eq!(
        read(o, doc, "read_page_text", json!({ "page": 1 }))["rows"],
        0
    );
    step(o, doc, ".uno:Redo", written.undo_steps);
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "end", "blocks": [{ "type": "paragraph", "text": "끝줄" }] }),
    );
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "cell": "D2", "sheet": "Sheet1", "blocks": [{ "type": "table", "rows": [["=B2*2"]] }] }),
    );
    let page = read(o, doc, "read_page_text", json!({ "page": 1 }));
    let text = page["text"].as_str().unwrap();
    assert!(
        text.contains("A5: 끝줄") && text.contains("D2: 20 (=B2*2)"),
        "{text}"
    );
    ok(
        o,
        doc,
        "replace_all",
        json!({ "find": "연필", "replace": "만년필" }),
    );
    assert!(read(o, doc, "read_page_text", json!({ "page": 1 }))["text"]
        .as_str()
        .unwrap()
        .contains("A2: 만년필"));
    assert!(
        tool(
            o,
            doc,
            "format_text",
            json!({ "find": "만년필", "bold": true })
        )
        .is_error
    );
    rendered(o, doc, 1);
    let doc = reopen(o, doc, "xlsx");
    let page = read(o, doc, "read_page_text", json!({ "page": 1 }));
    assert!(
        page["text"].as_str().unwrap().contains("(=SUM(B2:B3))"),
        "{page}"
    );
    assert_eq!(&o.export(doc, "pdf").unwrap()[..5], b"%PDF-");
    o.close(doc);
}

/// 첫 슬라이드 위 1/4(제목 줄)에서 글자가 차지하는 가로 폭.
fn title_width(office: &mut Office, key: u64) -> usize {
    let picture = agent::render(office, key, 1).unwrap().expect("render");
    // 가장자리의 쪽 테두리는 뺀다.
    let columns: Vec<usize> = (8..picture.width - 8)
        .filter(|&x| {
            (8..picture.height / 4).any(|y| {
                let p = &picture.rgba[(y * picture.width + x) * 4..][..4];
                p[3] > 128 && p[0] < 128 && p[1] < 128 && p[2] < 128
            })
        })
        .collect();
    columns.last().unwrap() - columns.first().unwrap()
}

fn agent_slides(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let o = &mut office;
    let doc = create(o, "pptx");
    let written = ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "end", "blocks": [
        { "type": "heading", "level": 1, "text": "첫 장 제목" },
        { "type": "bullets", "items": ["하나", "둘"] },
        { "type": "heading", "level": 1, "text": "둘째 장" },
        { "type": "paragraph", "text": "본문 한 줄" },
    ] }),
    );
    let outline = read(o, doc, "get_outline", json!({}));
    assert_eq!(
        outline["slides"],
        json!([{ "slide": 1, "title": "첫 장 제목" }, { "slide": 2, "title": "둘째 장" }])
    );
    assert_eq!(
        read(o, doc, "read_page_text", json!({ "page": 1 }))["text"],
        "하나\n둘"
    );
    let fodp = exported(o, doc, "fodp");
    let frame = fodp.split("<office:body").nth(1).unwrap();
    let height = frame
        .split(r#"presentation:class="outline""#)
        .next()
        .unwrap();
    let height = height.rsplit(r#"svg:height=""#).next().unwrap();
    let height = super::odf::length_twips(height.split('"').next().unwrap()).unwrap();
    assert!(height > 4000, "body placeholder is {height} twips high");
    // 글은 자리 표시자에 들어가고 새 글상자는 생기지 않는다.
    let frames = |xml: String| {
        xml.matches("<draw:text-box").count() - xml.matches("presentation:class=\"notes\"").count()
    };
    assert_eq!(
        frames(
            exported(o, doc, "fodp")
                .split("<office:body")
                .nth(1)
                .unwrap()
                .to_string()
        ),
        4
    );
    step(o, doc, ".uno:Undo", written.undo_steps);
    let outline = read(o, doc, "get_outline", json!({}));
    assert_eq!(
        outline["slides"],
        json!([{ "slide": 1, "title": "" }]),
        "undo restores the blank deck"
    );
    step(o, doc, ".uno:Redo", written.undo_steps);
    assert_eq!(
        read(o, doc, "get_outline", json!({}))["slides"][1]["title"],
        "둘째 장"
    );

    // 있는 장의 제목·본문 바꾸기, 가운데에 장 더하기.
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "end", "slide": 2, "blocks": [
        { "type": "heading", "level": 1, "text": "바꾼 제목" }, { "type": "paragraph", "text": "바꾼 본문" }] }),
    );
    ok(
        o,
        doc,
        "insert_blocks",
        json!({ "position": "after", "after": "1", "blocks": [
        { "type": "heading", "level": 1, "text": "사이 장" }] }),
    );
    let outline = read(o, doc, "get_outline", json!({}));
    let titles: Vec<&str> = outline["slides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["첫 장 제목", "사이 장", "바꾼 제목"]);
    assert_eq!(
        read(o, doc, "read_page_text", json!({ "page": 3 }))["text"],
        "바꾼 본문"
    );
    let replaced = ok(
        o,
        doc,
        "replace_all",
        json!({ "find": "바꾼", "replace": "고친" }),
    );
    assert!(replaced.applied);
    assert_eq!(
        read(o, doc, "read_page_text", json!({ "page": 3 }))["text"],
        "고친 본문"
    );
    assert!(
        tool(
            o,
            doc,
            "insert_table",
            json!({ "position": "end", "columns": 1, "cells": ["x"] })
        )
        .is_error
    );
    rendered(o, doc, 1);
    let live = title_width(o, doc);
    let doc = reopen(o, doc, "pptx");
    // 저장한 파일을 다시 열어도 글 크기가 같다.
    let saved = title_width(o, doc);
    assert!(
        live.abs_diff(saved) * 10 < live,
        "title is {live}px before save and {saved}px after"
    );
    assert_eq!(
        read(o, doc, "get_document_info", json!({}))["slideCount"],
        3
    );
    assert_eq!(
        read(o, doc, "read_page_text", json!({ "page": 1 }))["text"],
        "하나\n둘"
    );
    assert_eq!(&o.export(doc, "pdf").unwrap()[..5], b"%PDF-");
    o.close(doc);
}

#[test]
fn agent_tools_on_a_text_document() {
    in_child("engine_tests::agent_tools_on_a_text_document", agent_text);
}

#[test]
fn agent_tools_on_a_spreadsheet() {
    in_child("engine_tests::agent_tools_on_a_spreadsheet", agent_sheet);
}

#[test]
fn agent_tools_on_a_presentation() {
    in_child("engine_tests::agent_tools_on_a_presentation", agent_slides);
}

/// 되돌리기·다시 하기 목록의 항목 이름.
fn history(office: &mut Office, key: u64, command: &str) -> Vec<String> {
    office.settle(key).unwrap();
    let raw = office.command_values(key, command).unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    value["actions"]
        .as_array()
        .map(|a| a.iter().map(|x| x["comment"].to_string()).collect())
        .unwrap_or_default()
}

/// 슬라이드 임시 보관본(ODP 내보내기)은 문서를 건드리지 않는다.
fn slide_draft(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let o = &mut office;
    let doc = create(o, "pptx");
    let title = |o: &mut Office, text: &str| {
        ok(
            o,
            doc,
            "insert_blocks",
            json!({ "slide": 1, "blocks": [{ "type": "heading", "level": 1, "text": text }] }),
        );
    };
    let unchanged = |o: &mut Office, shown: &str| {
        let state = |o: &mut Office| {
            (
                history(o, doc, ".uno:Undo"),
                history(o, doc, ".uno:Redo"),
                o.info(doc).unwrap().parts,
            )
        };
        let before = state(o);
        let draft = o.export(doc, "odp").expect("draft");
        o.export(doc, "odp").expect("draft again");
        assert_eq!(state(o), before);
        let (copy, info) = o.open(&draft, "draft.odp").expect("open draft");
        assert_eq!(info.parts, before.2);
        assert!(exported(o, copy, "fodp").contains(shown), "{shown}");
        o.close(copy);
        before
    };
    title(o, "first draft title");
    title(o, "second draft title");
    step(o, doc, ".uno:Undo", 1);
    let (_, redo, _) = unchanged(o, "first draft title");
    assert!(!redo.is_empty(), "redo survives a draft");
    // 공식 LibreOffice의 PPTX 저장은 빈 덱에 "Delete slides" 항목을 남긴다(고친 sd는 남기지 않는다).
    // 어느 쪽이든 화면 그대로 뜬다.
    title(o, "saved title");
    o.export(doc, "pptx").expect("save");
    let (undo, _, parts) = unchanged(o, "saved title");
    // 그 항목이 맨 위면 되돌리기는 글이 아니라 그것을 되돌린다.
    let shown = if undo[0].contains("Delete slides") {
        "saved title"
    } else {
        "first draft title"
    };
    step(o, doc, ".uno:Undo", 1);
    assert_eq!(history(o, doc, ".uno:Undo").len(), undo.len() - 1);
    assert!(o.info(doc).unwrap().parts >= parts);
    unchanged(o, shown);
}

/// 한글과 숫자 사이를 벌리는 기본값이 켜지면 템플릿의 글이 "3 억 2,000 만 원"처럼 그려진다.
fn korean_spacing(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let deck = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/proposal/night.pptx");
    let (key, _) = office.open(&std::fs::read(deck).unwrap(), "발표.pptx").expect("open");
    let bytes = office.export(key, "odp").expect("odp");
    let mut styles = String::new();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    std::io::Read::read_to_string(&mut zip.by_name("styles.xml").unwrap(), &mut styles).unwrap();
    let wide = styles.contains("text-autospace=\"ideograph-alpha\"");
    println!("korean={} wide={wide}", crate::shell::is_ko());
    assert!(!(crate::shell::is_ko() && wide));
}

#[test]
fn korean_slides_keep_digits_close() {
    in_child("engine_tests::korean_slides_keep_digits_close", korean_spacing);
}

/// 템플릿의 글꼴이 앱에 담은 것으로 그려지는가(PDF에 담긴 글꼴 이름으로 본다).
fn own_fonts_drawn(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates");
    for (file, fonts) in [
        ("pumui/ongi.docx", ["GowunBatang", "Pretendard"]),
        ("pumui/jeongseok.docx", ["NotoSerifKR", "NotoSerifKR"]),
        ("proposal/night.pptx", ["NotoSansKR", "NotoSansKR"]),
        ("proposal/startup.pptx", ["Happiness-Sans-Title", "Pretendard"]),
    ] {
        let name = file.replace('/', "-");
        let (key, _) = office.open(&std::fs::read(templates.join(file)).unwrap(), &name).expect("open");
        let pdf = String::from_utf8_lossy(&office.export(key, "pdf").expect("pdf")).into_owned();
        let drawn: std::collections::BTreeSet<&str> = pdf
            .split("/FontName/")
            .skip(1)
            .filter_map(|s| s.split(['\n', '\r', '/', ' ']).next())
            .collect();
        println!("lok own fonts {file} {drawn:?}");
        for font in fonts {
            assert!(drawn.iter().any(|d| d.contains(font)), "{file}: {font}");
        }
        office.close(key);
    }
}

#[test]
fn template_fonts_come_with_the_app() {
    if super::profile::own_fonts().is_some_and(|dir| dir.join("GowunBatang-Regular.ttf").is_file()) {
        in_child("engine_tests::template_fonts_come_with_the_app", own_fonts_drawn);
    }
}

#[test]
fn slide_drafts_leave_the_document_alone() {
    in_child(
        "engine_tests::slide_drafts_leave_the_document_alone",
        slide_draft,
    );
}

/// PPTX로 저장해도 되돌리기·다시 하기 목록과 슬라이드 수가 그대로다. 공식 LibreOffice는 배치를 쓰며
/// 임시 슬라이드의 삭제를 기록해 다시 하기를 지우고, 다음 되돌리기가 빈 슬라이드를 더한다.
fn pptx_save_history(app: &Path, root: &Path) {
    let mut office = start(app, root);
    let o = &mut office;
    let blank = create(o, "pptx");
    // 배치 하나만 쓰는 여러 장짜리 덱.
    let source = create(o, "pptx");
    ok(
        o,
        source,
        "insert_blocks",
        json!({ "blocks": [
            { "type": "heading", "level": 1, "text": "one" },
            { "type": "heading", "level": 1, "text": "two" },
            { "type": "heading", "level": 1, "text": "three" },
        ] }),
    );
    let many = reopen(o, source, "pptx");
    assert_eq!(o.info(many).unwrap().parts, 3);
    for doc in [blank, many] {
        let state = |o: &mut Office| {
            (
                history(o, doc, ".uno:Undo"),
                history(o, doc, ".uno:Redo"),
                o.info(doc).unwrap().parts,
            )
        };
        let title = |o: &mut Office, text: &str| {
            ok(
                o,
                doc,
                "insert_blocks",
                json!({ "slide": 1, "blocks": [{ "type": "heading", "level": 1, "text": text }] }),
            );
        };
        title(o, "title kept");
        title(o, "title undone");
        step(o, doc, ".uno:Undo", 1);
        let before = state(o);
        assert!(!before.1.is_empty(), "there is something to redo");
        o.export(doc, "pptx").expect("save");
        o.export(doc, "pptx").expect("save again");
        assert_eq!(state(o), before, "a save leaves the history alone");

        // 저장 뒤 다시 하기와 되돌리기가 마지막 편집만 오간다.
        step(o, doc, ".uno:Redo", 1);
        assert!(exported(o, doc, "fodp").contains("title undone"));
        o.export(doc, "pptx").expect("save");
        step(o, doc, ".uno:Undo", 1);
        let text = exported(o, doc, "fodp");
        assert!(text.contains("title kept") && !text.contains("title undone"));
        assert_eq!(o.info(doc).unwrap().parts, before.2);
    }
}

/// 고친 sd 라이브러리를 담은 LibreOffice에서만 지나간다(apps/desktop/engine/macos/SOURCE.md):
/// `DOORWEST_LIBREOFFICE=<그 앱> cargo test --lib -- --ignored pptx_save_leaves_the_history_alone`
#[test]
#[ignore = "needs the patched sd library"]
fn pptx_save_leaves_the_history_alone() {
    in_child(
        "engine_tests::pptx_save_leaves_the_history_alone",
        pptx_save_history,
    );
}

/// A1의 첫 구간 글꼴을 같은 셀 서식을 쓰는 숫자 C3에 적용하면 안 된다.
fn xlsx_cell_font(app: &Path, root: &Path) {
    use std::io::{Cursor, Read, Write};
    use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

    let mut office = start(app, root);
    let blank = agent::blank(&mut office, "xlsx").unwrap();
    let mut source = ZipArchive::new(Cursor::new(blank)).unwrap();
    let mut book = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..source.len() {
        let entry = source.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        let body = match name.as_str() {
            "xl/styles.xml" => {
                r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
                <fonts count="3"><font><name val="Arial"/></font><font><name val="Calibri"/></font><font><name val="Malgun Gothic"/></font></fonts>
                <cellStyleXfs count="1"><xf fontId="0"/></cellStyleXfs>
                <cellXfs count="3"><xf fontId="0" xfId="0"/><xf fontId="1" xfId="0" applyFont="1"/><xf fontId="2" xfId="0" applyFont="1"/></cellXfs>
                </styleSheet>"#
            }
            "xl/worksheets/sheet1.xml" => {
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
                <sheetData>
                <row r="1"><c r="A1" s="2" t="inlineStr"><is>
                <r><rPr><rFont val="Calibri"/></rPr><t>한글</t></r>
                <r><rPr><rFont val="Arial"/><b/></rPr><t>ABC</t></r></is></c></row>
                <row r="2"><c r="B2" s="1" t="inlineStr"><is><t>서울</t></is></c></row>
                <row r="3"><c r="C3" s="2"><v>42</v></c></row>
                </sheetData>
                </worksheet>"#
            }
            _ => {
                book.raw_copy_file(entry).unwrap();
                continue;
            }
        };
        book.start_file(name, SimpleFileOptions::default()).unwrap();
        book.write_all(body.as_bytes()).unwrap();
    }
    let bytes = book.finish().unwrap().into_inner();
    let (key, _) = office.open(&bytes, "글꼴.xlsx").unwrap();
    let saved = office.export(key, "xlsx").unwrap();
    office.close(key);
    let mut archive = ZipArchive::new(Cursor::new(saved)).unwrap();
    let mut xml = |name: &str| {
        let mut data = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut data)
            .unwrap();
        data
    };
    let sheet = xml("xl/worksheets/sheet1.xml");
    let styles = xml("xl/styles.xml");
    let index = |tag: &str, attr: &str| {
        tag.split_once('>')
            .unwrap()
            .0
            .split_once(attr)
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    let font_name = |cell: &str| {
        let style = index(
            sheet.split_once(&format!(r#"<c r="{cell}""#)).unwrap().1,
            " s=\"",
        );
        let xf = styles
            .split_once("<cellXfs")
            .unwrap()
            .1
            .split("<xf ")
            .nth(style + 1)
            .unwrap();
        let font = index(xf, "fontId=\"");
        styles
            .split("<font>")
            .nth(font + 1)
            .unwrap()
            .split("</font>")
            .next()
            .unwrap()
    };
    for (cell, face) in [("B2", "Calibri"), ("C3", "Malgun Gothic")] {
        let record = font_name(cell);
        assert!(
            record.contains(&format!(r#"<name val="{face}""#)),
            "{cell} {record}"
        );
    }
    let runs = xml("xl/sharedStrings.xml");
    let korean = runs
        .split_once("한글")
        .unwrap()
        .0
        .rsplit_once("<r>")
        .unwrap()
        .1;
    assert!(korean.contains(r#"<rFont val="Calibri""#), "{korean}");
}

#[test]
#[ignore = "고친 scfilt 라이브러리가 필요하다"]
fn xlsx_save_keeps_korean_cell_font() {
    in_child(
        "engine_tests::xlsx_save_keeps_korean_cell_font",
        xlsx_cell_font,
    );
}
