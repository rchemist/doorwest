//! wasm entry for text layout. A separate class so it can be used before the draw side (P2/P6)
//! folds it into `PptxDeck`: the webview opens the deck, hands in its canvas measurer, and gets
//! laid-out text back as JSON (`json::boxes`).
use wasm_bindgen::prelude::*;

use super::layout::LayoutOpts;
use super::measure::js::{JsMeasurer, WebMeasurer};
use super::{json, slide};

#[wasm_bindgen]
pub struct PptxText {
    deck: crate::deck::Deck,
}

#[wasm_bindgen]
impl PptxText {
    pub fn open(bytes: Vec<u8>) -> Result<PptxText, JsError> {
        Ok(PptxText {
            deck: crate::deck::Deck::open(bytes).map_err(|e| JsError::new(&e.0))?,
        })
    }

    /// Text of slide `i`: every text shape's laid-out lines. `refit` recomputes `normAutofit`
    /// shrinking for bodies that overflow (after an edit); stored values are used otherwise.
    pub fn layout_slide(
        &self,
        i: usize,
        measurer: &JsMeasurer,
        refit: bool,
    ) -> Result<String, JsError> {
        let m = WebMeasurer(measurer);
        let boxes = slide::layout_slide_text(&self.deck, i, &m, &LayoutOpts { refit })
            .map_err(|e| JsError::new(&e.0))?;
        Ok(json::boxes(&boxes))
    }

    /// Non-placeholder text that the layout and the master add to slide `i`.
    pub fn layout_inherited(&self, i: usize, measurer: &JsMeasurer) -> Result<String, JsError> {
        let m = WebMeasurer(measurer);
        let boxes = slide::layout_inherited_text(&self.deck, i, &m, &LayoutOpts::default())
            .map_err(|e| JsError::new(&e.0))?;
        Ok(json::boxes(&boxes))
    }
}
