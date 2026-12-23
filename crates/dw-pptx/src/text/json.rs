//! Compact JSON for laid-out text, the shape the webview draws from. Hand-written so the wasm
//! does not carry serde; numbers are rounded to 3 decimals.
use super::layout::{GlyphRun, LaidOutBody, Line};
use super::slide::TextBox;
use crate::color::Rgba;

pub(crate) fn s(out: &mut String, v: &str) {
    out.push('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Decimal with up to 3 fraction digits, integer arithmetic only (float `Display` is large in wasm).
pub(crate) fn n(out: &mut String, v: f64) {
    if !v.is_finite() {
        out.push('0');
        return;
    }
    let scaled = (v.abs() * 1000.0 + 0.5) as u64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    if v < 0.0 {
        out.push('-');
    }
    push_u64(out, scaled / 1000);
    let frac = scaled % 1000;
    if frac != 0 {
        out.push('.');
        let mut digits = [
            b'0' + (frac / 100) as u8,
            b'0' + (frac / 10 % 10) as u8,
            b'0' + (frac % 10) as u8,
        ];
        let mut len = 3;
        while len > 1 && digits[len - 1] == b'0' {
            len -= 1;
        }
        for d in digits.iter_mut().take(len) {
            out.push(*d as char);
        }
    }
}

fn push_u64(out: &mut String, mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for b in &buf[i..] {
        out.push(*b as char);
    }
}

fn opt_s(out: &mut String, v: &Option<String>) {
    match v {
        Some(x) => s(out, x),
        None => out.push_str("null"),
    }
}

fn rgb(out: &mut String, c: Rgba) {
    s(out, &c.hex());
}

fn run(out: &mut String, r: &GlyphRun) {
    out.push_str("{\"t\":");
    s(out, &r.text);
    out.push_str(",\"x\":");
    n(out, r.x);
    out.push_str(",\"w\":");
    n(out, r.width);
    out.push_str(",\"f\":");
    s(out, &r.font);
    out.push_str(",\"s\":");
    n(out, r.size_px);
    out.push_str(",\"c\":");
    rgb(out, r.color);
    out.push_str(",\"a\":");
    n(out, r.color.a as f64 / 255.0);
    out.push_str(&format!(",\"rtl\":{}", r.rtl as u8));
    out.push_str(",\"ls\":");
    n(out, r.letter_spacing);
    out.push_str(&format!(",\"k\":{}", r.kerning as u8));
    out.push_str(",\"u\":");
    opt_s(out, &r.underline);
    out.push_str(",\"st\":");
    opt_s(out, &r.strike);
    out.push_str(",\"hl\":");
    match r.highlight {
        Some(h) => rgb(out, h),
        None => out.push_str("null"),
    }
    out.push_str(",\"rise\":");
    n(out, r.rise);
    out.push_str(",\"o\":");
    match r.outline {
        Some(w) => n(out, w),
        None => out.push_str("null"),
    }
    out.push_str(&format!(
        ",\"up\":{},\"bu\":{}",
        r.upright as u8, r.bullet as u8
    ));
    out.push_str(",\"img\":");
    opt_s(out, &r.image);
    out.push('}');
}

fn line(out: &mut String, l: &Line) {
    out.push_str(&format!("{{\"p\":{},\"y\":", l.para));
    n(out, l.y);
    out.push_str(",\"b\":");
    n(out, l.baseline);
    out.push_str(",\"h\":");
    n(out, l.height);
    out.push_str(",\"x\":");
    n(out, l.x);
    out.push_str(",\"w\":");
    n(out, l.width);
    out.push_str(",\"t\":");
    s(out, &l.text);
    out.push_str(",\"r\":[");
    for (i, r) in l.runs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        run(out, r);
    }
    out.push_str("]}");
}

pub fn body(out: &mut String, b: &LaidOutBody) {
    out.push_str("{\"w\":");
    n(out, b.width);
    out.push_str(",\"h\":");
    n(out, b.height);
    out.push_str(&format!(",\"rot\":{},\"ins\":[", b.rotation));
    for (i, v) in b.inset.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        n(out, *v);
    }
    out.push_str("],\"th\":");
    n(out, b.text_height);
    out.push_str(&format!(",\"ov\":{},\"fs\":", b.overflow as u8));
    n(out, b.font_scale);
    out.push_str(",\"fit\":");
    n(out, b.fit_height);
    out.push_str(",\"lines\":[");
    for (i, l) in b.lines.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        line(out, l);
    }
    out.push_str("]}");
}

/// `[{id, name, ph, fb, rect:[x,y,w,h,rotDeg,flipH,flipV], body}]`
pub fn boxes(list: &[TextBox]) -> String {
    let mut out = String::from("[");
    for (i, b) in list.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"id\":{},\"name\":", b.shape_id));
        s(&mut out, &b.name);
        out.push_str(",\"ph\":");
        opt_s(&mut out, &b.placeholder);
        out.push_str(&format!(",\"fb\":{},\"rect\":[", b.fallback as u8));
        for (k, v) in [b.rect.x, b.rect.y, b.rect.w, b.rect.h, b.rect.rot_deg]
            .iter()
            .enumerate()
        {
            if k > 0 {
                out.push(',');
            }
            n(&mut out, *v);
        }
        out.push_str(&format!(
            ",{},{}],\"body\":",
            b.rect.flip_h as u8, b.rect.flip_v as u8
        ));
        body(&mut out, &b.body);
        out.push('}');
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_strings() {
        let mut o = String::new();
        n(&mut o, 1.0);
        o.push(' ');
        n(&mut o, 1.23456);
        o.push(' ');
        n(&mut o, -0.0004);
        o.push(' ');
        s(&mut o, "a\"b\n");
        assert_eq!(o, "1 1.235 0 \"a\\\"b\\n\"");
        let mut o = String::new();
        n(&mut o, -12.5);
        o.push(' ');
        n(&mut o, 0.05);
        assert_eq!(o, "-12.5 0.05");
    }
}
