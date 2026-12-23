//! wasm-bindgen boundary. Keep it thin: the engine API lives in the Rust modules.
use crate::text::layout::LayoutOpts;
use crate::text::measure::js::{JsMeasurer, WebMeasurer};
use wasm_bindgen::prelude::*;

/// Crate version. The webview calls this to prove the module loaded.
#[wasm_bindgen]
pub fn version() -> String {
    crate::version().to_string()
}

/// Round-trip probe: returns `n + 1`. Used by the empty-call smoke test.
#[wasm_bindgen]
pub fn ping(n: u32) -> u32 {
    n.wrapping_add(1)
}

/// True when the bytes start like a ZIP container (OOXML package).
#[wasm_bindgen]
pub fn looks_like_zip(bytes: &[u8]) -> bool {
    crate::pkg::looks_like_zip(bytes)
}

fn js_err(e: crate::error::Error) -> JsError {
    JsError::new(&e.0)
}

fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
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

/// An opened presentation. Open once, then ask for text, edit, and save.
#[wasm_bindgen]
pub struct PptxDeck {
    deck: crate::deck::Deck,
}

#[wasm_bindgen]
impl PptxDeck {
    /// Open a `.pptx`. Throws when the bytes are not a readable presentation.
    pub fn open(bytes: Vec<u8>) -> Result<PptxDeck, JsError> {
        Ok(PptxDeck {
            deck: crate::deck::Deck::open(bytes).map_err(js_err)?,
        })
    }

    pub fn slide_count(&self) -> usize {
        self.deck.slide_count()
    }

    /// Slide size in EMU as `[cx, cy]` (divide by 9525 for 96 dpi pixels).
    pub fn slide_size(&self) -> Vec<f64> {
        let s = self.deck.slide_size();
        vec![s.cx as f64, s.cy as f64]
    }

    /// Display list of slide `i` as JSON (`{"w","h","c":[…]}`, format in `render/mod.rs`):
    /// shapes, text, tables and chart slots in drawing order. `measurer` is the canvas
    /// measurer (`pptx-measure.ts`); `refit` recomputes `normAutofit` shrinking after an edit.
    pub fn display_list(
        &self,
        i: usize,
        measurer: &JsMeasurer,
        refit: bool,
    ) -> Result<String, JsError> {
        let m = WebMeasurer(measurer);
        let dl = crate::render::render_slide_with(&self.deck, i, &m, &LayoutOpts { refit })
            .map_err(js_err)?;
        Ok(crate::render::to_json(&dl))
    }

    /// Bytes of a package part a display list names (`ppt/media/image1.png`). Throws when missing.
    pub fn media(&self, path: &str) -> Result<Vec<u8>, JsError> {
        self.deck.media(path).map_err(js_err)
    }

    /// Chart frames on slide `i`. When > 0 the webview loads the separate chart wasm (`PptxCharts`).
    pub fn slide_chart_count(&self, i: usize) -> Result<usize, JsError> {
        self.deck.slide_chart_count(i).map_err(js_err)
    }

    /// JSON array of the paragraphs' plain text on slide `i`.
    pub fn slide_text(&self, i: usize) -> Result<String, JsError> {
        let lines = self.deck.slide_text(i).map_err(js_err)?;
        let mut out = String::from("[");
        for (n, l) in lines.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            json_str(&mut out, l);
        }
        out.push(']');
        Ok(out)
    }

    /// JSON array of editable spots on slide `i`:
    /// `{id, kind: "shape"|"group"|"cell", shapeId, name, text, locked}`.
    pub fn spots(&self, i: usize) -> Result<String, JsError> {
        use crate::edit::SpotKind;
        let spots = self.deck.spots(i).map_err(js_err)?;
        let mut out = String::from("[");
        for (n, s) in spots.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            json_str(&mut out, &s.id);
            out.push_str(",\"kind\":");
            json_str(
                &mut out,
                match s.kind {
                    SpotKind::Shape => "shape",
                    SpotKind::GroupChild => "group",
                    SpotKind::Cell => "cell",
                },
            );
            out.push_str(&format!(",\"shapeId\":{},\"name\":", s.shape_id));
            json_str(&mut out, &s.shape_name);
            out.push_str(",\"text\":");
            json_str(&mut out, &s.text);
            out.push_str(&format!(",\"locked\":{}}}", s.locked));
        }
        out.push(']');
        Ok(out)
    }

    /// Editable spots of slide `i` with their place on the slide (tap → spot), in drawing order:
    /// `{id, kind, shapeId, name, text, locked, hint, multi, m, lw, lh, b}` (`spotgeom.rs`).
    pub fn spots_geom(
        &self,
        i: usize,
        measurer: &JsMeasurer,
        refit: bool,
    ) -> Result<String, JsError> {
        let m = WebMeasurer(measurer);
        crate::spotgeom::spots_json(&self.deck, i, &m, &LayoutOpts { refit }).map_err(js_err)
    }

    /// Laid-out text lines of slide `i` for matching a search (`spotgeom::find_lines_json`).
    pub fn find_lines(
        &self,
        i: usize,
        measurer: &JsMeasurer,
        refit: bool,
    ) -> Result<String, JsError> {
        let m = WebMeasurer(measurer);
        crate::spotgeom::find_lines_json(&self.deck, i, &m, &LayoutOpts { refit }).map_err(js_err)
    }

    /// Distinct characters of the document text, for font subset preloading.
    pub fn charset(&self) -> Result<String, JsError> {
        self.deck.charset().map_err(js_err)
    }

    /// Set one spot's text; returns the slide index to redraw.
    pub fn set_text(&mut self, id: &str, text: &str) -> Result<usize, JsError> {
        self.deck.set_text(id, text).map_err(js_err)
    }

    /// Replace in all slides. Returns `[count, ...changedSlideIndices]`.
    pub fn replace_all(
        &mut self,
        find: &str,
        repl: &str,
        match_case: bool,
    ) -> Result<Vec<u32>, JsError> {
        let r = self
            .deck
            .replace_all(find, repl, match_case)
            .map_err(js_err)?;
        let mut v = vec![r.count as u32];
        v.extend(r.changed_slides.iter().map(|&i| i as u32));
        Ok(v)
    }

    pub fn is_dirty(&self) -> bool {
        self.deck.is_dirty()
    }

    /// The package with edits applied (the original bytes when nothing changed).
    pub fn save(&self) -> Result<Vec<u8>, JsError> {
        self.deck.save().map_err(js_err)
    }

    /// Treat the current state as the new original, after the saved bytes were stored.
    pub fn commit(&mut self) -> Result<(), JsError> {
        self.deck.commit().map_err(js_err)
    }
}
