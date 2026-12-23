//! Resolving chart colors, strokes and text styles against the theme and the measurer.
use super::model::{Fmt, TextFmt};
use super::out::Stroke;
use crate::color::{Color, ColorBase, ColorContext, ColorTransform as T, Rgba, SchemeColor};
use crate::model::fill::{Dash, Fill};
use crate::model::theme::{ColorMap, Theme};
use crate::text::font::{css_font, typeface, Script};
use crate::text::measure::{FontMetrics, Measurer};

pub struct Env<'a> {
    pub theme: &'a Theme,
    pub map: &'a ColorMap,
    pub m: &'a dyn Measurer,
}

#[derive(Clone, Debug)]
pub struct Tx {
    pub family: String,
    pub size_px: f64,
    pub bold: bool,
    pub italic: bool,
    pub color: Rgba,
}

const PX_PER_PT: f64 = 96.0 / 72.0;
pub const PX_PER_EMU: f64 = 1.0 / 9525.0;

impl Env<'_> {
    pub fn rgba(&self, c: &Color) -> Rgba {
        c.resolve(&ColorContext {
            theme: self.theme,
            map: self.map,
            ph_color: None,
        })
    }

    pub fn scheme(&self, s: SchemeColor) -> Rgba {
        self.rgba(&Color {
            base: ColorBase::Scheme(s),
            transforms: vec![],
        })
    }

    /// Automatic series/point color: accent 1..6, then darker and lighter cycles.
    pub fn auto_color(&self, i: usize) -> Rgba {
        let acc = [
            SchemeColor::Accent1,
            SchemeColor::Accent2,
            SchemeColor::Accent3,
            SchemeColor::Accent4,
            SchemeColor::Accent5,
            SchemeColor::Accent6,
        ];
        let transforms = match (i / 6) % 4 {
            0 => vec![],
            1 => vec![T::LumMod(60000)],
            2 => vec![T::LumMod(60000), T::LumOff(40000)],
            _ => vec![T::LumMod(50000)],
        };
        self.rgba(&Color {
            base: ColorBase::Scheme(acc[i % 6]),
            transforms,
        })
    }

    /// A solid color for a fill. Gradients use their first stop, patterns their foreground;
    /// pictures cannot be drawn (`None`, caller notes the skip).
    pub fn paint(&self, f: &Fill) -> Option<Rgba> {
        match f {
            Fill::None | Fill::Group | Fill::Blip(_) => None,
            Fill::Solid(c) => Some(self.rgba(c)),
            Fill::Gradient { stops, .. } => stops.first().map(|s| self.rgba(&s.color)),
            Fill::Pattern { fg, .. } => Some(self.rgba(fg)),
        }
    }

    /// Fill for a shape: its own `spPr` wins, else `default`.
    pub fn fill_of(&self, f: &Fmt, default: Option<Rgba>) -> Option<Rgba> {
        match &f.fill {
            Some(x) => self.paint(x),
            None => default,
        }
    }

    pub fn stroke_of(&self, f: &Fmt, default: Option<Stroke>) -> Option<Stroke> {
        let Some(l) = &f.line else { return default };
        let color = match &l.fill {
            Some(Fill::None) => return None,
            Some(x) => self.paint(x),
            None => None,
        };
        let base = default.clone();
        let color = color.or(base.as_ref().map(|b| b.color))?;
        let width =
            l.w.map(|w| (w as f64 * PX_PER_EMU).max(0.5))
                .or(base.as_ref().map(|b| b.width))
                .unwrap_or(1.0);
        let unit = width.max(1.0);
        let dash = match &l.dash {
            Some(Dash::Preset(p)) => dash_pattern(p, unit),
            Some(Dash::Custom(v)) => v
                .iter()
                .flat_map(|(d, s)| [*d as f64 / 100000.0 * unit, *s as f64 / 100000.0 * unit])
                .collect(),
            None => base.map(|b| b.dash).unwrap_or_default(),
        };
        Some(Stroke {
            color,
            width,
            dash,
            round: l.cap.as_deref() == Some("rnd"),
        })
    }

    /// First value set wins, in the order given (most specific first).
    pub fn tx(&self, fmts: &[&TextFmt], def_pt: f64, def_bold: bool, def: Rgba) -> Tx {
        let sz = fmts
            .iter()
            .find_map(|f| f.sz)
            .map(|v| v as f64 / 100.0)
            .unwrap_or(def_pt);
        let latin = fmts.iter().find_map(|f| f.latin.clone());
        let ea = fmts.iter().find_map(|f| f.ea.clone());
        let color = fmts
            .iter()
            .find_map(|f| f.fill.as_ref().and_then(|x| self.paint(x)))
            .unwrap_or(def);
        Tx {
            family: typeface(
                self.theme,
                Script::Latin,
                latin.as_deref(),
                ea.as_deref(),
                None,
                "",
            ),
            size_px: sz * PX_PER_PT,
            bold: fmts.iter().find_map(|f| f.b).unwrap_or(def_bold),
            italic: fmts.iter().find_map(|f| f.i).unwrap_or(false),
            color,
        }
    }

    pub fn font(&self, t: &Tx) -> String {
        css_font(&t.family, Script::EastAsian, t.size_px, t.bold, t.italic)
    }

    pub fn widths(&self, t: &Tx, pieces: &[&str]) -> Vec<f64> {
        if pieces.is_empty() {
            return vec![];
        }
        self.m.widths(&self.font(t), pieces)
    }

    pub fn width(&self, t: &Tx, s: &str) -> f64 {
        self.widths(t, &[s]).first().copied().unwrap_or(0.0)
    }

    pub fn metrics(&self, t: &Tx) -> FontMetrics {
        self.m.metrics(&self.font(t))
    }

    /// Line box height.
    pub fn lh(&self, t: &Tx) -> f64 {
        let m = self.metrics(t);
        m.ascent + m.descent
    }
}

fn dash_pattern(p: &str, w: f64) -> Vec<f64> {
    let (d, s): (&[f64], &[f64]) = match p {
        "solid" => return vec![],
        "dot" | "sysDot" => (&[1.0], &[1.0]),
        "sysDash" => (&[3.0], &[1.0]),
        "dash" => (&[4.0], &[3.0]),
        "lgDash" => (&[8.0], &[3.0]),
        "dashDot" | "sysDashDot" => (&[4.0, 1.0], &[3.0, 3.0]),
        "lgDashDot" => (&[8.0, 1.0], &[3.0, 3.0]),
        "lgDashDotDot" | "sysDashDotDot" => (&[8.0, 1.0, 1.0], &[3.0, 3.0, 3.0]),
        _ => return vec![],
    };
    let mut out = Vec::new();
    for (a, b) in d.iter().zip(s.iter()) {
        out.push(a * w);
        out.push(b * w);
    }
    out
}
