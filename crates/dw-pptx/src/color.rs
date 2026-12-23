//! DrawingML colors (ECMA-376 Part 1 §20.1.2.3): base color + transform list, and
//! resolution to RGBA against a theme and a color map.
//!
//! Units: percentages and angles are the raw OOXML integers (`100000` = 100 %,
//! angle `60000` = 1 degree) so the model stays lossless; `resolve` converts.

use crate::model::theme::{ColorMap, Theme};

/// 8-bit RGB plus alpha (0..=255).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Rgba { r, g, b, a: 255 }
    }
    /// `#rrggbb` (alpha dropped); the form canvas code wants plus a separate alpha.
    pub fn hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Scheme color names as written in `a:schemeClr/@val` (ST_SchemeColorVal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeColor {
    Bg1,
    Tx1,
    Bg2,
    Tx2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
    Hlink,
    FolHlink,
    Dk1,
    Lt1,
    Dk2,
    Lt2,
    /// Placeholder color (`phClr`): replaced by the style reference's color.
    PhClr,
}

impl SchemeColor {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "bg1" => Self::Bg1,
            "tx1" => Self::Tx1,
            "bg2" => Self::Bg2,
            "tx2" => Self::Tx2,
            "accent1" => Self::Accent1,
            "accent2" => Self::Accent2,
            "accent3" => Self::Accent3,
            "accent4" => Self::Accent4,
            "accent5" => Self::Accent5,
            "accent6" => Self::Accent6,
            "hlink" => Self::Hlink,
            "folHlink" => Self::FolHlink,
            "dk1" => Self::Dk1,
            "lt1" => Self::Lt1,
            "dk2" => Self::Dk2,
            "lt2" => Self::Lt2,
            "phClr" => Self::PhClr,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ColorBase {
    Srgb(u8, u8, u8),
    /// `a:scrgbClr`, each channel in 1/1000 percent (linear RGB).
    ScRgb(i64, i64, i64),
    /// `a:hslClr`: hue (60000ths of a degree), saturation and luminance (1/1000 percent).
    Hsl {
        hue: i64,
        sat: i64,
        lum: i64,
    },
    /// `a:sysClr`: system color name plus the cached `lastClr`.
    Sys {
        name: String,
        last: Option<(u8, u8, u8)>,
    },
    /// `a:prstClr` preset name (`red`, `black`, ...).
    Prst(String),
    Scheme(SchemeColor),
}

/// One color child element. Names follow the schema; values are raw integers.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorTransform {
    Tint(i64),
    Shade(i64),
    Comp,
    Inv,
    Gray,
    Alpha(i64),
    AlphaOff(i64),
    AlphaMod(i64),
    Hue(i64),
    HueOff(i64),
    HueMod(i64),
    Sat(i64),
    SatOff(i64),
    SatMod(i64),
    Lum(i64),
    LumOff(i64),
    LumMod(i64),
    Red(i64),
    RedOff(i64),
    RedMod(i64),
    Green(i64),
    GreenOff(i64),
    GreenMod(i64),
    Blue(i64),
    BlueOff(i64),
    BlueMod(i64),
    Gamma,
    InvGamma,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub base: ColorBase,
    pub transforms: Vec<ColorTransform>,
}

/// What a color needs to become RGBA.
pub struct ColorContext<'a> {
    pub theme: &'a Theme,
    pub map: &'a ColorMap,
    /// Value of `phClr` (the color of the referencing style entry), when known.
    pub ph_color: Option<Rgba>,
}

impl Color {
    pub fn srgb(r: u8, g: u8, b: u8) -> Self {
        Color {
            base: ColorBase::Srgb(r, g, b),
            transforms: vec![],
        }
    }

    /// Resolve to RGBA. Unknown names fall back to black so a drawing is never skipped.
    pub fn resolve(&self, cx: &ColorContext) -> Rgba {
        let mut c = match &self.base {
            ColorBase::Srgb(r, g, b) => Rgba::rgb(*r, *g, *b),
            ColorBase::ScRgb(r, g, b) => {
                let f = |v: i64| linear_to_srgb8(v as f64 / 100000.0);
                Rgba::rgb(f(*r), f(*g), f(*b))
            }
            ColorBase::Hsl { hue, sat, lum } => {
                let (r, g, b) = hsl_to_rgb(
                    *hue as f64 / 60000.0,
                    *sat as f64 / 100000.0,
                    *lum as f64 / 100000.0,
                );
                Rgba::rgb(to8(r), to8(g), to8(b))
            }
            ColorBase::Sys { name, last } => match (last, sys_color(name)) {
                (_, Some(c)) => Rgba::rgb(c.0, c.1, c.2),
                (Some(c), None) => Rgba::rgb(c.0, c.1, c.2),
                _ => Rgba::rgb(0, 0, 0),
            },
            ColorBase::Prst(name) => preset_color(name)
                .map(|c| Rgba::rgb(c.0, c.1, c.2))
                .unwrap_or(Rgba::rgb(0, 0, 0)),
            ColorBase::Scheme(s) => match s {
                SchemeColor::PhClr => cx.ph_color.unwrap_or(Rgba::rgb(0, 0, 0)),
                other => {
                    let slot = cx.map.slot(*other);
                    let (r, g, b) = cx.theme.colors.get(slot);
                    Rgba::rgb(r, g, b)
                }
            },
        };
        for t in &self.transforms {
            c = apply_transform(c, t);
        }
        c
    }
}

fn to8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_to_srgb8(v: f64) -> u8 {
    to8(linear_to_srgb(v))
}

pub fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-12 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() < 1e-12 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-12 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s <= 0.0 {
        return (l, l, l);
    }
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

fn pct(v: i64) -> f64 {
    v as f64 / 100000.0
}

fn with_hsl(c: Rgba, f: impl FnOnce(&mut f64, &mut f64, &mut f64)) -> Rgba {
    let (mut h, mut s, mut l) =
        rgb_to_hsl(c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0);
    f(&mut h, &mut s, &mut l);
    let (r, g, b) = hsl_to_rgb(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    Rgba {
        r: to8(r),
        g: to8(g),
        b: to8(b),
        a: c.a,
    }
}

fn with_channel(c: Rgba, idx: usize, f: impl FnOnce(f64) -> f64) -> Rgba {
    let mut v = [c.r, c.g, c.b].map(|x| x as f64 / 255.0);
    v[idx] = f(v[idx]).clamp(0.0, 1.0);
    Rgba {
        r: to8(v[0]),
        g: to8(v[1]),
        b: to8(v[2]),
        a: c.a,
    }
}

fn map_linear(c: Rgba, f: impl Fn(f64) -> f64) -> Rgba {
    let g = |x: u8| linear_to_srgb8(f(srgb_to_linear(x as f64 / 255.0)));
    Rgba {
        r: g(c.r),
        g: g(c.g),
        b: g(c.b),
        a: c.a,
    }
}

fn apply_transform(c: Rgba, t: &ColorTransform) -> Rgba {
    use ColorTransform::*;
    let alpha = |c: Rgba, f: &dyn Fn(f64) -> f64| Rgba {
        a: to8(f(c.a as f64 / 255.0)),
        ..c
    };
    match t {
        // tint = fraction of the color kept (rest is white); shade = fraction kept (rest is black); in linear RGB.
        Tint(v) => map_linear(c, |x| x * pct(*v) + (1.0 - pct(*v))),
        Shade(v) => map_linear(c, |x| x * pct(*v)),
        Comp => with_hsl(c, |h, _, _| *h = (*h + 180.0).rem_euclid(360.0)),
        Inv => Rgba {
            r: 255 - c.r,
            g: 255 - c.g,
            b: 255 - c.b,
            a: c.a,
        },
        Gray => {
            let y = (0.299 * c.r as f64 + 0.587 * c.g as f64 + 0.114 * c.b as f64).round() as u8;
            Rgba {
                r: y,
                g: y,
                b: y,
                a: c.a,
            }
        }
        Alpha(v) => alpha(c, &|_| pct(*v)),
        AlphaOff(v) => alpha(c, &|a| a + pct(*v)),
        AlphaMod(v) => alpha(c, &|a| a * pct(*v)),
        Hue(v) => with_hsl(c, |h, _, _| *h = (*v as f64 / 60000.0).rem_euclid(360.0)),
        HueOff(v) => with_hsl(c, |h, _, _| {
            *h = (*h + *v as f64 / 60000.0).rem_euclid(360.0)
        }),
        HueMod(v) => with_hsl(c, |h, _, _| *h = (*h * pct(*v)).rem_euclid(360.0)),
        Sat(v) => with_hsl(c, |_, s, _| *s = pct(*v)),
        SatOff(v) => with_hsl(c, |_, s, _| *s += pct(*v)),
        SatMod(v) => with_hsl(c, |_, s, _| *s *= pct(*v)),
        Lum(v) => with_hsl(c, |_, _, l| *l = pct(*v)),
        LumOff(v) => with_hsl(c, |_, _, l| *l += pct(*v)),
        LumMod(v) => with_hsl(c, |_, _, l| *l *= pct(*v)),
        Red(v) => with_channel(c, 0, |_| pct(*v)),
        RedOff(v) => with_channel(c, 0, |x| x + pct(*v)),
        RedMod(v) => with_channel(c, 0, |x| x * pct(*v)),
        Green(v) => with_channel(c, 1, |_| pct(*v)),
        GreenOff(v) => with_channel(c, 1, |x| x + pct(*v)),
        GreenMod(v) => with_channel(c, 1, |x| x * pct(*v)),
        Blue(v) => with_channel(c, 2, |_| pct(*v)),
        BlueOff(v) => with_channel(c, 2, |x| x + pct(*v)),
        BlueMod(v) => with_channel(c, 2, |x| x * pct(*v)),
        Gamma => gamma(c, true),
        InvGamma => gamma(c, false),
    }
}

/// `gamma` converts sRGB values to linear-light values, `invGamma` the other way (rarely written).
fn gamma(c: Rgba, forward: bool) -> Rgba {
    let f = |x: u8| {
        let v = x as f64 / 255.0;
        to8(if forward {
            srgb_to_linear(v)
        } else {
            linear_to_srgb(v)
        })
    };
    Rgba {
        r: f(c.r),
        g: f(c.g),
        b: f(c.b),
        a: c.a,
    }
}

/// `a:sysClr/@val` names whose value is fixed (the rest use `lastClr`).
fn sys_color(name: &str) -> Option<(u8, u8, u8)> {
    Some(match name {
        "windowText" | "btnText" | "captionText" | "menuText" | "infoText" => (0, 0, 0),
        "window" | "btnHighlight" | "highlightText" | "menu" | "infoBk" => (255, 255, 255),
        "btnFace" | "3dLight" | "bg" => (240, 240, 240),
        "grayText" => (128, 128, 128),
        "highlight" => (51, 153, 255),
        "hotLight" => (0, 102, 204),
        _ => return None,
    })
}

/// ST_PresetColorVal (CSS-style names the schema lists).
const PRESET: &[(&str, (u8, u8, u8))] = &[
    ("aliceBlue", (240, 248, 255)),
    ("antiqueWhite", (250, 235, 215)),
    ("aqua", (0, 255, 255)),
    ("aquamarine", (127, 255, 212)),
    ("azure", (240, 255, 255)),
    ("beige", (245, 245, 220)),
    ("bisque", (255, 228, 196)),
    ("black", (0, 0, 0)),
    ("blanchedAlmond", (255, 235, 205)),
    ("blue", (0, 0, 255)),
    ("blueViolet", (138, 43, 226)),
    ("brown", (165, 42, 42)),
    ("burlyWood", (222, 184, 135)),
    ("cadetBlue", (95, 158, 160)),
    ("chartreuse", (127, 255, 0)),
    ("chocolate", (210, 105, 30)),
    ("coral", (255, 127, 80)),
    ("cornflowerBlue", (100, 149, 237)),
    ("cornsilk", (255, 248, 220)),
    ("crimson", (220, 20, 60)),
    ("cyan", (0, 255, 255)),
    ("darkBlue", (0, 0, 139)),
    ("darkCyan", (0, 139, 139)),
    ("darkGoldenrod", (184, 134, 11)),
    ("darkGray", (169, 169, 169)),
    ("darkGreen", (0, 100, 0)),
    ("darkGrey", (169, 169, 169)),
    ("darkKhaki", (189, 183, 107)),
    ("darkMagenta", (139, 0, 139)),
    ("darkOliveGreen", (85, 107, 47)),
    ("darkOrange", (255, 140, 0)),
    ("darkOrchid", (153, 50, 204)),
    ("darkRed", (139, 0, 0)),
    ("darkSalmon", (233, 150, 122)),
    ("darkSeaGreen", (143, 188, 143)),
    ("darkSlateBlue", (72, 61, 139)),
    ("darkSlateGray", (47, 79, 79)),
    ("darkSlateGrey", (47, 79, 79)),
    ("darkTurquoise", (0, 206, 209)),
    ("darkViolet", (148, 0, 211)),
    ("deepPink", (255, 20, 147)),
    ("deepSkyBlue", (0, 191, 255)),
    ("dimGray", (105, 105, 105)),
    ("dimGrey", (105, 105, 105)),
    ("dkBlue", (0, 0, 139)),
    ("dkCyan", (0, 139, 139)),
    ("dkGoldenrod", (184, 134, 11)),
    ("dkGray", (169, 169, 169)),
    ("dkGreen", (0, 100, 0)),
    ("dkGrey", (169, 169, 169)),
    ("dkKhaki", (189, 183, 107)),
    ("dkMagenta", (139, 0, 139)),
    ("dkOliveGreen", (85, 107, 47)),
    ("dkOrange", (255, 140, 0)),
    ("dkOrchid", (153, 50, 204)),
    ("dkRed", (139, 0, 0)),
    ("dkSalmon", (233, 150, 122)),
    ("dkSeaGreen", (143, 188, 143)),
    ("dkSlateBlue", (72, 61, 139)),
    ("dkSlateGray", (47, 79, 79)),
    ("dkSlateGrey", (47, 79, 79)),
    ("dkTurquoise", (0, 206, 209)),
    ("dkViolet", (148, 0, 211)),
    ("dodgerBlue", (30, 144, 255)),
    ("firebrick", (178, 34, 34)),
    ("floralWhite", (255, 250, 240)),
    ("forestGreen", (34, 139, 34)),
    ("fuchsia", (255, 0, 255)),
    ("gainsboro", (220, 220, 220)),
    ("ghostWhite", (248, 248, 255)),
    ("gold", (255, 215, 0)),
    ("goldenrod", (218, 165, 32)),
    ("gray", (128, 128, 128)),
    ("green", (0, 128, 0)),
    ("greenYellow", (173, 255, 47)),
    ("grey", (128, 128, 128)),
    ("honeydew", (240, 255, 240)),
    ("hotPink", (255, 105, 180)),
    ("indianRed", (205, 92, 92)),
    ("indigo", (75, 0, 130)),
    ("ivory", (255, 255, 240)),
    ("khaki", (240, 230, 140)),
    ("lavender", (230, 230, 250)),
    ("lavenderBlush", (255, 240, 245)),
    ("lawnGreen", (124, 252, 0)),
    ("lemonChiffon", (255, 250, 205)),
    ("lightBlue", (173, 216, 230)),
    ("lightCoral", (240, 128, 128)),
    ("lightCyan", (224, 255, 255)),
    ("lightGoldenrodYellow", (250, 250, 210)),
    ("lightGray", (211, 211, 211)),
    ("lightGreen", (144, 238, 144)),
    ("lightGrey", (211, 211, 211)),
    ("lightPink", (255, 182, 193)),
    ("lightSalmon", (255, 160, 122)),
    ("lightSeaGreen", (32, 178, 170)),
    ("lightSkyBlue", (135, 206, 250)),
    ("lightSlateGray", (119, 136, 153)),
    ("lightSlateGrey", (119, 136, 153)),
    ("lightSteelBlue", (176, 196, 222)),
    ("lightYellow", (255, 255, 224)),
    ("lime", (0, 255, 0)),
    ("limeGreen", (50, 205, 50)),
    ("linen", (250, 240, 230)),
    ("ltBlue", (173, 216, 230)),
    ("ltCoral", (240, 128, 128)),
    ("ltCyan", (224, 255, 255)),
    ("ltGoldenrodYellow", (250, 250, 210)),
    ("ltGray", (211, 211, 211)),
    ("ltGreen", (144, 238, 144)),
    ("ltGrey", (211, 211, 211)),
    ("ltPink", (255, 182, 193)),
    ("ltSalmon", (255, 160, 122)),
    ("ltSeaGreen", (32, 178, 170)),
    ("ltSkyBlue", (135, 206, 250)),
    ("ltSlateGray", (119, 136, 153)),
    ("ltSlateGrey", (119, 136, 153)),
    ("ltSteelBlue", (176, 196, 222)),
    ("ltYellow", (255, 255, 224)),
    ("magenta", (255, 0, 255)),
    ("maroon", (128, 0, 0)),
    ("medAquamarine", (102, 205, 170)),
    ("medBlue", (0, 0, 205)),
    ("medOrchid", (186, 85, 211)),
    ("medPurple", (147, 112, 219)),
    ("medSeaGreen", (60, 179, 113)),
    ("medSlateBlue", (123, 104, 238)),
    ("medSpringGreen", (0, 250, 154)),
    ("medTurquoise", (72, 209, 204)),
    ("medVioletRed", (199, 21, 133)),
    ("mediumAquamarine", (102, 205, 170)),
    ("mediumBlue", (0, 0, 205)),
    ("mediumOrchid", (186, 85, 211)),
    ("mediumPurple", (147, 112, 219)),
    ("mediumSeaGreen", (60, 179, 113)),
    ("mediumSlateBlue", (123, 104, 238)),
    ("mediumSpringGreen", (0, 250, 154)),
    ("mediumTurquoise", (72, 209, 204)),
    ("mediumVioletRed", (199, 21, 133)),
    ("midnightBlue", (25, 25, 112)),
    ("mintCream", (245, 255, 250)),
    ("mistyRose", (255, 228, 225)),
    ("moccasin", (255, 228, 181)),
    ("navajoWhite", (255, 222, 173)),
    ("navy", (0, 0, 128)),
    ("oldLace", (253, 245, 230)),
    ("olive", (128, 128, 0)),
    ("oliveDrab", (107, 142, 35)),
    ("orange", (255, 165, 0)),
    ("orangeRed", (255, 69, 0)),
    ("orchid", (218, 112, 214)),
    ("paleGoldenrod", (238, 232, 170)),
    ("paleGreen", (152, 251, 152)),
    ("paleTurquoise", (175, 238, 238)),
    ("paleVioletRed", (219, 112, 147)),
    ("papayaWhip", (255, 239, 213)),
    ("peachPuff", (255, 218, 185)),
    ("peru", (205, 133, 63)),
    ("pink", (255, 192, 203)),
    ("plum", (221, 160, 221)),
    ("powderBlue", (176, 224, 230)),
    ("purple", (128, 0, 128)),
    ("red", (255, 0, 0)),
    ("rosyBrown", (188, 143, 143)),
    ("royalBlue", (65, 105, 225)),
    ("saddleBrown", (139, 69, 19)),
    ("salmon", (250, 128, 114)),
    ("sandyBrown", (244, 164, 96)),
    ("seaGreen", (46, 139, 87)),
    ("seaShell", (255, 245, 238)),
    ("sienna", (160, 82, 45)),
    ("silver", (192, 192, 192)),
    ("skyBlue", (135, 206, 235)),
    ("slateBlue", (106, 90, 205)),
    ("slateGray", (112, 128, 144)),
    ("slateGrey", (112, 128, 144)),
    ("snow", (255, 250, 250)),
    ("springGreen", (0, 255, 127)),
    ("steelBlue", (70, 130, 180)),
    ("tan", (210, 180, 140)),
    ("teal", (0, 128, 128)),
    ("thistle", (216, 191, 216)),
    ("tomato", (255, 99, 71)),
    ("turquoise", (64, 224, 208)),
    ("violet", (238, 130, 238)),
    ("wheat", (245, 222, 179)),
    ("white", (255, 255, 255)),
    ("whiteSmoke", (245, 245, 245)),
    ("yellow", (255, 255, 0)),
    ("yellowGreen", (154, 205, 50)),
];

pub fn preset_color(name: &str) -> Option<(u8, u8, u8)> {
    PRESET.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::theme::{ColorMap, Theme, ThemeSlot};

    fn cx<'a>(theme: &'a Theme, map: &'a ColorMap) -> ColorContext<'a> {
        ColorContext {
            theme,
            map,
            ph_color: None,
        }
    }

    #[test]
    fn srgb_and_lum_mod_off() {
        let (t, m) = (Theme::office_default(), ColorMap::default_map());
        let c = Color {
            base: ColorBase::Srgb(0x44, 0x72, 0xC4),
            transforms: vec![ColorTransform::LumMod(75000)],
        };
        let r = c.resolve(&cx(&t, &m));
        // 4472C4 darkened to 75% luminance: PowerPoint shows 2F5597.
        assert!(
            (r.r as i32 - 0x2F).abs() <= 2
                && (r.g as i32 - 0x55).abs() <= 2
                && (r.b as i32 - 0x97).abs() <= 2,
            "{r:?}"
        );
        let c = Color {
            base: ColorBase::Srgb(0x44, 0x72, 0xC4),
            transforms: vec![ColorTransform::LumMod(20000), ColorTransform::LumOff(80000)],
        };
        let r = c.resolve(&cx(&t, &m));
        assert!(
            (r.r as i32 - 0xDA).abs() <= 2
                && (r.g as i32 - 0xE3).abs() <= 2
                && (r.b as i32 - 0xF3).abs() <= 2,
            "{r:?}"
        );
    }

    #[test]
    fn scheme_goes_through_map() {
        let t = Theme::office_default();
        let m = ColorMap::default_map();
        let bg1 = Color {
            base: ColorBase::Scheme(SchemeColor::Bg1),
            transforms: vec![],
        };
        assert_eq!(bg1.resolve(&cx(&t, &m)), Rgba::rgb(255, 255, 255));
        let tx1 = Color {
            base: ColorBase::Scheme(SchemeColor::Tx1),
            transforms: vec![],
        };
        assert_eq!(tx1.resolve(&cx(&t, &m)), Rgba::rgb(0, 0, 0));
        let mut swapped = m.clone();
        swapped.bg1 = ThemeSlot::Dk1;
        assert_eq!(bg1.resolve(&cx(&t, &swapped)), Rgba::rgb(0, 0, 0));
    }

    #[test]
    fn alpha_and_ph_color() {
        let (t, m) = (Theme::office_default(), ColorMap::default_map());
        let ph = Color {
            base: ColorBase::Scheme(SchemeColor::PhClr),
            transforms: vec![ColorTransform::Alpha(50000)],
        };
        let r = ph.resolve(&ColorContext {
            theme: &t,
            map: &m,
            ph_color: Some(Rgba::rgb(10, 20, 30)),
        });
        assert_eq!((r.r, r.g, r.b, r.a), (10, 20, 30, 128));
    }

    #[test]
    fn preset_names_sorted_and_found() {
        assert_eq!(preset_color("red"), Some((255, 0, 0)));
        assert_eq!(preset_color("nope"), None);
    }
}
