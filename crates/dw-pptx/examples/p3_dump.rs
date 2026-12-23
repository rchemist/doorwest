//! Dev tool: print the laid-out lines of a slide.
//! `cargo run --example p3_dump -- deck.pptx <slide> [fonts]`; with `fonts`, widths come from
//! the Mac's own Apple SD Gothic Neo (Hangul) and Arial (Latin), which is what the PowerPoint
//! baseline was rendered with. Local checking only.
use dw_pptx::deck::Deck;
use dw_pptx::text::measure::css_size_px;
use dw_pptx::text::slide::layout_slide_text;
use dw_pptx::text::{FixedMeasurer, FontMetrics, LayoutOpts, Measurer};

struct SysFonts {
    ko: Vec<u8>,
    ko_bold: Vec<u8>,
    la: Vec<u8>,
    la_bold: Vec<u8>,
}

impl SysFonts {
    fn load() -> Self {
        let r = |p: &str| std::fs::read(p).unwrap();
        SysFonts {
            ko: r("/System/Library/Fonts/AppleSDGothicNeo.ttc"),
            ko_bold: r("/System/Library/Fonts/AppleSDGothicNeo.ttc"),
            la: r("/System/Library/Fonts/Supplemental/Arial.ttf"),
            la_bold: r("/System/Library/Fonts/Supplemental/Arial Bold.ttf"),
        }
    }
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
        let ko = ttf_parser::Face::parse(if bold { &self.ko_bold } else { &self.ko }, 0).unwrap();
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

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let deck = Deck::open(std::fs::read(&a[1]).unwrap()).unwrap();
    let i: usize = a[2].parse().unwrap();
    let sys = SysFonts::load();
    let m: &dyn Measurer = if a.get(3).map(|s| s == "fonts").unwrap_or(false) {
        &sys
    } else {
        &FixedMeasurer
    };
    for b in layout_slide_text(&deck, i, m, &LayoutOpts::default()).unwrap() {
        println!(
            "== {} ({}) box {:.0},{:.0} {:.0}x{:.0} rot{} fallback={} overflow={} scale={}",
            b.name,
            b.shape_id,
            b.rect.x,
            b.rect.y,
            b.rect.w,
            b.rect.h,
            b.body.rotation,
            b.fallback,
            b.body.overflow,
            b.body.font_scale
        );
        for l in &b.body.lines {
            println!("  [{:.0}] x={:.0} w={:.0} {}", l.y, l.x, l.width, l.text);
        }
    }
}
