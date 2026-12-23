//! Bullets and automatic numbering (ECMA-376 §21.1.2.4 `a:buAutoNum`).

/// Numbering state across the paragraphs of one text body.
#[derive(Default)]
pub struct NumState {
    /// `(scheme, startAt, last number)` per level while a run of numbered paragraphs continues.
    levels: [Option<(String, Option<i64>, i64)>; 9],
}

impl NumState {
    /// Number for an auto-numbered paragraph at `lvl`. Paragraphs that carry the same scheme and
    /// `startAt` continue one run; a different scheme or `startAt` starts a new one.
    pub fn next(&mut self, lvl: usize, kind: &str, start_at: Option<i64>) -> i64 {
        let lvl = lvl.min(8);
        for l in self.levels.iter_mut().skip(lvl + 1) {
            *l = None;
        }
        let n = match &self.levels[lvl] {
            Some((k, s, n)) if k == kind && *s == start_at => n + 1,
            _ => start_at.unwrap_or(1),
        };
        self.levels[lvl] = Some((kind.to_string(), start_at, n));
        n
    }

    /// A paragraph at `lvl` without auto numbering ends the run at that level and below.
    pub fn reset(&mut self, lvl: usize) {
        for l in self.levels.iter_mut().skip(lvl.min(8)) {
            *l = None;
        }
    }
}

fn alpha(n: i64, upper: bool) -> String {
    // a..z, aa..zz, aaa.. (the way PowerPoint repeats letters)
    let n = n.max(1) - 1;
    let ch = (b'a' + (n % 26) as u8) as char;
    let reps = (n / 26 + 1) as usize;
    let s: String = std::iter::repeat_n(ch, reps).collect();
    if upper {
        s.to_ascii_uppercase()
    } else {
        s
    }
}

fn roman(mut n: i64, upper: bool) -> String {
    if n <= 0 || n >= 4000 {
        return n.to_string();
    }
    let t = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in t {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper {
        s.to_ascii_uppercase()
    } else {
        s
    }
}

fn circled(n: i64) -> String {
    match n {
        1..=20 => char::from_u32(0x2460 + (n as u32 - 1)).unwrap().to_string(),
        21..=35 => char::from_u32(0x3251 + (n as u32 - 21))
            .unwrap()
            .to_string(),
        36..=50 => char::from_u32(0x32B1 + (n as u32 - 36))
            .unwrap()
            .to_string(),
        _ => n.to_string(),
    }
}

/// The label text of number `n` in scheme `kind` (`arabicPeriod`, `alphaLcParenR`, ...).
pub fn label(kind: &str, n: i64) -> String {
    let (body, suffix): (String, &str) = if let Some(base) = kind.strip_suffix("ParenBoth") {
        (base_label(base, n), ")")
    } else if let Some(base) = kind.strip_suffix("ParenR") {
        (base_label(base, n), ")")
    } else if let Some(base) = kind.strip_suffix("Period") {
        (base_label(base, n), ".")
    } else if let Some(base) = kind.strip_suffix("Plain") {
        (base_label(base, n), "")
    } else {
        (base_label(kind, n), ".")
    };
    if kind.ends_with("ParenBoth") {
        format!("({body}{suffix}")
    } else {
        format!("{body}{suffix}")
    }
}

fn base_label(base: &str, n: i64) -> String {
    match base {
        "arabic" | "arabicDb" | "arabic1Minus" | "arabic2Minus" => n.to_string(),
        "alphaLc" => alpha(n, false),
        "alphaUc" => alpha(n, true),
        "romanLc" => roman(n, false),
        "romanUc" => roman(n, true),
        "circleNumDb" | "circleNumWd" | "circleNumWdBlack" | "circleNumWdWhite" => circled(n),
        // East Asian schemes: Korean numbering (ea1JpnKor) uses ASCII digits in PowerPoint's UI.
        _ => n.to_string(),
    }
}

/// Bullet characters typed in symbol fonts, mapped to Unicode (the webview has no Wingdings).
pub fn symbol_char(font: &str, ch: &str) -> String {
    let f = font.to_ascii_lowercase();
    let c = match ch.chars().next() {
        Some(c) if ch.chars().count() == 1 => c,
        _ => return ch.to_string(),
    };
    let u = c as u32;
    let private = (0xF020..=0xF0FF).contains(&u);
    let code = if private { u - 0xF000 } else { u };
    if f.contains("wingdings 2") || f.contains("wingdings 3") {
        return match code {
            0x50 => "\u{25A0}",
            _ => "\u{2022}",
        }
        .to_string();
    }
    if f.contains("wingdings") {
        let m = match code {
            0x6C => "\u{25CF}", // l
            0x6E => "\u{25A0}", // n
            0x71 => "\u{2751}", // q
            0x75 => "\u{25C6}", // u
            0x76 => "\u{2756}", // v
            0x77 => "\u{2B25}", // w
            0xA7 => "\u{25AA}", // §
            0xFC => "\u{2713}", // ü
            0xD8 => "\u{27A2}", // Ø
            0xE8 => "\u{2794}", // è
            0xB7 => "\u{2022}",
            0x6F => "\u{25A1}", // o
            0xA8 => "\u{25FB}",
            _ => "\u{2022}",
        };
        return m.to_string();
    }
    if f.contains("symbol") {
        let m = match code {
            0xB7 => "\u{2022}",
            0xA7 => "\u{2663}",
            0xD8 => "\u{21D2}",
            _ => return ch.to_string(),
        };
        return m.to_string();
    }
    ch.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(label("arabicPeriod", 3), "3.");
        assert_eq!(label("alphaLcParenR", 2), "b)");
        assert_eq!(label("alphaUcParenBoth", 27), "(AA)");
        assert_eq!(label("romanUcPeriod", 4), "IV.");
        assert_eq!(label("romanLcPeriod", 9), "ix.");
        assert_eq!(label("circleNumDbPlain", 2), "\u{2461}");
        assert_eq!(label("arabicPlain", 7), "7");
    }

    #[test]
    fn counting_resets_per_level() {
        let mut s = NumState::default();
        assert_eq!(s.next(0, "arabicPeriod", None), 1);
        assert_eq!(s.next(0, "arabicPeriod", None), 2);
        assert_eq!(s.next(1, "arabicPeriod", None), 1);
        assert_eq!(s.next(1, "arabicPeriod", None), 2);
        assert_eq!(s.next(0, "arabicPeriod", None), 3);
        // the deeper run restarted
        assert_eq!(s.next(1, "arabicPeriod", None), 1);
        s.reset(0);
        assert_eq!(s.next(0, "arabicPeriod", Some(5)), 5);
        assert_eq!(s.next(0, "arabicPeriod", Some(5)), 6);
        // a different scheme at the same level starts over
        assert_eq!(s.next(0, "alphaLcPeriod", None), 1);
    }

    #[test]
    fn symbol_fonts() {
        assert_eq!(symbol_char("Wingdings", "\u{F0A7}"), "\u{25AA}");
        assert_eq!(symbol_char("Wingdings", "§"), "\u{25AA}");
        assert_eq!(symbol_char("Arial", "•"), "•");
    }
}
