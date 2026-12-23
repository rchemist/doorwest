//! DoorWest PPTX engine.
//!
//! Package reading, layout, drawing commands and byte-range save live in the modules below.

#[cfg(feature = "chart")]
pub mod chart;
pub mod color;
pub mod deck;
pub mod edit;
pub mod error;
pub mod geom;
pub mod model;
pub mod opc;
pub mod pkg;
pub mod render;
pub mod spotgeom;
pub mod style;
pub mod table;
pub mod text;
pub mod xml;

#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(all(feature = "wasm", feature = "wasm-charts"))]
compile_error!("features `wasm` and `wasm-charts` build two separate artifacts; enable only one");

/// Engine version string (crate version), shown in logs and in the vendored-build record.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
