//! wasm entry for charts. Same shape as `PptxText`: open the deck, hand in the canvas measurer,
//! get the laid-out charts of a slide back as JSON (`slide::to_json_list`).
use wasm_bindgen::prelude::*;

use super::slide;
use crate::text::measure::js::{JsMeasurer, WebMeasurer};

#[wasm_bindgen]
pub struct PptxCharts {
    deck: crate::deck::Deck,
}

#[wasm_bindgen]
impl PptxCharts {
    pub fn open(bytes: Vec<u8>) -> Result<PptxCharts, JsError> {
        Ok(PptxCharts {
            deck: crate::deck::Deck::open(bytes).map_err(|e| JsError::new(&e.0))?,
        })
    }

    /// Charts on slide `i`: frame box in slide px plus the chart's rects, paths and text.
    pub fn layout_slide(&self, i: usize, measurer: &JsMeasurer) -> Result<String, JsError> {
        let m = WebMeasurer(measurer);
        let list = slide::layout_slide_charts(&self.deck, i, &m).map_err(|e| JsError::new(&e.0))?;
        Ok(slide::to_json_list(&list))
    }
}
