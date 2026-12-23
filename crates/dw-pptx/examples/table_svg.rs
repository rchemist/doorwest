//! Dev tool: lay out the tables of a deck and write one SVG per slide (slide px canvas, tables
//! at their frame boxes) for a visual check against the baselines. Not shipped; the display
//! list draws tables its own way.
//! `cargo run --example table_svg -- deck.pptx outdir [fixed]`; widths come from the Mac's own
//! Arial (Latin) and Apple SD Gothic Neo (Hangul) unless `fixed`.
use dw_pptx::color::Rgba;
use dw_pptx::deck::Deck;
use dw_pptx::table::{CellLayout, Edge, TableBox};
use dw_pptx::text::layout::GlyphRun;
use dw_pptx::text::measure::css_size_px;
use dw_pptx::text::{FixedMeasurer, FontMetrics, LayoutOpts, Measurer};
use std::fmt::Write;

struct SysFonts {
    ko: Vec<u8>,
    la: Vec<u8>,
    la_bold: Vec<u8>,
}

impl Measurer for SysFonts {
    fn metrics(&self, css: &str) -> FontMetrics {
        let s = css_size_px(css);
        FontMetrics {
            ascent: s * 0.93,
            descent: s * 0.34,
        }
    }
    fn widths(&self, css: &str, pieces: &[&str]) -> Vec<f64> {
        let s = css_size_px(css);
        let bold = css.contains(" 700 ") || css.starts_with("700 ");
        let ko = ttf_parser::Face::parse(&self.ko, 0).unwrap();
        let la = ttf_parser::Face::parse(if bold { &self.la_bold } else { &self.la }, 0).unwrap();
        pieces
            .iter()
            .map(|p| {
                p.chars()
                    .map(|c| {
                        for f in [&la, &ko] {
                            if let Some(g) = f.glyph_index(c) {
                                return f.glyph_hor_advance(g).unwrap_or(0) as f64
                                    / f.units_per_em() as f64
                                    * s;
                            }
                        }
                        s
                    })
                    .sum()
            })
            .collect()
    }
}

fn rgb(c: &Rgba) -> String {
    if c.a < 255 {
        format!("rgba({},{},{},{:.3})", c.r, c.g, c.b, c.a as f64 / 255.0)
    } else {
        format!("rgb({},{},{})", c.r, c.g, c.b)
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn font_css(f: &str) -> String {
    // keep style/weight/size, swap the family chain for what the baselines were rendered with
    match f.find("px ") {
        Some(i) => format!("{}px Arial, \"Apple SD Gothic Neo\", sans-serif", &f[..i]),
        None => f.to_string(),
    }
}

fn line(o: &mut String, e: &Edge, x1: f64, y1: f64, x2: f64, y2: f64) {
    if e.color.a == 0 {
        return;
    }
    let _ = writeln!(
        o,
        "<line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"{}\" stroke-width=\"{:.2}\"/>",
        rgb(&e.color),
        e.width.max(0.5)
    );
}

fn run(o: &mut String, g: &GlyphRun, x: f64, y: f64) {
    let _ = write!(
        o,
        "<text x=\"{:.2}\" y=\"{:.2}\" style=\"font:{}\" fill=\"{}\"",
        x + g.x,
        y,
        font_css(&g.font).replace('"', "&quot;"),
        rgb(&g.color)
    );
    if g.rtl {
        let _ = write!(o, " direction=\"rtl\"");
    }
    let _ = writeln!(o, ">{}</text>", esc(&g.text));
}

fn cell(o: &mut String, c: &CellLayout) {
    let r = c.rect;
    if let Some(f) = &c.fill {
        let _ = writeln!(
            o,
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>",
            r.x,
            r.y,
            r.w,
            r.h,
            rgb(f)
        );
    }
}

fn borders(o: &mut String, c: &CellLayout) {
    let r = c.rect;
    line(o, &c.top, r.x, r.y, r.x + r.w, r.y);
    line(o, &c.bottom, r.x, r.y + r.h, r.x + r.w, r.y + r.h);
    line(o, &c.left, r.x, r.y, r.x, r.y + r.h);
    line(o, &c.right, r.x + r.w, r.y, r.x + r.w, r.y + r.h);
}

fn text(o: &mut String, c: &CellLayout) {
    let Some(t) = &c.text else {
        return;
    };
    let r = c.rect;
    if t.rotation == 0 {
        for l in &t.lines {
            for g in &l.runs {
                run(o, g, r.x, r.y + l.baseline);
            }
        }
        return;
    }
    // Vertical text: the body was laid out in a box turned a quarter turn; turn it back.
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let deg = if t.rotation == 90 { 90.0 } else { -90.0 };
    let _ = writeln!(
        o,
        "<g transform=\"translate({cx:.2} {cy:.2}) rotate({deg}) translate({:.2} {:.2})\">",
        -(t.width / 2.0),
        -(t.height / 2.0)
    );
    for l in &t.lines {
        for g in &l.runs {
            run(o, g, 0.0, l.baseline);
        }
    }
    o.push_str("</g>");
}

fn table(o: &mut String, t: &TableBox) {
    let (open, close) = match &t.xfrm {
        Some(x) => {
            let (cx, cy) = (
                (x.off_x + x.ext_cx / 2) as f64 / 9525.0,
                (x.off_y + x.ext_cy / 2) as f64 / 9525.0,
            );
            let (sx, sy) = (
                if x.flip_h { -1.0 } else { 1.0 },
                if x.flip_v { -1.0 } else { 1.0 },
            );
            let deg = x.rot as f64 / 60_000.0;
            (
                format!(
                    "<g transform=\"translate({cx:.2} {cy:.2}) rotate({deg}) scale({sx} {sy}) translate({ncx:.2} {ncy:.2})\">",
                    ncx = -cx,
                    ncy = -cy
                ),
                "</g>",
            )
        }
        None => (String::new(), ""),
    };
    o.push_str(&open);
    let _ = write!(
        o,
        "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>",
        t.layout.col_x[0],
        t.layout.row_y[0],
        t.layout.width(),
        t.layout.height(),
        t.layout.bg.map_or("none".to_string(), |f| rgb(&f))
    );
    for c in &t.layout.cells {
        cell(o, c);
    }
    for c in &t.layout.cells {
        borders(o, c);
    }
    for c in &t.layout.cells {
        text(o, c);
    }
    o.push_str(close);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = &a[2];
    std::fs::create_dir_all(out).unwrap();
    let r = |p: &str| std::fs::read(p).unwrap();
    let sys = SysFonts {
        ko: r("/System/Library/Fonts/AppleSDGothicNeo.ttc"),
        la: r("/System/Library/Fonts/Supplemental/Arial.ttf"),
        la_bold: r("/System/Library/Fonts/Supplemental/Arial Bold.ttf"),
    };
    let m: &dyn Measurer = if a.get(3).map(|s| s == "fixed").unwrap_or(false) {
        &FixedMeasurer
    } else {
        &sys
    };
    let deck = Deck::open(std::fs::read(&a[1]).unwrap()).unwrap();
    let (w, h) = (
        deck.slide_size().cx as f64 / 9525.0,
        deck.slide_size().cy as f64 / 9525.0,
    );
    for i in 0..deck.slide_count() {
        let mut o = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.0}\" height=\"{h:.0}\" viewBox=\"0 0 {w:.0} {h:.0}\"><rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n"
        );
        for t in dw_pptx::table::layout_slide_tables(&deck, i, m, &LayoutOpts::default()).unwrap() {
            table(&mut o, &t);
        }
        o.push_str("</svg>\n");
        std::fs::write(format!("{out}/slide-{}.svg", i + 1), o).unwrap();
    }
}
