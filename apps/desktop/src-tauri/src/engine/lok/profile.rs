//! 엔진 전용 사용자 프로필. 남의 문서를 여는 곳이라 매크로 실행·외부 링크 갱신·새 판 확인
//! (네트워크)을 시작 전에 끈다. 프로필은 우리만 쓰므로 시작할 때마다 다시 적는다.

use std::fs;
use std::io;
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;

/// (설정 노드, 속성, 값)
pub(super) const SETTINGS: [(&str, &str, &str); 9] = [
    // 보기 화면에 맞춤법 물결선을 긋지 않는다.
    (
        "/org.openoffice.Office.Linguistic/SpellChecking",
        "IsSpellAuto",
        "false",
    ),
    (
        "/org.openoffice.Office.Common/Security/Scripting",
        "DisableMacrosExecution",
        "true",
    ),
    (
        "/org.openoffice.Office.Common/Security/Scripting",
        "MacroSecurityLevel",
        "3",
    ),
    (
        "/org.openoffice.Office.Common/Security/Scripting",
        "BlockUntrustedRefererLinks",
        "true",
    ),
    ("/org.openoffice.Office.Writer/Content/Update", "Link", "0"),
    ("/org.openoffice.Office.Calc/Content/Update", "Link", "1"),
    (
        "/org.openoffice.Office.Jobs/Jobs/org.openoffice.Office.Jobs:Job['UpdateCheck']/Arguments",
        "AutoCheckEnabled",
        "false",
    ),
    ("/org.openoffice.Office.Common/Misc", "CrashReport", "false"),
    // 에이전트의 한 쓰기가 칸마다 한 단계를 남긴다 — 변경 카드가 통째로 되돌릴 수 있게.
    ("/org.openoffice.Office.Common/Undo", "Steps", "1000"),
];

/// 화면 없는 LibreOffice는 글꼴을 fontconfig로 찾는데 macOS 배포본에는 설정 파일이 없어
/// 한글이 네모로 나온다. 시스템·사용자 글꼴 폴더와 묶음 글꼴을 적은 설정을 만든다.
/// 돌려주는 경로를 엔진을 올리기 전에 `FONTCONFIG_FILE`로 지정한다.
#[cfg(not(windows))]
pub fn write_font_config(data: &Path, app: &Path) -> io::Result<PathBuf> {
    let escape = |path: &Path| {
        path.to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let config = data.join("fonts.conf");
    fs::create_dir_all(data)?;
    fs::write(
        &config,
        format!(
            "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n\
             <dir>/System/Library/Fonts</dir>\n<dir>/Library/Fonts</dir>\n<dir>~/Library/Fonts</dir>\n\
             <dir>{}</dir>\n<cachedir>{}</cachedir>\n</fontconfig>\n",
            escape(&app.join("Contents/Resources/fonts")),
            escape(&data.join("fc-cache")),
        ),
    )?;
    Ok(config)
}

/// 도우미에 주는 환경 변수. Windows의 LibreOffice는 글 문서를 열 때마다 기본 프린터를 조회하는데,
/// 답하지 않는 네트워크 프린터면 여는 일이 수십 초 막히고 배치도 프린터에 따라 달라진다. 인쇄는
/// 앱이 PDF로 하므로 엔진은 프린터를 보지 않게 한다.
#[cfg(windows)]
pub const ENVS: &[(&str, &str)] = &[("SAL_DISABLE_PRINTERLIST", "1")];
#[cfg(not(windows))]
pub const ENVS: &[(&str, &str)] = &[];

pub fn write(profile: &Path) -> io::Result<()> {
    let user = profile.join("user");
    fs::create_dir_all(&user)?;
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<oor:items xmlns:oor=\"http://openoffice.org/2001/registry\" \
         xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n",
    );
    for (path, name, value) in SETTINGS {
        // 작업(Job)의 인자는 형식을 적지 않으면 읽다가 멈춰 그 뒤 설정까지 모두 버려진다.
        let kind = if name == "AutoCheckEnabled" {
            " oor:type=\"xs:boolean\""
        } else {
            ""
        };
        xml.push_str(&format!(
            "<item oor:path=\"{path}\"><prop oor:name=\"{name}\" oor:op=\"fuse\"{kind}><value>{value}</value></prop></item>\n"
        ));
    }
    xml.push_str("</oor:items>\n");
    fs::write(user.join("registrymodifications.xcu"), xml)
}
