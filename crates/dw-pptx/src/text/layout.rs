//! Text body layout: atoms (style × script pieces) → tokens (break opportunities) → lines →
//! positioned glyph runs. Output is plain data in the text box's own pixel space (origin at
//! its top-left corner, 96 dpi); the draw side only has to place and `fillText` it.
use std::collections::{HashMap, VecDeque};

use super::bidi;
use super::bullet::{self, NumState};
use super::font::{css_font, is_hangul, is_ideographic, strong_script, typeface, Script};
use super::measure::{FontMetrics, Measurer};
use super::resolve::{
    body_style, para_style, run_style, Algn, Anchor, BodyStyle, Caps, LineSpacing, ParaStyle,
    RunStyle, TextEnv, Vert,
};
use crate::color::Rgba;
use crate::model::text::{Autofit, Bullet, Paragraph, RunKind, TextBody};

#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    pub text: String,
    /// Left edge in box space.
    pub x: f64,
    pub width: f64,
    /// CSS `font` shorthand: exactly the string the text was measured with.
    pub font: String,
    pub size_px: f64,
    pub color: Rgba,
    /// Draw with `direction = rtl`, anchored at `x` as the left edge.
    pub rtl: bool,
    pub letter_spacing: f64,
    pub kerning: bool,
    pub underline: Option<String>,
    pub strike: Option<String>,
    pub highlight: Option<Rgba>,
    /// Baseline shift up, px (superscript positive).
    pub rise: f64,
    /// Glyph outline width, px.
    pub outline: Option<f64>,
    /// Vertical text: draw this run un-rotated (CJK in `eaVert`, every character in stacked text).
    pub upright: bool,
    pub bullet: bool,
    /// Picture bullet: package part of the image (the run's `text` is empty).
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Index of the paragraph in the body.
    pub para: usize,
    /// Top of the line box.
    pub y: f64,
    pub baseline: f64,
    pub height: f64,
    /// Left edge of the line's content and its width (trailing spaces excluded).
    pub x: f64,
    pub width: f64,
    pub runs: Vec<GlyphRun>,
    /// The line's text in reading order (logical), trailing spaces trimmed, bullet excluded.
    pub text: String,
    pub first_in_para: bool,
    pub last_in_para: bool,
}

impl Line {}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidOutBody {
    pub lines: Vec<Line>,
    /// Box size the text was laid out in (`w`×`h`), in layout space.
    pub width: f64,
    pub height: f64,
    /// Rotation to apply around the box center when drawing: 0, 90 or 270 degrees.
    pub rotation: i32,
    /// Insets in layout space.
    pub inset: [f64; 4],
    /// Height of the text block (first line top to last line bottom).
    pub text_height: f64,
    /// Text block taller than the space inside the insets.
    pub overflow: bool,
    /// Autofit actually used.
    pub font_scale: f64,
    pub ln_spc_reduction: f64,
    /// Box height that would hold the text (for `spAutoFit`): text height plus insets.
    pub fit_height: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutOpts {
    /// When a `normAutofit` body still overflows with the file's stored scale (after an edit),
    /// recompute the shrink. Stored values are used as-is otherwise.
    pub refit: bool,
}

// ── atoms ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AtomKind {
    Text,
    Tab,
    Break,
}

struct Atom {
    kind: AtomKind,
    style: usize,
    font: String,
    /// Flat-text byte range.
    s: usize,
    e: usize,
}

struct Para {
    atoms: Vec<Atom>,
    styles: Vec<RunStyle>,
    /// Pixel size per style after autofit scaling, and the sizes used for sub/superscript.
    sizes: Vec<f64>,
    flat: String,
}

/// Font size after the autofit scale: whole points (PowerPoint rounds the scaled size), at least 1 pt.
pub fn scaled_pt(pt: f64, scale: f64) -> f64 {
    if (scale - 1.0).abs() < 1e-9 {
        pt
    } else {
        (pt * scale).round().max(1.0)
    }
}

/// Upper case for the scripts that have it and that decks use: ASCII, Latin-1, Greek, Cyrillic.
/// (The full Unicode case tables cost more wasm than the rest of the text engine's tables.)
fn upper(c: char) -> char {
    match c as u32 {
        0x61..=0x7A | 0xE0..=0xF6 | 0xF8..=0xFE => char::from_u32(c as u32 - 32).unwrap_or(c),
        0xFF => '\u{178}',
        0x3B1..=0x3C1 | 0x3C3..=0x3CB => char::from_u32(c as u32 - 32).unwrap_or(c),
        0x3C2 => '\u{3A3}',
        0x430..=0x44F => char::from_u32(c as u32 - 32).unwrap_or(c),
        0x450..=0x45F => char::from_u32(c as u32 - 80).unwrap_or(c),
        0x100..=0x17F
            if c as u32 % 2 == 1 && !matches!(c as u32, 0x131 | 0x138 | 0x149 | 0x17F) =>
        {
            char::from_u32(c as u32 - 1).unwrap_or(c)
        }
        _ => c,
    }
}

fn field_text(env: &TextEnv, kind: &str, cached: &str) -> String {
    match kind {
        "slidenum" => env
            .slide_number
            .map(|n| n.to_string())
            .unwrap_or_else(|| cached.to_string()),
        _ => cached.to_string(),
    }
}

fn build_para(env: &TextEnv, ps: &ParaStyle, para: &Paragraph, scale: f64) -> Para {
    let mut out = Para {
        atoms: Vec::new(),
        styles: Vec::new(),
        sizes: Vec::new(),
        flat: String::new(),
    };
    let mut last_script = Script::Latin;
    for run in &para.runs {
        let style = run_style(env, ps, run.props.as_ref());
        let mut size_pt = scaled_pt(style.size_pt, scale);
        if style.baseline != 0 {
            size_pt *= 2.0 / 3.0;
        }
        if style.caps == Caps::Small {
            size_pt *= 0.8;
        }
        let size_px = size_pt * 96.0 / 72.0;
        let sidx = out.styles.len();
        out.styles.push(style);
        out.sizes.push(size_px);
        let st = &out.styles[sidx];
        let text: String = match &run.kind {
            RunKind::Break => {
                let s = out.flat.len();
                out.flat.push('\n');
                out.atoms.push(Atom {
                    kind: AtomKind::Break,
                    style: sidx,
                    font: String::new(),
                    s,
                    e: s + 1,
                });
                continue;
            }
            RunKind::Text => run.text.clone(),
            RunKind::Field { kind } => field_text(env, kind, &run.text),
        };
        let text = if st.caps != Caps::None {
            text.chars().map(upper).collect()
        } else {
            text
        };
        let mut cur = String::new();
        let mut cur_script = last_script;
        let flush = |out: &mut Para, cur: &mut String, script: Script| {
            if cur.is_empty() {
                return;
            }
            let st = &out.styles[sidx];
            let family = typeface(
                env.theme,
                script,
                st.latin.as_deref(),
                st.ea.as_deref(),
                st.cs.as_deref(),
                &st.lang,
            );
            let font = css_font(&family, script, size_px, st.bold, st.italic);
            let s = out.flat.len();
            out.flat.push_str(cur);
            out.atoms.push(Atom {
                kind: AtomKind::Text,
                style: sidx,
                font,
                s,
                e: s + cur.len(),
            });
            cur.clear();
        };
        for c in text.chars() {
            if c == '\t' || c == '\n' || c == '\u{b}' {
                flush(&mut out, &mut cur, cur_script);
                let s = out.flat.len();
                out.flat.push(if c == '\t' { '\t' } else { '\n' });
                out.atoms.push(Atom {
                    kind: if c == '\t' {
                        AtomKind::Tab
                    } else {
                        AtomKind::Break
                    },
                    style: sidx,
                    font: String::new(),
                    s,
                    e: s + 1,
                });
                continue;
            }
            if c == '\r' || c == '\u{FEFF}' {
                continue;
            }
            let want = match strong_script(c) {
                Some(s) => s,
                None => {
                    if c.is_ascii() {
                        // ASCII neutrals use the Latin font, except spaces inside complex-script text.
                        if c == ' ' && cur_script == Script::Complex {
                            Script::Complex
                        } else {
                            Script::Latin
                        }
                    } else {
                        cur_script
                    }
                }
            };
            if want != cur_script {
                flush(&mut out, &mut cur, cur_script);
                cur_script = want;
            }
            cur.push(c);
        }
        flush(&mut out, &mut cur, cur_script);
        last_script = cur_script;
    }
    out
}

// ── tokens ───────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
struct Piece {
    atom: usize,
    s: usize,
    e: usize,
    w: f64,
    space: bool,
}

struct Token {
    /// Body pieces then trailing-space pieces.
    body: Vec<Piece>,
    tail: Vec<Piece>,
    /// A mandatory break follows (line feed / `a:br`).
    hard: bool,
    /// The token is a single character cut out of an over-long word.
    split: bool,
    /// Ends with an explicit line break (`a:br`), as opposed to the paragraph end.
    br: bool,
}

impl Token {
    fn body_w(&self) -> f64 {
        self.body.iter().map(|p| p.w).sum()
    }
    fn tail_w(&self) -> f64 {
        self.tail.iter().map(|p| p.w).sum()
    }
}

fn is_space(c: char) -> bool {
    c == ' ' || c == '\u{3000}' || c == '\u{00A0}' && false
}

/// Characters that may not start a line (closing punctuation, small kana, ...).
fn line_start_prohibited(c: char) -> bool {
    matches!(
        c,
        ')' | ']'
            | '}'
            | ','
            | '.'
            | ':'
            | ';'
            | '!'
            | '?'
            | '%'
            | '\''
            | '"'
            | '\u{2019}'
            | '\u{201D}'
            | '\u{2026}'
            | '\u{2025}'
            | '\u{00B0}'
            | '\u{2032}'
            | '\u{2033}'
            | '\u{3001}'
            | '\u{3002}'
            | '\u{FF0C}'
            | '\u{FF0E}'
            | '\u{FF1A}'
            | '\u{FF1B}'
            | '\u{FF01}'
            | '\u{FF1F}'
            | '\u{FF09}'
            | '\u{FF3D}'
            | '\u{FF5D}'
            | '\u{3009}'
            | '\u{300B}'
            | '\u{300D}'
            | '\u{300F}'
            | '\u{3011}'
            | '\u{3015}'
            | '\u{30FB}'
            | '\u{30FC}'
            | '\u{3005}'
            | '\u{3041}'
            | '\u{3043}'
            | '\u{3045}'
            | '\u{3047}'
            | '\u{3049}'
            | '\u{3063}'
            | '\u{3083}'
            | '\u{3085}'
            | '\u{3087}'
            | '\u{308E}'
            | '\u{30A1}'
            | '\u{30A3}'
            | '\u{30A5}'
            | '\u{30A7}'
            | '\u{30A9}'
            | '\u{30C3}'
            | '\u{30E3}'
            | '\u{30E5}'
            | '\u{30E7}'
            | '\u{30EE}'
    )
}

/// Characters that may not end a line (opening brackets and quotes).
fn line_end_prohibited(c: char) -> bool {
    matches!(
        c,
        '(' | '['
            | '{'
            | '\u{2018}'
            | '\u{201C}'
            | '\u{3008}'
            | '\u{300A}'
            | '\u{300C}'
            | '\u{300E}'
            | '\u{3010}'
            | '\u{3014}'
            | '\u{FF08}'
            | '\u{FF3B}'
            | '\u{FF5B}'
    )
}

fn can_hang(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | '\u{3001}' | '\u{3002}' | '\u{FF0C}' | '\u{FF0E}'
    )
}

fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1160..=0x11FF | 0x200D | 0xFE00..=0xFE0F | 0x20D0..=0x20FF | 0x3099..=0x309A)
}

/// May a line end between `a` and the next character `b`? A compact version of UAX #14 for the
/// text slides hold (Latin, digits, punctuation, CJK), plus the Korean rule: Hangul breaks only
/// at spaces (어절), never between syllables. Kept in the same safe direction as the full
/// algorithm: it never allows a break the standard forbids (see `tests/text_p3.rs`).
fn can_break(a: char, b: char, ps: &ParaStyle, stacked: bool) -> bool {
    if b == '\n' || is_combining(b) {
        return false;
    }
    if stacked {
        return true;
    }
    if a == '\n' || a == '\t' || b == '\t' || a == '\u{200B}' {
        return true;
    }
    if b == '\u{200B}' || a == '\u{00A0}' || b == '\u{00A0}' || a == '\u{2011}' || b == '\u{2011}' {
        return false;
    }
    if is_space(b) || line_start_prohibited(b) {
        return false;
    }
    if is_space(a) {
        return true;
    }
    // quotation marks glue to what is on either side (UAX #14 class QU)
    let quote = |c: char| {
        matches!(
            c,
            '"' | '\'' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}'
        )
    };
    if line_end_prohibited(a) || quote(a) || quote(b) {
        return false;
    }
    if is_hangul(a) || is_hangul(b) {
        return false;
    }
    if a == '\u{2014}' || b == '\u{2014}' {
        return true;
    }
    if matches!(a, '-' | '\u{2010}' | '\u{2013}') {
        return !b.is_ascii_digit();
    }
    let (ia, ib) = (is_ideographic(a), is_ideographic(b));
    if ia || ib {
        return !(ia && ib) || ps.ea_ln_brk;
    }
    ps.latin_ln_brk && a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric()
}

/// Break opportunities: byte offsets where a line may end, `(offset, mandatory)`; always ends
/// with `(flat.len(), true)`.
fn break_points(flat: &str, ps: &ParaStyle, stacked: bool) -> Vec<(usize, bool)> {
    // bit 0: a line may end here; bit 1: it must
    let mut flags = vec![0u8; flat.len() + 1];
    let mut prev: Option<char> = None;
    for (i, c) in flat.char_indices() {
        if let Some(p) = prev {
            if can_break(p, c, ps, stacked) {
                flags[i] |= 1;
            }
            if p == '\n' {
                flags[i] |= 3;
            }
        }
        prev = Some(c);
    }
    flags[flat.len()] |= 3;
    flags
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, f)| **f != 0)
        .map(|(i, f)| (i, f & 2 != 0))
        .collect()
}

/// Batch measure: widths for `(font, text)` requests, one measurer call per font.
fn measure_all(m: &dyn Measurer, reqs: &[(&str, &str)]) -> Vec<f64> {
    let mut by_font: HashMap<&str, (Vec<&str>, HashMap<&str, usize>)> = HashMap::new();
    for (f, t) in reqs {
        let e = by_font.entry(f).or_default();
        if !e.1.contains_key(t) {
            e.1.insert(t, e.0.len());
            e.0.push(t);
        }
    }
    let mut res: HashMap<&str, Vec<f64>> = HashMap::new();
    for (f, (pieces, _)) in &by_font {
        res.insert(f, m.widths(f, pieces));
    }
    reqs.iter()
        .map(|(f, t)| {
            let (_, idx) = &by_font[f];
            res[f].get(idx[t]).copied().unwrap_or(0.0)
        })
        .collect()
}

struct Measured<'a> {
    m: &'a dyn Measurer,
    metrics: HashMap<String, FontMetrics>,
}

impl Measured<'_> {
    fn metrics(&mut self, css: &str) -> FontMetrics {
        if let Some(v) = self.metrics.get(css) {
            return *v;
        }
        let v = self.m.metrics(css);
        self.metrics.insert(css.to_string(), v);
        v
    }
}

fn char_count(s: &str) -> usize {
    s.chars().filter(|c| !is_combining(*c)).count()
}

/// Cut `[s, e)` of the flat text into pieces along atom boundaries.
fn pieces_in(p: &Para, s: usize, e: usize, space: bool, out: &mut Vec<Piece>) {
    for (i, a) in p.atoms.iter().enumerate() {
        if a.e <= s {
            continue;
        }
        if a.s >= e {
            break;
        }
        if a.kind == AtomKind::Break {
            continue;
        }
        let ps = a.s.max(s);
        let pe = a.e.min(e);
        if ps < pe {
            out.push(Piece {
                atom: i,
                s: ps,
                e: pe,
                w: 0.0,
                space,
            });
        }
    }
}

fn tokenize(p: &Para, brk: &[(usize, bool)]) -> VecDeque<Token> {
    let mut toks = VecDeque::new();
    let mut start = 0;
    for &(end, hard) in brk {
        if end <= start {
            continue;
        }
        let mut text_end = end;
        if hard && p.flat[..end].ends_with('\n') {
            text_end -= 1;
        }
        let seg = &p.flat[start..text_end];
        let trimmed = seg.trim_end_matches(is_space);
        let body_end = start + trimmed.len();
        let mut body = Vec::new();
        let mut tail = Vec::new();
        pieces_in(p, start, body_end, false, &mut body);
        pieces_in(p, body_end, text_end, true, &mut tail);
        toks.push_back(Token {
            body,
            tail,
            hard,
            split: false,
            br: hard && text_end < end,
        });
        start = end;
    }
    toks
}

fn piece_width(p: &Para, st: &[f64], pc: &Piece) -> f64 {
    let a = &p.atoms[pc.atom];
    let _ = st;
    let n = char_count(&p.flat[pc.s..pc.e]);
    n as f64 * p.styles[a.style].spc_px
}

/// Fill in piece widths with one batched measure.
fn measure_tokens(
    p: &Para,
    toks: &mut VecDeque<Token>,
    m: &dyn Measurer,
    stacked: bool,
    st_h: &HashMap<usize, f64>,
) {
    let mut reqs: Vec<(&str, &str)> = Vec::new();
    for t in toks.iter() {
        for pc in t.body.iter().chain(t.tail.iter()) {
            let a = &p.atoms[pc.atom];
            if a.kind == AtomKind::Tab {
                continue;
            }
            reqs.push((a.font.as_str(), &p.flat[pc.s..pc.e]));
        }
    }
    let ws = if stacked {
        Vec::new()
    } else {
        measure_all(m, &reqs)
    };
    let mut i = 0;
    for t in toks.iter_mut() {
        for pc in t.body.iter_mut().chain(t.tail.iter_mut()) {
            let a = &p.atoms[pc.atom];
            if a.kind == AtomKind::Tab {
                pc.w = 0.0;
                continue;
            }
            if stacked {
                let h = st_h.get(&pc.atom).copied().unwrap_or(0.0);
                pc.w = char_count(&p.flat[pc.s..pc.e]) as f64 * h;
            } else {
                pc.w = ws[i] + piece_width(p, &[], pc);
            }
            i += 1;
        }
    }
}

/// Cut an over-long token into one token per character (cluster).
fn explode(p: &Para, t: &Token, m: &dyn Measurer, stacked_h: &HashMap<usize, f64>) -> Vec<Token> {
    let mut cells: Vec<Piece> = Vec::new();
    for pc in &t.body {
        let txt = &p.flat[pc.s..pc.e];
        let mut start = pc.s;
        let idxs: Vec<usize> = txt
            .char_indices()
            .filter(|(_, c)| !is_combining(*c))
            .map(|(i, _)| pc.s + i)
            .collect();
        for (k, &i) in idxs.iter().enumerate() {
            if k == 0 {
                start = i;
                continue;
            }
            cells.push(Piece {
                atom: pc.atom,
                s: start,
                e: i,
                w: 0.0,
                space: false,
            });
            start = i;
        }
        if start < pc.e {
            cells.push(Piece {
                atom: pc.atom,
                s: start,
                e: pc.e,
                w: 0.0,
                space: false,
            });
        }
    }
    let reqs: Vec<(&str, &str)> = cells
        .iter()
        .map(|c| (p.atoms[c.atom].font.as_str(), &p.flat[c.s..c.e]))
        .collect();
    let ws = if stacked_h.is_empty() {
        measure_all(m, &reqs)
    } else {
        vec![0.0; cells.len()]
    };
    for (c, w) in cells.iter_mut().zip(ws) {
        c.w = if stacked_h.is_empty() {
            w + piece_width(p, &[], c)
        } else {
            stacked_h.get(&c.atom).copied().unwrap_or(0.0)
        };
    }
    let n = cells.len();
    let mut out: Vec<Token> = cells
        .into_iter()
        .map(|c| Token {
            body: vec![c],
            tail: vec![],
            hard: false,
            split: true,
            br: false,
        })
        .collect();
    if let Some(last) = out.last_mut() {
        last.tail = t.tail.clone();
        last.hard = t.hard;
        last.br = t.br;
        last.split = n > 1;
    }
    out
}

// ── lines ────────────────────────────────────────────────────────────────

/// A word must clear the line edge by this much (px). PowerPoint measures in coarser units and
/// breaks a hair earlier than an exact comparison would.
const FIT_EPS: f64 = 0.35;

struct LineBuf {
    pieces: Vec<Piece>,
    /// Width without trailing spaces.
    width: f64,
    /// Ends at a mandatory break (`a:br`) or the paragraph end.
    hard: bool,
}

struct FillCtx<'a> {
    p: &'a Para,
    ps: &'a ParaStyle,
    /// Left edge of line content in paragraph space for the first line / other lines.
    left_first: f64,
    left_rest: f64,
    /// Width available to content on the first / other lines (INFINITY without wrapping).
    avail_first: f64,
    avail_rest: f64,
}

fn tab_stop(ps: &ParaStyle, x: f64) -> f64 {
    for (pos, _) in &ps.tabs {
        if *pos > x + 0.01 {
            return *pos;
        }
    }
    let d = ps.def_tab.max(1.0);
    ((x / d).floor() + 1.0) * d
}

fn fill_lines(
    ctx: &FillCtx,
    toks: &mut VecDeque<Token>,
    m: &dyn Measurer,
    stacked_h: &HashMap<usize, f64>,
) -> Vec<LineBuf> {
    let p = ctx.p;
    let mut lines: Vec<LineBuf> = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    let mut cur_w = 0.0;
    let mut cur_body_end = 0usize; // number of pieces in `cur` that belong to the visible width
    let mut vis_w = 0.0;
    let mut trailing_br = false;
    let avail = |n: usize| {
        if n == 0 {
            ctx.avail_first
        } else {
            ctx.avail_rest
        }
    };
    let left = |n: usize| {
        if n == 0 {
            ctx.left_first
        } else {
            ctx.left_rest
        }
    };
    while let Some(mut t) = toks.pop_front() {
        let li = lines.len();
        // a tab token measures against the current x
        if t.body.len() == 1 && p.atoms[t.body[0].atom].kind == AtomKind::Tab && !t.body[0].space {
            let x = left(li) + cur_w;
            let stop = tab_stop(ctx.ps, x);
            t.body[0].w = (stop - x).max(1.0);
        }
        let bw = t.body_w();
        // over-long and alone on the line: cut into characters
        if !t.split && !cur.is_empty() && cur_w + bw > avail(li) - FIT_EPS {
            // does not fit here: end the line, retry on the next one
            lines.push(LineBuf {
                pieces: std::mem::take(&mut cur),
                width: vis_w,
                hard: false,
            });
            cur_w = 0.0;
            vis_w = 0.0;
            cur_body_end = 0;
            toks.push_front(t);
            continue;
        }
        if !t.split && cur.is_empty() && bw > avail(li) - FIT_EPS && !t.body.is_empty() && bw > 0.0
        {
            let parts = explode(p, &t, m, stacked_h);
            if parts.len() > 1 {
                for x in parts.into_iter().rev() {
                    toks.push_front(x);
                }
                continue;
            }
            t = parts.into_iter().next().unwrap_or(t);
        }
        if t.split && !cur.is_empty() && cur_w + bw > avail(li) - FIT_EPS {
            // break between two character cells: kinsoku
            let next_c = p.flat[t.body[0].s..].chars().next().unwrap_or(' ');
            if line_start_prohibited(next_c) && ctx.ps.hanging_punct && can_hang(next_c) {
                // hang the mark past the edge instead of moving a character down
            } else {
                let mut back: Vec<Token> = Vec::new();
                if line_start_prohibited(next_c) && cur_body_end > 1 {
                    let pc = cur.remove(cur_body_end - 1);
                    cur_body_end -= 1;
                    back.push(Token {
                        body: vec![pc],
                        tail: vec![],
                        hard: false,
                        split: true,
                        br: false,
                    });
                }
                if cur_body_end > 1 {
                    let last = &cur[cur_body_end - 1];
                    let lc = p.flat[last.s..last.e].chars().next().unwrap_or(' ');
                    if line_end_prohibited(lc) {
                        let pc = cur.remove(cur_body_end - 1);
                        cur_body_end -= 1;
                        back.insert(
                            0,
                            Token {
                                body: vec![pc],
                                tail: vec![],
                                hard: false,
                                split: true,
                                br: false,
                            },
                        );
                    }
                }
                vis_w = cur[..cur_body_end].iter().map(|x| x.w).sum();
                lines.push(LineBuf {
                    pieces: std::mem::take(&mut cur),
                    width: vis_w,
                    hard: false,
                });
                cur_w = 0.0;
                vis_w = 0.0;
                cur_body_end = 0;
                toks.push_front(t);
                for b in back.into_iter().rev() {
                    toks.push_front(b);
                }
                continue;
            }
        }
        for pc in &t.body {
            cur.push(pc.clone());
        }
        cur_w += bw;
        cur_body_end = cur.len();
        vis_w = cur_w;
        let tw = t.tail_w();
        for pc in &t.tail {
            cur.push(pc.clone());
        }
        cur_w += tw;
        trailing_br = t.br;
        if t.hard {
            lines.push(LineBuf {
                pieces: std::mem::take(&mut cur),
                width: vis_w,
                hard: true,
            });
            cur_w = 0.0;
            vis_w = 0.0;
            cur_body_end = 0;
        }
    }
    if !cur.is_empty() || lines.is_empty() || trailing_br {
        lines.push(LineBuf {
            pieces: cur,
            width: vis_w,
            hard: true,
        });
    }
    lines
}

// ── positioned runs ──────────────────────────────────────────────────────

#[derive(Clone, Debug)]
struct Seg {
    atom: usize,
    s: usize,
    e: usize,
    w: f64,
}

fn merge_segs(pieces: &[Piece]) -> Vec<Seg> {
    let mut v: Vec<Seg> = Vec::new();
    for pc in pieces {
        if let Some(l) = v.last_mut() {
            if l.atom == pc.atom && l.e == pc.s {
                l.e = pc.e;
                l.w += pc.w;
                continue;
            }
        }
        v.push(Seg {
            atom: pc.atom,
            s: pc.s,
            e: pc.e,
            w: pc.w,
        });
    }
    v
}

/// Cut segments at the given flat-text byte offsets and measure the pieces.
fn cut_segs(p: &Para, segs: Vec<Seg>, cuts: &[usize], m: &dyn Measurer) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::new();
    for sg in segs {
        let mut pts: Vec<usize> = cuts
            .iter()
            .copied()
            .filter(|&c| c > sg.s && c < sg.e)
            .collect();
        if pts.is_empty() {
            out.push(sg);
            continue;
        }
        pts.sort_unstable();
        pts.dedup();
        let mut s = sg.s;
        for c in pts.into_iter().chain(std::iter::once(sg.e)) {
            out.push(Seg {
                atom: sg.atom,
                s,
                e: c,
                w: -1.0,
            });
            s = c;
        }
    }
    let idx: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, s)| s.w < 0.0)
        .map(|(i, _)| i)
        .collect();
    let reqs: Vec<(&str, &str)> = idx
        .iter()
        .map(|&i| {
            (
                p.atoms[out[i].atom].font.as_str(),
                &p.flat[out[i].s..out[i].e],
            )
        })
        .collect();
    let ws = measure_all(m, &reqs);
    for (k, &i) in idx.iter().enumerate() {
        let sg = &mut out[i];
        let spc = p.styles[p.atoms[sg.atom].style].spc_px;
        sg.w = ws[k] + char_count(&p.flat[sg.s..sg.e]) as f64 * spc;
    }
    out
}

fn is_cjk(c: char) -> bool {
    is_hangul(c) || is_ideographic(c)
}

fn has_rtl(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x200F | 0x202B | 0x202E | 0x2067)
    })
}

struct Cell {
    seg: Seg,
    rtl: bool,
    /// Justification weight of the gap after this cell.
    weight: f64,
    upright: bool,
}

// ── body layout ──────────────────────────────────────────────────────────

/// Layout-space dimensions and insets for a vertical mode.
fn layout_space(bs: &BodyStyle, w: f64, h: f64) -> (f64, f64, [f64; 4], i32) {
    match bs.vert {
        Vert::Horz => (w, h, [bs.l, bs.t, bs.r, bs.b], 0),
        Vert::Rot270 => (h, w, [bs.b, bs.l, bs.t, bs.r], 270),
        _ => (h, w, [bs.t, bs.r, bs.b, bs.l], 90),
    }
}

/// Shrink steps tried when text no longer fits: font scale and line spacing reduction.
const SHRINK_STEPS: &[(f64, f64)] = &[
    (1.0, 0.1),
    (0.9, 0.1),
    (0.9, 0.2),
    (0.8, 0.2),
    (0.7, 0.2),
    (0.6, 0.2),
    (0.5, 0.2),
    (0.4, 0.2),
    (0.3, 0.2),
    (0.25, 0.2),
];

/// Lay one text body out in a box of `box_w`×`box_h` px.
pub fn layout_body(
    body: &TextBody,
    env: &TextEnv,
    box_w: f64,
    box_h: f64,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> LaidOutBody {
    let bs = body_style(env, &body.body_pr);
    let (mut scale, mut red) = match &bs.autofit {
        Autofit::Normal {
            font_scale,
            ln_spc_reduction,
        } => (
            font_scale.map(|v| v as f64 / 100000.0).unwrap_or(1.0),
            ln_spc_reduction.map(|v| v as f64 / 100000.0).unwrap_or(0.0),
        ),
        _ => (1.0, 0.0),
    };
    let mut out = layout_pass(body, env, &bs, box_w, box_h, scale, red, m);
    if opts.refit && matches!(bs.autofit, Autofit::Normal { .. }) && out.overflow {
        let mut best = None;
        for (s, r) in SHRINK_STEPS {
            let t = layout_pass(body, env, &bs, box_w, box_h, *s, *r, m);
            let fits = !t.overflow;
            best = Some((*s, *r, t));
            if fits {
                break;
            }
        }
        if let Some((s, r, t)) = best {
            scale = s;
            red = r;
            out = t;
        }
    }
    out.font_scale = scale;
    out.ln_spc_reduction = red;
    out
}

#[allow(clippy::too_many_arguments)]
fn layout_pass(
    body: &TextBody,
    env: &TextEnv,
    bs: &BodyStyle,
    box_w: f64,
    box_h: f64,
    scale: f64,
    red: f64,
    m: &dyn Measurer,
) -> LaidOutBody {
    let (lw, lh, ins, rotation) = layout_space(bs, box_w, box_h);
    let inner_w = (lw - ins[0] - ins[2]).max(0.0);
    let inner_h = (lh - ins[1] - ins[3]).max(0.0);
    let mut cache = Measured {
        m,
        metrics: HashMap::new(),
    };
    let mut nums = NumState::default();
    let mut lines: Vec<Line> = Vec::new();
    let mut y = 0.0;
    let np = body.paragraphs.len();
    for (pi, para) in body.paragraphs.iter().enumerate() {
        let ps = para_style(env, body, para.props.as_ref());
        para_lines(
            &ParaCtx {
                env,
                body,
                bs,
                ps: &ps,
                scale,
                red,
                inner_w,
                index: pi,
                first: pi == 0,
                last: pi + 1 == np,
            },
            para,
            &mut nums,
            &mut cache,
            &mut lines,
            &mut y,
        );
    }
    let text_h = y;
    let free = inner_h - text_h;
    let dy = match bs.anchor {
        Anchor::Top => 0.0,
        Anchor::Center => free / 2.0,
        Anchor::Bottom => free,
    };
    let mut dx = 0.0;
    if bs.anchor_ctr {
        let maxw = lines.iter().map(|l| l.width).fold(0.0, f64::max);
        let minx = lines.iter().map(|l| l.x).fold(f64::INFINITY, f64::min);
        if minx.is_finite() {
            dx = (inner_w - maxw) / 2.0 - minx;
        }
    }
    for l in &mut lines {
        l.x += ins[0] + dx;
        l.y += ins[1] + dy;
        l.baseline += ins[1] + dy;
        for r in &mut l.runs {
            r.x += ins[0] + dx;
        }
        if bs.vert == Vert::Stacked {
            // columns run left to right: mirror the cross axis
            let off = l.baseline - l.y;
            l.y = lh - (l.y + l.height);
            l.baseline = l.y + off;
        }
    }
    LaidOutBody {
        lines,
        width: lw,
        height: lh,
        rotation,
        inset: ins,
        text_height: text_h,
        overflow: text_h > inner_h + 0.5,
        font_scale: scale,
        ln_spc_reduction: red,
        fit_height: text_h + ins[1] + ins[3],
    }
}

struct ParaCtx<'a> {
    env: &'a TextEnv<'a>,
    body: &'a TextBody,
    bs: &'a BodyStyle,
    ps: &'a ParaStyle,
    scale: f64,
    red: f64,
    inner_w: f64,
    index: usize,
    first: bool,
    last: bool,
}

struct BulletInfo {
    run: GlyphRun,
    ascent: f64,
    descent: f64,
}

fn para_has_text(para: &Paragraph) -> bool {
    para.runs.iter().any(|r| match r.kind {
        RunKind::Text | RunKind::Field { .. } => !r.text.is_empty(),
        RunKind::Break => false,
    })
}

fn bullet_for(
    cx: &ParaCtx,
    para: &Paragraph,
    p: &Para,
    nums: &mut NumState,
    cache: &mut Measured,
) -> Option<BulletInfo> {
    let ps = cx.ps;
    if !para_has_text(para) {
        return None;
    }
    // style of the first text run
    let first_atom = p.atoms.iter().find(|a| a.kind == AtomKind::Text)?;
    let st = &p.styles[first_atom.style];
    let base_px = p.sizes[first_atom.style];
    let pct = ps.bu_sz_pct.map(|v| v as f64 / 100000.0).unwrap_or(1.0);
    let size_px = base_px * pct;
    let color = ps
        .bu_clr
        .as_ref()
        .map(|c| cx.env.rgba(c))
        .unwrap_or(st.color);
    let sym_font = |f: &str| {
        let l = f.to_lowercase();
        l.contains("wingdings") || l.contains("symbol") || l.contains("webdings")
    };
    let family_of = |script: Script, requested: Option<&str>| -> String {
        let req = requested.filter(|f| !sym_font(f));
        typeface(
            cx.env.theme,
            script,
            req.or(st.latin.as_deref()),
            st.ea.as_deref(),
            st.cs.as_deref(),
            &st.lang,
        )
    };
    let (label, image): (String, Option<String>) = match &ps.bullet {
        Bullet::None => {
            nums.reset(ps.lvl);
            return None;
        }
        Bullet::Char(c) => {
            nums.reset(ps.lvl);
            let s = match &ps.bu_font {
                Some(f) => bullet::symbol_char(f, c),
                None => c.clone(),
            };
            (s, None)
        }
        Bullet::AutoNum { kind, start_at } => {
            let n = nums.next(ps.lvl, kind, *start_at);
            (bullet::label(kind, n), None)
        }
        Bullet::Blip { part, .. } => {
            nums.reset(ps.lvl);
            (String::new(), part.clone().or(Some(String::new())))
        }
    };
    let script = if label.is_ascii() {
        Script::Latin
    } else {
        Script::EastAsian
    };
    let font = css_font(
        &family_of(script, ps.bu_font.as_deref()),
        script,
        size_px,
        st.bold && matches!(ps.bullet, Bullet::AutoNum { .. }),
        false,
    );
    let met = cache.metrics(&font);
    let width = if image.is_some() {
        size_px
    } else {
        measure_all(cache.m, &[(font.as_str(), label.as_str())])[0]
    };
    Some(BulletInfo {
        run: GlyphRun {
            text: label,
            x: 0.0,
            width,
            font,
            size_px,
            color,
            rtl: false,
            letter_spacing: 0.0,
            kerning: false,
            underline: None,
            strike: None,
            highlight: None,
            rise: 0.0,
            outline: None,
            upright: false,
            bullet: true,
            image,
        },
        ascent: met.ascent,
        descent: met.descent,
    })
}

fn line_height(ps: &ParaStyle, red: f64, asc: f64, desc: f64) -> f64 {
    match ps.ln_spc {
        LineSpacing::Pct(p) => (asc + desc) * (p * (1.0 - red)).max(0.1),
        LineSpacing::Exact(px) => px.max(1.0),
    }
}

fn space_px(s: LineSpacing, size_px: f64) -> f64 {
    match s {
        LineSpacing::Exact(px) => px,
        LineSpacing::Pct(p) => p * size_px * 1.2,
    }
}

fn para_lines(
    cx: &ParaCtx,
    para: &Paragraph,
    nums: &mut NumState,
    cache: &mut Measured,
    lines: &mut Vec<Line>,
    y: &mut f64,
) {
    let ps = cx.ps;
    let vert = cx.bs.vert;
    let stacked = vert == Vert::Stacked;
    let p = build_para(cx.env, ps, para, cx.scale);
    let bullet = bullet_for(cx, para, &p, nums, cache);
    if !para_has_text(para) && !matches!(ps.bullet, Bullet::AutoNum { .. }) {
        // an empty paragraph does not number, but it ends a numbering run
        nums.reset(ps.lvl);
    }
    // text start / widths
    let nowrap = !cx.bs.wrap;
    let (start, indent) = (ps.mar_l, ps.indent);
    let text_first = match &bullet {
        Some(b) => {
            let bx = (start + indent).max(0.0);
            let gap = if indent < 0.0 {
                0.0
            } else {
                b.run.size_px * 0.25
            };
            start.max(bx + b.run.width + gap)
        }
        None => (start + indent).max(0.0),
    };
    let bullet_x = (start + indent).max(0.0);
    let (left_first, left_rest, align_first, align_rest) = if ps.rtl {
        (
            ps.mar_r,
            ps.mar_r,
            (cx.inner_w - text_first - ps.mar_r).max(0.0),
            (cx.inner_w - start - ps.mar_r).max(0.0),
        )
    } else {
        (
            text_first,
            start,
            (cx.inner_w - ps.mar_r - text_first).max(0.0),
            (cx.inner_w - ps.mar_r - start).max(0.0),
        )
    };
    let (fit_first, fit_rest) = if nowrap {
        (f64::INFINITY, f64::INFINITY)
    } else {
        (align_first, align_rest)
    };

    let stacked_h: HashMap<usize, f64> = if stacked {
        p.atoms
            .iter()
            .enumerate()
            .filter(|(_, a)| a.kind == AtomKind::Text)
            .map(|(i, a)| {
                let mt = cache.metrics(&a.font);
                (i, mt.ascent + mt.descent)
            })
            .collect()
    } else {
        HashMap::new()
    };
    let brk = break_points(&p.flat, ps, stacked);
    let mut toks = tokenize(&p, &brk);
    measure_tokens(&p, &mut toks, cache.m, stacked, &stacked_h);
    let fctx = FillCtx {
        p: &p,
        ps,
        left_first,
        left_rest,
        avail_first: fit_first,
        avail_rest: fit_rest,
    };
    let bufs = fill_lines(&fctx, &mut toks, cache.m, &stacked_h);

    // bidi over the whole paragraph
    let want_bidi = ps.rtl || has_rtl(&p.flat);
    let bidi: Option<Vec<u8>> = if want_bidi {
        Some(bidi::levels(&p.flat, ps.rtl))
    } else {
        None
    };

    // empty paragraph metrics
    let empty_metrics = |cache: &mut Measured| -> (f64, f64, f64) {
        let st = run_style(cx.env, ps, para.end_props.as_ref());
        let size_px = scaled_pt(st.size_pt, cx.scale) * 96.0 / 72.0;
        let script = if st.lang.starts_with("ko")
            || st.lang.starts_with("ja")
            || st.lang.starts_with("zh")
        {
            Script::EastAsian
        } else {
            Script::Latin
        };
        let fam = typeface(
            cx.env.theme,
            script,
            st.latin.as_deref(),
            st.ea.as_deref(),
            st.cs.as_deref(),
            &st.lang,
        );
        let css = css_font(&fam, script, size_px, st.bold, st.italic);
        let mt = cache.metrics(&css);
        (mt.ascent, mt.descent, size_px)
    };

    if !cx.first {
        let size = p
            .sizes
            .first()
            .copied()
            .unwrap_or_else(|| empty_metrics(cache).2);
        *y += space_px(ps.spc_bef, size);
    }
    let nb = bufs.len();
    for (li, lb) in bufs.iter().enumerate() {
        let is_first = li == 0;
        let is_last = li + 1 == nb;
        let (left, align_w) = if is_first {
            (left_first, align_first)
        } else {
            (left_rest, align_rest)
        };
        let placed = place_line(
            &p,
            ps,
            cx.bs,
            lb,
            is_last,
            left,
            align_w,
            bidi.as_ref(),
            cache,
            vert,
        );
        let (mut asc, mut desc) = (placed.asc, placed.desc);
        if placed.empty {
            let (a, d, _) = empty_metrics(cache);
            asc = a;
            desc = d;
        }
        let mut runs = placed.runs;
        if is_first {
            if let Some(b) = &bullet {
                asc = asc.max(b.ascent);
                desc = desc.max(b.descent);
                let mut r = b.run.clone();
                r.x = if ps.rtl {
                    cx.inner_w - bullet_x - r.width
                } else {
                    bullet_x
                };
                runs.insert(0, r);
            }
        }
        let h = line_height(ps, cx.red, asc, desc);
        lines.push(Line {
            para: cx.index,
            y: *y,
            baseline: *y + h - desc,
            height: h,
            x: placed.x,
            width: placed.width,
            runs,
            text: placed.text,
            first_in_para: is_first,
            last_in_para: is_last,
        });
        *y += h;
    }
    if !cx.last {
        let size = p
            .sizes
            .first()
            .copied()
            .unwrap_or_else(|| empty_metrics(cache).2);
        *y += space_px(ps.spc_aft, size);
    }
    let _ = cx.body;
}

struct Placed {
    text: String,
    runs: Vec<GlyphRun>,
    x: f64,
    width: f64,
    asc: f64,
    desc: f64,
    empty: bool,
}

#[allow(clippy::too_many_arguments)]
fn place_line(
    p: &Para,
    ps: &ParaStyle,
    bs: &BodyStyle,
    lb: &LineBuf,
    is_last: bool,
    left: f64,
    align_w: f64,
    bidi: Option<&Vec<u8>>,
    cache: &mut Measured,
    vert: Vert,
) -> Placed {
    // visible pieces: drop trailing spaces
    let mut pcs: &[Piece] = &lb.pieces;
    while let Some(l) = pcs.last() {
        if l.space {
            pcs = &pcs[..pcs.len() - 1];
        } else {
            break;
        }
    }
    let mut segs = merge_segs(pcs);
    let logical_text: String = segs
        .iter()
        .filter(|s| p.atoms[s.atom].kind != AtomKind::Break)
        .map(|s| p.flat[s.s..s.e].to_string())
        .collect();
    let eq_upright = |c: char| match vert {
        Vert::EaVert => is_cjk(c),
        Vert::Stacked => true,
        _ => false,
    };
    // justification
    let justify = match ps.algn {
        Algn::Justify => !is_last && !lb.hard,
        Algn::Distribute => true,
        _ => false,
    } && bs.wrap
        && align_w.is_finite()
        && lb.width < align_w - 0.5
        && !segs.is_empty();
    let mut cuts: Vec<usize> = Vec::new();
    let mut need_cut = false;
    for sg in &segs {
        let txt = &p.flat[sg.s..sg.e];
        for (i, c) in txt.char_indices() {
            let at = sg.s + i;
            if is_combining(c) {
                continue;
            }
            let cjk = is_cjk(c);
            if justify && (cjk || is_space(c)) {
                cuts.push(at);
                cuts.push(at + c.len_utf8());
                need_cut = true;
            }
            if eq_upright(c) {
                cuts.push(at);
                cuts.push(at + c.len_utf8());
                need_cut = true;
            }
        }
    }
    if let Some(b) = bidi {
        // cut where the embedding level changes
        let mut prev: Option<u8> = None;
        for sg in &segs {
            for (i, _) in p.flat[sg.s..sg.e].char_indices() {
                let at = sg.s + i;
                let lv = b.get(at).copied().unwrap_or(0);
                if let Some(pl) = prev {
                    if pl != lv {
                        cuts.push(at);
                        need_cut = true;
                    }
                }
                prev = Some(lv);
            }
        }
    }
    if need_cut {
        segs = cut_segs(p, segs, &cuts, cache.m);
        if vert == Vert::Stacked {
            for sg in &mut segs {
                let mt = cache.metrics(&p.atoms[sg.atom].font);
                sg.w = char_count(&p.flat[sg.s..sg.e]) as f64 * (mt.ascent + mt.descent);
            }
        }
    }
    let mut cells: Vec<Cell> = segs
        .into_iter()
        .map(|sg| {
            let txt = &p.flat[sg.s..sg.e];
            let first = txt.chars().next().unwrap_or(' ');
            let all_space = txt.chars().all(is_space);
            let weight = if !justify {
                0.0
            } else if all_space {
                3.0
            } else if is_cjk(first) {
                1.0
            } else {
                0.0
            };
            let rtl = bidi
                .and_then(|b| b.get(sg.s))
                .map(|l| l % 2 == 1)
                .unwrap_or(false);
            Cell {
                upright: eq_upright(first) && !all_space
                    || (vert == Vert::Stacked && !txt.is_empty()),
                seg: sg,
                rtl,
                weight,
            }
        })
        .collect();
    // the last cell's trailing gap does not stretch
    if justify {
        if let Some(l) = cells.last_mut() {
            l.weight = 0.0;
        }
    }
    let mut width: f64 = cells.iter().map(|c| c.seg.w).sum();
    if justify {
        let total: f64 = cells.iter().map(|c| c.weight).sum();
        if total > 0.0 {
            let extra = align_w - width;
            for c in &mut cells {
                c.seg.w += extra * c.weight / total;
            }
            width = align_w;
        }
    }
    // bidi reorder (UAX#9 L2) on cells
    let mut order: Vec<usize> = (0..cells.len()).collect();
    if let Some(b) = bidi {
        let lv: Vec<u8> = cells
            .iter()
            .map(|c| b.get(c.seg.s).copied().unwrap_or(0))
            .collect();
        let maxl = lv.iter().copied().max().unwrap_or(0);
        let minodd = lv.iter().copied().filter(|l| l % 2 == 1).min().unwrap_or(0);
        if maxl > 0 && minodd > 0 {
            let mut l = maxl;
            while l >= minodd {
                let mut i = 0;
                while i < order.len() {
                    if lv[order[i]] >= l {
                        let mut j = i;
                        while j < order.len() && lv[order[j]] >= l {
                            j += 1;
                        }
                        order[i..j].reverse();
                        i = j;
                    } else {
                        i += 1;
                    }
                }
                if l == 0 {
                    break;
                }
                l -= 1;
            }
        }
    }
    // alignment
    let mut x0 = left;
    if align_w.is_finite() {
        let free = (align_w - width).max(f64::NEG_INFINITY);
        match ps.algn {
            Algn::Center => x0 += free / 2.0,
            Algn::Right => x0 += free,
            Algn::Justify | Algn::Distribute if ps.rtl => x0 += free,
            _ => {}
        }
    }
    let mut runs = Vec::new();
    let mut x = x0;
    let (mut asc, mut desc) = (0.0f64, 0.0f64);
    for &i in &order {
        let c = &cells[i];
        let a = &p.atoms[c.seg.atom];
        let st = &p.styles[a.style];
        let size_px = p.sizes[a.style];
        let m = cache.metrics(&a.font);
        let base_size = if st.baseline != 0 {
            size_px * 1.5
        } else {
            size_px
        };
        let rise = st.baseline as f64 / 100000.0 * base_size;
        asc = asc.max(m.ascent + rise.max(0.0));
        desc = desc.max(m.descent + (-rise).max(0.0));
        let text = &p.flat[c.seg.s..c.seg.e];
        let adv = c.seg.w;
        let is_blank = text.chars().all(is_space);
        let decorated = st.underline.is_some() || st.strike.is_some() || st.highlight.is_some();
        if a.kind == AtomKind::Text && (!is_blank || decorated || !justify) {
            runs.push(GlyphRun {
                text: text.to_string(),
                x,
                width: adv,
                font: a.font.clone(),
                size_px,
                color: st.color,
                rtl: c.rtl,
                letter_spacing: st.spc_px,
                kerning: st.kerning,
                underline: st.underline.clone(),
                strike: st.strike.clone(),
                highlight: st.highlight,
                rise,
                outline: st.outline_px,
                upright: c.upright,
                bullet: false,
                image: None,
            });
        }
        x += adv;
    }
    let empty = cells.is_empty();
    Placed {
        text: logical_text,
        runs,
        x: x0,
        width,
        asc,
        desc,
        empty,
    }
}
