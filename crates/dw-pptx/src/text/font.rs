//! Scripts, theme font slots and CSS font strings.
//!
//! The font Rust puts in a draw command is the font the webview measures with, so the
//! substitution rule lives here once: the requested face first, then the bundled Noto KR
//! face of the same kind (serif or sans), then the generic family.
use crate::model::theme::{FontSet, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Script {
    Latin,
    /// Hangul, kana, Han, full-width forms and CJK punctuation.
    EastAsian,
    /// Arabic, Hebrew, Thai, Indic: the `cs` font slot.
    Complex,
}

pub fn is_hangul(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7AF | 0xD7B0..=0xD7FF)
}

/// Han, kana, and the CJK symbol/full-width blocks (not Hangul).
pub fn is_ideographic(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x303F | 0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

/// Letters of the scripts drawn with the Latin font slot (Latin, Greek, Cyrillic, Armenian, Latin extended).
pub fn is_latin_like(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c as u32,
            0xAA | 0xB5 | 0xBA | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x58F | 0x1E00..=0x1FFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF)
}

pub fn is_complex(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0x0900..=0x0DFF | 0x0E00..=0x0FFF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// `Some(script)` for a character that decides a script, `None` for neutral ones
/// (spaces, digits, ASCII punctuation): those follow the neighbour.
pub fn strong_script(c: char) -> Option<Script> {
    if is_hangul(c) || is_ideographic(c) {
        Some(Script::EastAsian)
    } else if is_complex(c) {
        Some(Script::Complex)
    } else if is_latin_like(c) {
        Some(Script::Latin)
    } else {
        None
    }
}

/// Theme font token (`+mj-lt`, `+mn-ea`, ...) → the theme's typeface; other names unchanged.
fn theme_slot<'a>(theme: &'a Theme, token: &str, lang: &str) -> Option<&'a str> {
    let (set, slot): (&FontSet, &str) = if let Some(s) = token.strip_prefix("+mj-") {
        (&theme.fonts.major, s)
    } else {
        let s = token.strip_prefix("+mn-")?;
        (&theme.fonts.minor, s)
    };
    let v = match slot {
        "lt" => &set.latin,
        "ea" => &set.ea,
        "cs" => &set.cs,
        _ => return None,
    };
    if !v.is_empty() {
        return Some(v.as_str());
    }
    if slot == "ea" {
        let script = match lang.get(..2) {
            Some("ko") => "Hang",
            Some("ja") => "Jpan",
            Some("zh") => {
                if lang.contains("TW") || lang.contains("HK") || lang.contains("Hant") {
                    "Hant"
                } else {
                    "Hans"
                }
            }
            _ => "Hang",
        };
        if let Some((_, f)) = set.scripts.iter().find(|(s, _)| s == script) {
            return Some(f.as_str());
        }
    }
    None
}

/// Typeface for one script slot: the run's own name (resolving theme tokens), else the theme's
/// minor font for that slot, else a stock name.
pub fn typeface(
    theme: &Theme,
    script: Script,
    latin: Option<&str>,
    ea: Option<&str>,
    cs: Option<&str>,
    lang: &str,
) -> String {
    let (own, tok, stock) = match script {
        Script::Latin => (latin, "+mn-lt", "Calibri"),
        Script::EastAsian => (ea, "+mn-ea", "Malgun Gothic"),
        Script::Complex => (cs, "+mn-cs", "Arial"),
    };
    let named = |n: &str| -> Option<String> {
        if n.is_empty() {
            None
        } else if n.starts_with('+') {
            theme_slot(theme, n, lang)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            Some(n.to_string())
        }
    };
    own.and_then(named)
        .or_else(|| theme_slot(theme, tok, lang).map(str::to_string))
        .unwrap_or_else(|| stock.to_string())
}

/// Serif by name (the same kind of rule the current engine used).
pub fn is_serif(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if n.contains("sans") || n.contains("gothic") || n.contains("고딕") || n.contains("돋움") {
        return false;
    }
    [
        "serif",
        "myeongjo",
        "batang",
        "명조",
        "바탕",
        "times",
        "georgia",
        "mincho",
        "song",
        "ming",
        "garamond",
        "palatino",
        "cambria",
        "book antiqua",
        "century",
        "고운바탕",
        "궁서",
    ]
    .iter()
    .any(|k| n.contains(k))
}

fn quote(name: &str) -> String {
    let mut s = String::with_capacity(name.len() + 2);
    s.push('"');
    for c in name.chars() {
        if c == '"' || c == '\\' {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

/// CSS `font` shorthand with the substitution chain. `size_px` is printed with 3 decimals trimmed.
pub fn css_font(family: &str, script: Script, size_px: f64, bold: bool, italic: bool) -> String {
    let serif = is_serif(family);
    let mut s = String::new();
    if italic {
        s.push_str("italic ");
    }
    s.push_str(if bold { "700 " } else { "400 " });
    super::json::n(&mut s, size_px);
    s.push_str("px ");
    s.push_str(&quote(family));
    match script {
        Script::Complex => s.push_str(if serif { ", serif" } else { ", sans-serif" }),
        _ => {
            s.push_str(if serif {
                ", \"Noto Serif KR\", serif"
            } else {
                ", \"Noto Sans KR\", sans-serif"
            });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serif_by_name() {
        assert!(is_serif("바탕"));
        assert!(is_serif("Georgia"));
        assert!(!is_serif("맑은 고딕"));
        assert!(!is_serif("Noto Sans KR"));
    }

    #[test]
    fn css_string_substitutes() {
        let c = css_font("바탕", Script::EastAsian, 21.3333333, true, true);
        assert_eq!(c, "italic 700 21.333px \"바탕\", \"Noto Serif KR\", serif");
    }

    #[test]
    fn scripts() {
        assert_eq!(strong_script('가'), Some(Script::EastAsian));
        assert_eq!(strong_script('a'), Some(Script::Latin));
        assert_eq!(strong_script('أ'), Some(Script::Complex));
        assert_eq!(strong_script(' '), None);
        assert_eq!(strong_script('1'), None);
    }
}
