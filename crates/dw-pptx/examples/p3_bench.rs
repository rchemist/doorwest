//! Dev tool: time the text layout of every slide of a deck (FixedMeasurer, release build advised).
use dw_pptx::deck::Deck;
use dw_pptx::text::slide::layout_slide_text;
use dw_pptx::text::{FixedMeasurer, LayoutOpts};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let deck = Deck::open(std::fs::read(&a[1]).unwrap()).unwrap();
    let t = std::time::Instant::now();
    let mut lines = 0;
    for i in 0..deck.slide_count() {
        for b in layout_slide_text(&deck, i, &FixedMeasurer, &LayoutOpts::default()).unwrap() {
            lines += b.body.lines.len();
        }
    }
    println!(
        "{} slides, {} lines, {:?}",
        deck.slide_count(),
        lines,
        t.elapsed()
    );
}
