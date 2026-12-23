//! Dev tool: layout JSON of a slide (what the webview receives), FixedMeasurer widths.
use dw_pptx::deck::Deck;
use dw_pptx::text::json::boxes;
use dw_pptx::text::slide::layout_slide_text;
use dw_pptx::text::{FixedMeasurer, LayoutOpts};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let deck = Deck::open(std::fs::read(&a[1]).unwrap()).unwrap();
    let i: usize = a[2].parse().unwrap();
    let l = layout_slide_text(&deck, i, &FixedMeasurer, &LayoutOpts::default()).unwrap();
    println!("{}", boxes(&l));
}
