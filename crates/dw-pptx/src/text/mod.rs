//! Text layout: style inheritance, line breaking, bullets, autofit, vertical text,
//! bidi, and the measurer boundary. Pure functions from the parsed model to laid-out lines.
pub mod bidi;
pub mod bullet;
pub mod font;
pub mod json;
pub mod layout;
pub mod measure;
pub mod resolve;
pub mod slide;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use layout::{layout_body, GlyphRun, LaidOutBody, LayoutOpts, Line};
pub use measure::{FixedMeasurer, FontMetrics, Measurer};
pub use resolve::TextEnv;
