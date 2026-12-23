//! Charts: `c:chartSpace` → plain layout structs (rects, paths, text). Drawn by the
//! webview from these; no DisplayList dependency.
//!
//! Supported: bar/column (clustered, stacked, 100 %), line, area, pie, doughnut, scatter, radar,
//! with axes, gridlines, legend, title and data labels. 3D variants draw flat. Other chart types
//! draw their frame and title and emit a `Skip`.
pub mod fmt;
pub mod layout;
pub mod model;
pub mod out;
mod pie;
mod radar;
pub mod slide;
mod style;
#[cfg(feature = "wasm-charts")]
pub mod wasm;

pub use layout::layout;
pub use model::{parse, parse_bytes, ChartSpace};
pub use out::{to_json, ChartLayout, Item};
pub use style::Env;
