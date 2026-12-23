//! The measurer boundary. Layout never reads font files: the webview measures
//! with the same canvas that draws, so the width Rust lays out with is the width on screen.
//!
//! A font is the CSS `font` shorthand string (`italic 700 21.333px "Name", "Noto Sans KR", sans-serif`);
//! the same string goes to the draw side unchanged.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    /// Distance from the baseline up to the top of the line box, px.
    pub ascent: f64,
    /// Distance from the baseline down to the bottom of the line box, px.
    pub descent: f64,
}

pub trait Measurer {
    fn metrics(&self, css: &str) -> FontMetrics;
    /// Advance width of each piece in px. One call measures a whole batch for one font.
    fn widths(&self, css: &str, pieces: &[&str]) -> Vec<f64>;
}

/// Pixel size inside a CSS font shorthand (`... 21.333px ...`); 16 when absent.
pub fn css_size_px(css: &str) -> f64 {
    for tok in css.split_whitespace() {
        if let Some(n) = tok.strip_suffix("px") {
            if let Ok(v) = n.parse::<f64>() {
                return v;
            }
        }
    }
    16.0
}

/// Deterministic stand-in measurer: widths come from character classes, not from a font.
/// Used by Rust tests (no webview) and as a last resort when the JS measurer is missing.
/// Hangul/CJK are one em wide, which is what real Korean fonts do.
#[derive(Clone, Copy, Debug, Default)]
pub struct FixedMeasurer;

fn em_width(c: char) -> f64 {
    let u = c as u32;
    match c {
        '\u{0300}'..='\u{036F}' | '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}' => 0.0,
        ' ' => 0.28,
        '\t' => 0.28,
        'i' | 'j' | 'l' | '\'' | '|' | '!' | '.' | ',' | ':' | ';' => 0.28,
        'f' | 't' | 'r' | 'I' | '(' | ')' | '[' | ']' | '{' | '}' | '-' | '"' => 0.36,
        'm' | 'w' | 'M' | 'W' => 0.85,
        'A'..='Z' => 0.66,
        'a'..='z' => 0.52,
        '0'..='9' => 0.56,
        '\u{2010}'..='\u{2027}' => 0.36,
        _ if u < 0x80 => 0.55,
        // Arabic, Hebrew, Thai and other scripts: a middling advance.
        '\u{0590}'..='\u{08FF}' | '\u{0E00}'..='\u{0E7F}' => 0.5,
        _ => 1.0,
    }
}

impl Measurer for FixedMeasurer {
    fn metrics(&self, css: &str) -> FontMetrics {
        let s = css_size_px(css);
        FontMetrics {
            ascent: s * 0.95,
            descent: s * 0.25,
        }
    }

    fn widths(&self, css: &str, pieces: &[&str]) -> Vec<f64> {
        let s = css_size_px(css);
        let bold = css.contains(" 700 ") || css.starts_with("700 ") || css.contains("bold");
        pieces
            .iter()
            .map(|p| p.chars().map(em_width).sum::<f64>() * s * if bold { 1.04 } else { 1.0 })
            .collect()
    }
}

#[cfg(any(feature = "wasm", feature = "wasm-charts"))]
pub mod js {
    //! The webview measurer: a JS object with `metrics(css) -> [ascent, descent]` and
    //! `widths(css, pieces) -> Float32Array`, pieces joined by NUL (never valid in XML text).
    use super::{FontMetrics, Measurer};
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        pub type JsMeasurer;
        #[wasm_bindgen(method)]
        fn metrics(this: &JsMeasurer, css: &str) -> Vec<f32>;
        #[wasm_bindgen(method)]
        fn widths(this: &JsMeasurer, css: &str, joined: &str) -> Vec<f32>;
    }

    pub struct WebMeasurer<'a>(pub &'a JsMeasurer);

    impl Measurer for WebMeasurer<'_> {
        fn metrics(&self, css: &str) -> FontMetrics {
            let v = self.0.metrics(css);
            FontMetrics {
                ascent: v.first().copied().unwrap_or(0.0) as f64,
                descent: v.get(1).copied().unwrap_or(0.0) as f64,
            }
        }

        fn widths(&self, css: &str, pieces: &[&str]) -> Vec<f64> {
            let joined = pieces.join("\u{0}");
            let mut v: Vec<f64> = self
                .0
                .widths(css, &joined)
                .iter()
                .map(|&x| x as f64)
                .collect();
            v.resize(pieces.len(), 0.0);
            v
        }
    }
}
