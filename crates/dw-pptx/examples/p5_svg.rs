//! Dev tool: lay out the charts of a deck and write one SVG per slide (1280x720 canvas, charts
//! at their frame boxes) for a visual check against the baselines. Not shipped.
//! `cargo run --example p5_svg -- deck.pptx outdir [fixed]`; widths come from the Mac's own
//! Arial (Latin) and Apple SD Gothic Neo (Hangul) unless `fixed`.
use dw_pptx::chart::out::{Item, Text};
use dw_pptx::chart::slide::layout_slide_charts;
use dw_pptx::color::Rgba;
use dw_pptx::deck::Deck;
use dw_pptx::text::measure::css_size_px;
use dw_pptx::text::{FixedMeasurer, FontMetrics, Measurer};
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
    format!("rgb({},{},{})", c.r, c.g, c.b)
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

fn text(o: &mut String, t: &Text) {
    let anchor = match t.align {
        dw_pptx::chart::out::Align::Left => "start",
        dw_pptx::chart::out::Align::Center => "middle",
        dw_pptx::chart::out::Align::Right => "end",
    };
    let _ = write!(
        o,
        "<text x=\"{:.2}\" y=\"{:.2}\" style=\"font:{}\" fill=\"{}\" text-anchor=\"{}\"",
        t.x,
        t.y,
        font_css(&t.font).replace('"', "&quot;"),
        rgb(&t.color),
        anchor
    );
    if t.rot_deg != 0.0 {
        let _ = write!(
            o,
            " transform=\"rotate({:.2} {:.2} {:.2})\"",
            t.rot_deg, t.x, t.y
        );
    }
    let _ = writeln!(o, ">{}</text>", esc(&t.text));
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
    let (count, deck) = if a[1].ends_with(".xml") {
        (1, None)
    } else {
        let d = Deck::open(std::fs::read(&a[1]).unwrap()).unwrap();
        (d.slide_count(), Some(d))
    };
    for i in 0..count {
        let boxes = match &deck {
            Some(d) => layout_slide_charts(d, i, m).unwrap(),
            None => {
                // a bare chart part: 800x500 at (40, 40)
                let cs = dw_pptx::chart::parse_bytes(&std::fs::read(&a[1]).unwrap()).unwrap();
                let theme = dw_pptx::model::theme::Theme::office_default();
                let map = dw_pptx::model::theme::ColorMap::default_map();
                let env = dw_pptx::chart::Env {
                    theme: &theme,
                    map: &map,
                    m,
                };
                let layout = dw_pptx::chart::layout(&cs, 800.0, 500.0, &env);
                vec![dw_pptx::chart::slide::ChartBox {
                    shape_id: 1,
                    name: String::new(),
                    rect: dw_pptx::text::slide::BoxPx {
                        x: 40.0,
                        y: 40.0,
                        w: 800.0,
                        h: 500.0,
                        rot_deg: 0.0,
                        flip_h: false,
                        flip_v: false,
                    },
                    layout,
                }]
            }
        };
        let mut o = String::from(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1280\" height=\"720\" viewBox=\"0 0 1280 720\"><rect width=\"1280\" height=\"720\" fill=\"#fff\"/>\n",
        );
        for b in &boxes {
            let _ = writeln!(
                o,
                "<g transform=\"translate({:.2} {:.2})\">",
                b.rect.x, b.rect.y
            );
            for it in &b.layout.items {
                match it {
                    Item::Rect {
                        x,
                        y,
                        w,
                        h,
                        fill,
                        stroke,
                    } => {
                        let _ = write!(
                            o,
                            "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{w:.2}\" height=\"{h:.2}\""
                        );
                        paint(&mut o, fill, stroke);
                    }
                    Item::Path { d, fill, stroke } => {
                        let _ = write!(o, "<path d=\"{d}\"");
                        paint(&mut o, fill, stroke);
                    }
                    Item::Text(t) => text(&mut o, t),
                    Item::Skip(r) => eprintln!("slide {} skip: {r}", i + 1),
                }
            }
            o.push_str("</g>\n");
        }
        o.push_str("</svg>\n");
        std::fs::write(format!("{out}/slide-{}.svg", i + 1), o).unwrap();
    }
}

fn paint(o: &mut String, fill: &Option<Rgba>, stroke: &Option<dw_pptx::chart::out::Stroke>) {
    match fill {
        Some(c) => {
            let _ = write!(
                o,
                " fill=\"{}\" fill-opacity=\"{:.3}\"",
                rgb(c),
                c.a as f64 / 255.0
            );
        }
        None => o.push_str(" fill=\"none\""),
    }
    if let Some(s) = stroke {
        let _ = write!(
            o,
            " stroke=\"{}\" stroke-width=\"{:.2}\"",
            rgb(&s.color),
            s.width
        );
        if !s.dash.is_empty() {
            let d: Vec<String> = s.dash.iter().map(|v| format!("{v:.2}")).collect();
            let _ = write!(o, " stroke-dasharray=\"{}\"", d.join(" "));
        }
        if s.round {
            o.push_str(" stroke-linecap=\"round\" stroke-linejoin=\"round\"");
        }
    }
    o.push_str("/>\n");
}
