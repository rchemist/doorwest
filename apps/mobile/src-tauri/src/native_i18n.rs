//! 네이티브 오류 문구의 8개 언어 표(ko·en 외).
//!
//! 웹 화면은 10개 언어를 쓰지만 네이티브(Rust `user_err`)는 ko/en 둘뿐이었다.
//! 이 모듈은 저장된 앱 언어 코드(`set_app_locale`이 `applocale`에 적어 둔 값,
//! 없으면 시스템 언어)가 ko면 ko, en이면 en, 그 밖 8개 언어(ja·zh-Hans·zh-Hant·
//! es·fr·de·pt·vi)면 ko 문자열을 키로 한 정적 표에서 찾아 돌려주고, 표에 없거나
//! 모르는 언어면 en을 돌려준다. ko 출력은 기존 바이트 그대로다.

/// 언어 코드를 `ko|en|ja|zh-hans|zh-hant|es|fr|de|pt|vi` 중 하나로 맞춘다.
/// 지역·인코딩 꼬리(`zh-Hans`, `zh_CN.UTF-8`, `pt-BR`)를 받아들인다.
/// 모르는 코드는 `"en"`이다.
pub fn norm_lang(code: &str) -> &'static str {
    let c = code.trim().to_lowercase();
    let c = c.split(['.', '@']).next().unwrap_or("");
    let c = c.replace('_', "-");
    let c = c.as_str();
    if c.starts_with("ko") {
        "ko"
    } else if c.starts_with("ja") {
        "ja"
    } else if c.starts_with("zh-hant") || c == "zh-tw" || c == "zh-hk" || c == "zh-mo" {
        "zh-hant"
    } else if c.starts_with("zh") {
        "zh-hans"
    } else if c.starts_with("es") {
        "es"
    } else if c.starts_with("fr") {
        "fr"
    } else if c.starts_with("de") {
        "de"
    } else if c.starts_with("pt") {
        "pt"
    } else if c.starts_with("vi") {
        "vi"
    } else {
        "en"
    }
}

/// `(언어, ko)` → 번역. ko 키는 `lib.rs`의 `user_err(ko, …)` 첫 인자와 바이트 단위로 같다.
fn lookup(lang: &str, ko: &str) -> Option<&'static str> {
    Some(match (lang, ko) {
        ("ja", "파일 이름이 올바르지 않습니다") => "このファイル名は正しくありません。",
        ("zh-hans", "파일 이름이 올바르지 않습니다") => "文件名无效。",
        ("zh-hant", "파일 이름이 올바르지 않습니다") => "檔案名稱無效。",
        ("es", "파일 이름이 올바르지 않습니다") => "Este nombre de archivo no es válido.",
        ("fr", "파일 이름이 올바르지 않습니다") => "Ce nom de fichier n'est pas valide.",
        ("de", "파일 이름이 올바르지 않습니다") => "Dieser Dateiname ist ungültig.",
        ("pt", "파일 이름이 올바르지 않습니다") => "Este nome de arquivo não é válido.",
        ("vi", "파일 이름이 올바르지 않습니다") => "Tên tệp này không hợp lệ.",
        ("ja", "문서를 찾을 수 없습니다") => "文書が見つかりません。",
        ("zh-hans", "문서를 찾을 수 없습니다") => "找不到该文档。",
        ("zh-hant", "문서를 찾을 수 없습니다") => "找不到該文件。",
        ("es", "문서를 찾을 수 없습니다") => "No se encuentra el documento.",
        ("fr", "문서를 찾을 수 없습니다") => "Document introuvable.",
        ("de", "문서를 찾을 수 없습니다") => "Das Dokument wurde nicht gefunden.",
        ("pt", "문서를 찾을 수 없습니다") => "Documento não encontrado.",
        ("vi", "문서를 찾을 수 없습니다") => "Không tìm thấy tài liệu.",
        ("ja", "문서를 찾지 못했습니다") => "文書が見つかりませんでした。",
        ("zh-hans", "문서를 찾지 못했습니다") => "未能找到该文档。",
        ("zh-hant", "문서를 찾지 못했습니다") => "未能找到該文件。",
        ("es", "문서를 찾지 못했습니다") => "No se pudo encontrar el documento.",
        ("fr", "문서를 찾지 못했습니다") => "Impossible de trouver le document.",
        ("de", "문서를 찾지 못했습니다") => "Das Dokument konnte nicht gefunden werden.",
        ("pt", "문서를 찾지 못했습니다") => "Não foi possível encontrar o documento.",
        ("vi", "문서를 찾지 못했습니다") => "Không thể tìm thấy tài liệu.",
        ("ja", "문서 번호가 올바르지 않습니다") => "この文書IDは正しくありません。",
        ("zh-hans", "문서 번호가 올바르지 않습니다") => "文档编号无效。",
        ("zh-hant", "문서 번호가 올바르지 않습니다") => "文件編號無效。",
        ("es", "문서 번호가 올바르지 않습니다") => "Este ID de documento no es válido.",
        ("fr", "문서 번호가 올바르지 않습니다") => "Cet identifiant de document n'est pas valide.",
        ("de", "문서 번호가 올바르지 않습니다") => "Diese Dokument-ID ist ungültig.",
        ("pt", "문서 번호가 올바르지 않습니다") => "Este ID de documento não é válido.",
        ("vi", "문서 번호가 올바르지 않습니다") => "ID tài liệu này không hợp lệ.",
        ("ja", "날짜 형식이 아닙니다") => "日付の形式が正しくありません。",
        ("zh-hans", "날짜 형식이 아닙니다") => "日期格式无效。",
        ("zh-hant", "날짜 형식이 아닙니다") => "日期格式無效。",
        ("es", "날짜 형식이 아닙니다") => "El formato de fecha no es válido.",
        ("fr", "날짜 형식이 아닙니다") => "Le format de date n'est pas valide.",
        ("de", "날짜 형식이 아닙니다") => "Das Datumsformat ist ungültig.",
        ("pt", "날짜 형식이 아닙니다") => "O formato de data não é válido.",
        ("vi", "날짜 형식이 아닙니다") => "Định dạng ngày không hợp lệ.",
        ("ja", "스캔 파일이 아닙니다") => "スキャンしたファイルではありません。",
        ("zh-hans", "스캔 파일이 아닙니다") => "这不是扫描文件。",
        ("zh-hant", "스캔 파일이 아닙니다") => "這不是掃描檔案。",
        ("es", "스캔 파일이 아닙니다") => "Esto no es un archivo escaneado.",
        ("fr", "스캔 파일이 아닙니다") => "Ceci n'est pas un fichier numérisé.",
        ("de", "스캔 파일이 아닙니다") => "Dies ist keine gescannte Datei.",
        ("pt", "스캔 파일이 아닙니다") => "Isto não é um arquivo digitalizado.",
        ("vi", "스캔 파일이 아닙니다") => "Đây không phải là tệp quét.",
        ("ja", "보낼 파일이 아닙니다") => "送信するファイルではありません。",
        ("zh-hans", "보낼 파일이 아닙니다") => "这不是要发送的文件。",
        ("zh-hant", "보낼 파일이 아닙니다") => "這不是要傳送的檔案。",
        ("es", "보낼 파일이 아닙니다") => "Esto no es un archivo para enviar.",
        ("fr", "보낼 파일이 아닙니다") => "Ceci n'est pas un fichier à envoyer.",
        ("de", "보낼 파일이 아닙니다") => "Dies ist keine zu sendende Datei.",
        ("pt", "보낼 파일이 아닙니다") => "Isto não é um arquivo para enviar.",
        ("vi", "보낼 파일이 아닙니다") => "Đây không phải là tệp để gửi.",
        ("ja", "쪽을 잘라 내지 못했습니다") => "ページを切り取れませんでした。",
        ("zh-hans", "쪽을 잘라 내지 못했습니다") => "无法裁剪该页面。",
        ("zh-hant", "쪽을 잘라 내지 못했습니다") => "無法裁切該頁面。",
        ("es", "쪽을 잘라 내지 못했습니다") => "No se pudo recortar la página.",
        ("fr", "쪽을 잘라 내지 못했습니다") => "Impossible de recadrer la page.",
        ("de", "쪽을 잘라 내지 못했습니다") => "Die Seite konnte nicht zugeschnitten werden.",
        ("pt", "쪽을 잘라 내지 못했습니다") => "Não foi possível recortar a página.",
        ("vi", "쪽을 잘라 내지 못했습니다") => "Không thể cắt trang.",
        ("ja", "사진을 읽지 못했습니다") => "写真を読み込めませんでした。",
        ("zh-hans", "사진을 읽지 못했습니다") => "无法读取照片。",
        ("zh-hant", "사진을 읽지 못했습니다") => "無法讀取照片。",
        ("es", "사진을 읽지 못했습니다") => "No se pudo leer la foto.",
        ("fr", "사진을 읽지 못했습니다") => "Impossible de lire la photo.",
        ("de", "사진을 읽지 못했습니다") => "Das Foto konnte nicht gelesen werden.",
        ("pt", "사진을 읽지 못했습니다") => "Não foi possível ler a foto.",
        ("vi", "사진을 읽지 못했습니다") => "Không thể đọc ảnh.",
        ("ja", "카메라가 닫혔어요") => "カメラが閉じられました。",
        ("zh-hans", "카메라가 닫혔어요") => "相机已关闭。",
        ("zh-hant", "카메라가 닫혔어요") => "相機已關閉。",
        ("es", "카메라가 닫혔어요") => "La cámara está cerrada.",
        ("fr", "카메라가 닫혔어요") => "La caméra est fermée.",
        ("de", "카메라가 닫혔어요") => "Die Kamera ist geschlossen.",
        ("pt", "카메라가 닫혔어요") => "A câmera está fechada.",
        ("vi", "카메라가 닫혔어요") => "Máy ảnh đã đóng.",
        _ => return None,
    })
}

/// 언어 코드가 정해진 상태에서 문구를 고른다. `ko`면 ko 그대로, `en`·모르는
/// 언어면 en, 그 밖 8개 언어면 표에서 찾고 없으면 en이다.
pub fn pick_for(lang: &str, ko: &str, en: &str) -> String {
    match norm_lang(lang) {
        "ko" => ko.to_string(),
        "en" => en.to_string(),
        lang => lookup(lang, ko).unwrap_or(en).to_string(),
    }
}

/// 저장된 앱 언어 코드(없으면 시스템 언어)에 맞는 문구를 고른다.
pub fn pick(ko: &str, en: &str) -> String {
    pick_for(&crate::current_lang(), ko, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `#[cfg(test)]` 아래는 빼고 본문의 `user_err("ko", …)` 첫 인자를 뽑는다.
    fn lib_user_err_keys() -> Vec<String> {
        let src = include_str!("lib.rs");
        let body = src.split("#[cfg(test)]").next().unwrap_or(src);
        let mut out = Vec::new();
        let mut rest = body;
        while let Some(i) = rest.find("user_err(\"") {
            rest = &rest[i + "user_err(\"".len()..];
            let mut key = String::new();
            let mut chars = rest.chars();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '"' {
                    closed = true;
                    break;
                }
                key.push(c);
            }
            if closed {
                rest = chars.as_str();
                if !out.contains(&key) {
                    out.push(key);
                }
            } else {
                break;
            }
        }
        out
    }

    /// 표에 든 ko 키 목록(lookup arms와 한 곳에서 관리되도록 직접 나열).
    fn table_keys() -> Vec<&'static str> {
        vec![
            "파일 이름이 올바르지 않습니다",
            "문서를 찾을 수 없습니다",
            "문서를 찾지 못했습니다",
            "문서 번호가 올바르지 않습니다",
            "날짜 형식이 아닙니다",
            "스캔 파일이 아닙니다",
            "보낼 파일이 아닙니다",
            "쪽을 잘라 내지 못했습니다",
            "사진을 읽지 못했습니다",
            "카메라가 닫혔어요",
        ]
    }

    const LANGS8: [&str; 8] = ["ja", "zh-hans", "zh-hant", "es", "fr", "de", "pt", "vi"];

    #[test]
    fn table_covers_lib_user_err_keys() {
        let lib_keys = lib_user_err_keys();
        assert!(!lib_keys.is_empty(), "lib.rs에서 user_err 키를 못 찾았다");
        for k in &lib_keys {
            assert!(table_keys().contains(&k.as_str()), "표에 없는 lib.rs 키: {k}");
        }
        for k in table_keys() {
            assert!(lib_keys.contains(&k.to_string()), "lib.rs에 없는 표 키: {k}");
        }
    }

    #[test]
    fn every_cell_is_nonempty() {
        for lang in LANGS8 {
            for ko in table_keys() {
                let v = lookup(lang, ko).unwrap_or_else(|| panic!("빈 칸: {lang} / {ko}"));
                assert!(!v.trim().is_empty(), "빈 칸: {lang} / {ko}");
                // ko 원문과 같은 값이면 번역이 빠진 것이다.
                assert_ne!(v, ko, "미번역: {lang} / {ko}");
            }
        }
    }

    #[test]
    fn unknown_language_falls_back_to_en() {
        for unknown in ["", "ru", "xx", "th"] {
            assert_eq!(pick_for(unknown, "가", "b"), "b", "{unknown}");
        }
        // 전체 코드 꼬리도 받아들인다.
        assert_eq!(pick_for("zh-Hans", "파일 이름이 올바르지 않습니다", "en"), "文件名无效。");
        assert_eq!(pick_for("zh_CN.UTF-8", "파일 이름이 올바르지 않습니다", "en"), "文件名无效。");
        assert_eq!(pick_for("pt-BR", "파일 이름이 올바르지 않습니다", "en"), "Este nome de arquivo não é válido.");
        assert_eq!(pick_for("KO-kr", "가", "b"), "가");
        // 표에 없는 ko 키는 en으로.
        assert_eq!(pick_for("ja", "없는 문구", "fallback"), "fallback");
    }
}
