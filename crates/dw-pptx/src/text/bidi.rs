//! Embedding levels for mixed-direction text (Unicode UAX #9, the implicit rules W1–W7, N1–N2,
//! I1–I2 without explicit embeddings or isolates, which slide text does not use). A small
//! own implementation: the general-purpose crate's tables cost 40 KiB of wasm.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    L,
    R,
    AL,
    EN,
    AN,
    ES,
    ET,
    CS,
    /// Whitespace and other neutrals.
    N,
}

fn class_of(c: char) -> Class {
    let u = c as u32;
    match u {
        0x30..=0x39 => Class::EN,
        0x660..=0x669 | 0x66B | 0x66C => Class::AN,
        0x6F0..=0x6F9 => Class::EN,
        0x2B | 0x2D => Class::ES,
        0x23..=0x25 | 0xA2..=0xA5 | 0xB0 | 0xB1 | 0x20A0..=0x20CF | 0x2030..=0x2034 | 0x66A => {
            Class::ET
        }
        0x2C | 0x2E | 0x2F | 0x3A | 0xA0 | 0x60C => Class::CS,
        0x590..=0x5FF | 0x7C0..=0x85F | 0xFB1D..=0xFB4F | 0x200F => Class::R,
        0x600..=0x7BF | 0x860..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Class::AL,
        _ => {
            if c.is_ascii_alphabetic() || (u > 0x7F && is_letter_like(c)) {
                Class::L
            } else {
                Class::N
            }
        }
    }
}

/// Non-ASCII characters that behave as strong left-to-right: everything that is not punctuation,
/// space or a symbol block we know of.
fn is_letter_like(c: char) -> bool {
    !matches!(c as u32,
        0x80..=0xBF | 0xD7 | 0xF7 | 0x2000..=0x206F | 0x2190..=0x2BFF | 0x3000..=0x3004 | 0x3008..=0x3020
        | 0xFE10..=0xFE1F | 0xFE30..=0xFE6F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}

/// Embedding level of every byte of `text` (all bytes of a character share its level).
pub fn levels(text: &str, base_rtl: bool) -> Vec<u8> {
    let base: u8 = base_rtl as u8;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut cls: Vec<Class> = chars.iter().map(|&(_, c)| class_of(c)).collect();
    // W2: EN after AL becomes AN. W3: AL becomes R. (W1 NSM: marks follow the previous class.)
    let mut last_strong = if base_rtl { Class::R } else { Class::L };
    for i in 0..cls.len() {
        if i > 0 && matches!(chars[i].1 as u32, 0x300..=0x36F | 0x64B..=0x65F | 0x5B0..=0x5C7) {
            cls[i] = cls[i - 1]; // W1: a combining mark follows the character before it
        }
        match cls[i] {
            Class::L | Class::R => last_strong = cls[i],
            Class::AL => last_strong = Class::AL,
            Class::EN if last_strong == Class::AL => cls[i] = Class::AN,
            _ => {}
        }
    }
    for c in cls.iter_mut() {
        if *c == Class::AL {
            *c = Class::R;
        }
    }
    // W4: a single separator between two numbers of the same kind joins them.
    for i in 1..cls.len().saturating_sub(1) {
        let (p, n) = (cls[i - 1], cls[i + 1]);
        match cls[i] {
            Class::ES if p == Class::EN && n == Class::EN => cls[i] = Class::EN,
            Class::CS if p == Class::EN && n == Class::EN => cls[i] = Class::EN,
            Class::CS if p == Class::AN && n == Class::AN => cls[i] = Class::AN,
            _ => {}
        }
    }
    // W5: terminators next to EN become EN. W6: remaining separators/terminators are neutral.
    let n = cls.len();
    let mut i = 0;
    while i < n {
        if cls[i] == Class::ET {
            let mut j = i;
            while j < n && cls[j] == Class::ET {
                j += 1;
            }
            let touches = (i > 0 && cls[i - 1] == Class::EN) || (j < n && cls[j] == Class::EN);
            for c in &mut cls[i..j] {
                *c = if touches { Class::EN } else { Class::N };
            }
            i = j;
        } else {
            i += 1;
        }
    }
    for c in cls.iter_mut() {
        if matches!(*c, Class::ES | Class::CS | Class::ET) {
            *c = Class::N;
        }
    }
    // W7: EN after strong L is L.
    let mut last = if base_rtl { Class::R } else { Class::L };
    for c in cls.iter_mut() {
        match *c {
            Class::L | Class::R => last = *c,
            Class::EN if last == Class::L => *c = Class::L,
            _ => {}
        }
    }
    // N1/N2: neutrals take the direction of the surrounding strong text (EN/AN count as R).
    let dir = |c: Class| match c {
        Class::L => Some(false),
        Class::R | Class::EN | Class::AN => Some(true),
        _ => None,
    };
    let mut resolved = cls.clone();
    let mut i = 0;
    while i < n {
        if cls[i] == Class::N {
            let mut j = i;
            while j < n && cls[j] == Class::N {
                j += 1;
            }
            let before = if i > 0 {
                dir(cls[i - 1])
            } else {
                Some(base_rtl)
            };
            let after = if j < n { dir(cls[j]) } else { Some(base_rtl) };
            let d = if before == after {
                before.unwrap_or(base_rtl)
            } else {
                base_rtl
            };
            for r in &mut resolved[i..j] {
                *r = if d { Class::R } else { Class::L };
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // I1/I2
    let mut out = vec![base; text.len()];
    for (k, &(start, c)) in chars.iter().enumerate() {
        let lv = match (base.is_multiple_of(2), resolved[k]) {
            (true, Class::R) => base + 1,
            (true, Class::AN) | (true, Class::EN) => base + 2,
            (false, Class::L) | (false, Class::EN) | (false, Class::AN) => base + 1,
            _ => base,
        };
        for b in &mut out[start..start + c.len_utf8()] {
            *b = lv;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lv(s: &str, rtl: bool) -> Vec<u8> {
        let l = levels(s, rtl);
        s.char_indices().map(|(i, _)| l[i]).collect()
    }

    #[test]
    fn ltr_text_stays_level_0() {
        assert_eq!(lv("abc 가나", false), vec![0; 6]);
    }

    #[test]
    fn hebrew_inside_ltr_is_level_1() {
        assert_eq!(lv("ab אב cd", false), vec![0, 0, 0, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn rtl_paragraph_with_korean_tail() {
        // Arabic (R), space between R and L resolves to the paragraph direction, Korean is L at level 2
        let l = lv("مر 한", true);
        assert_eq!(l, vec![1, 1, 1, 2]);
    }

    #[test]
    fn numbers_in_rtl_text_are_level_2() {
        assert_eq!(lv("אב 12", true), vec![1, 1, 1, 2, 2]);
        assert_eq!(lv("ab 12", false), vec![0, 0, 0, 0, 0]);
    }

    #[test]
    fn number_separators_join_digits() {
        assert_eq!(lv("א 1,5", true), vec![1, 1, 2, 2, 2]);
    }
}
