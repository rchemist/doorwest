//! Drawing command list: a slide becomes a flat list of commands that the canvas
//! side (`apps/mobile/src/pptx-draw.ts`) executes in order. Everything here is slide pixels
//! (96 dpi, EMU / 9525); text layout joins from `crate::text`.
//!
//! JSON, one command per array: `["x",[a,b,c,d,e,f]]` transform, `["S"]` save, `["R"]` restore,
//! `["c",path]` clip, `["f",path,paint]` fill, `["s",path,stroke]` stroke,
//! `["i",media,[x,y,w,h],src,alpha]` image, `["r",[x,y,w,h],paint,stroke]` rectangle,
//! `["k",reason]` skipped effect, `["T",text,x,y,font,color,a,letterSpacing,kerning,rtl,outline,decor]`
//! one run of text (`decor` = `[[x0,x1,y,thickness,dash],…]` underline and strike segments),
//! `["C",index,id,[x,y,w,h]]` a chart slot. A path is SVG path data for `Path2D`, in the current space.
mod json;
mod slide;
mod table;
mod text;

pub use json::to_json;
pub use slide::{
    context as render_context, slide as render_slide, slide_with as render_slide_with,
};

use crate::color::Rgba;
use crate::geom::Mat;
use crate::model::fill::{Dash, LineEnd, LineJoin};

/// Slide-pixel rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Picture tiling (`a:tile`), in the current space.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub x: f32,
    pub y: f32,
    /// Scale of the image's natural size (1.0 = 100 %): the tile is `image px × (sx, sy)`.
    /// The draw side knows the bitmap size.
    pub sx: f32,
    pub sy: f32,
    /// `x|y|xy` (empty = none)
    pub flip: String,
}

/// What a path is filled with.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Rgba),
    Linear {
        from: (f32, f32),
        to: (f32, f32),
        stops: Vec<(f32, Rgba)>,
    },
    /// Radial: `from` circle (x, y, r) to the `to` ellipse (x, y, rx, ry). `square` is the
    /// `rect` path gradient: its edge is the rectangle around that ellipse, not the ellipse.
    Radial {
        from: (f32, f32, f32),
        to: (f32, f32, f32, f32),
        stops: Vec<(f32, Rgba)>,
        square: bool,
    },
    /// Image stretched over `dst`; `src` = `[left, top, right, bottom]` cut off the image.
    Image {
        media: String,
        dst: Rect,
        src: Option<Rect>,
        alpha: f32,
    },
    /// Image tiled, anchored at (`x`, `y`).
    Tiled {
        media: String,
        alpha: f32,
        tile: Tile,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// px
    pub width: f32,
    pub paint: Paint,
    pub dash: Option<Dash>,
    /// `butt|round|square`
    pub cap: String,
    pub join: Option<LineJoin>,
    pub head: Option<LineEnd>,
    pub tail: Option<LineEnd>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Replaces the current transform (the canvas side keeps its zoom and device scale before it).
    Transform(Mat),
    Save,
    Restore,
    Clip(String),
    Fill {
        path: String,
        paint: Paint,
    },
    Stroke {
        path: String,
        stroke: Stroke,
    },
    /// Image drawn to `dst` in the current space; `src` = `[left, top, right, bottom]`, the
    /// fraction cut off each edge of the image (`a:srcRect`).
    Image {
        media: String,
        dst: Rect,
        src: Option<Rect>,
        alpha: f32,
    },
    /// Plain rectangle (tables, charts): fill and/or stroke in the current space.
    Rect {
        rect: Rect,
        paint: Option<Paint>,
        stroke: Option<Stroke>,
    },
    /// One run of text, drawn with `fillText` at its baseline start in the current space.
    Text(Box<TextRun>),
    /// A chart frame: the canvas side hands `rect` (frame-local px, origin at the frame's
    /// top-left in the current space) to a chart drawer. `index` is the chart's place in the
    /// chart layout list of the slide (`chart::layout_slide_charts`), `id` the shape id.
    Chart {
        index: u32,
        id: u32,
        rect: Rect,
    },
    /// An effect the engine does not draw; the canvas side logs each reason once.
    Skip(&'static str),
}

/// One run of laid-out text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    /// Left edge (also for right-to-left runs) and baseline.
    pub x: f32,
    pub y: f32,
    /// CSS `font` shorthand: the string the text was measured with.
    pub font: String,
    pub color: Rgba,
    pub letter_spacing: f32,
    pub kerning: bool,
    pub rtl: bool,
    /// Outline width, px (the glyphs are also stroked).
    pub outline: Option<f32>,
    /// Underline and strike-through segments.
    pub decor: Vec<Decor>,
}

/// A horizontal segment `x0..x1` at height `y`, `w` thick, in the run's colour.
/// `dash`: 0 solid, 1 dotted, 2 dashed, 3 wavy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decor {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub w: f32,
    pub dash: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayList {
    /// Slide size, px.
    pub width: f32,
    pub height: f32,
    pub cmds: Vec<Cmd>,
}

impl DisplayList {
    pub fn new(width: f32, height: f32) -> Self {
        DisplayList {
            width,
            height,
            cmds: Vec::new(),
        }
    }
    /// Every effect that was skipped, each once.
    pub fn skips(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for c in &self.cmds {
            if let Cmd::Skip(r) = c {
                if !out.contains(r) {
                    out.push(r);
                }
            }
        }
        out
    }
}

/// EMU → px.
pub(crate) const EMU_PX: f32 = 9525.0;

/// Solid paint from a colour.
pub(crate) fn solid(c: Rgba) -> Paint {
    Paint::Solid(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_are_listed_once() {
        let mut dl = DisplayList::new(1280.0, 720.0);
        dl.cmds.push(Cmd::Skip("effects"));
        dl.cmds.push(Cmd::Skip("pattern"));
        dl.cmds.push(Cmd::Skip("effects"));
        assert_eq!(dl.skips(), vec!["effects", "pattern"]);
        assert_eq!(
            to_json(&dl),
            r#"{"w":1280,"h":720,"c":[["k","effects"],["k","pattern"],["k","effects"]]}"#
        );
    }

    #[test]
    fn every_command_encodes() {
        let stop = vec![
            (0.0, Rgba::rgb(1, 2, 3)),
            (
                1.0,
                Rgba {
                    a: 127,
                    ..Rgba::rgb(4, 5, 6)
                },
            ),
        ];
        let mut dl = DisplayList::new(1280.0, 720.0);
        dl.cmds = vec![
            Cmd::Transform(Mat {
                a: 0.5,
                d: -0.5,
                e: 10.0,
                f: 20.0,
                ..Mat::IDENTITY
            }),
            Cmd::Save,
            Cmd::Clip("M0 0 L1 1 Z".into()),
            Cmd::Fill {
                path: "M0 0 L10 0 L10 10 Z".into(),
                paint: Paint::Solid(Rgba {
                    a: 51,
                    ..Rgba::rgb(255, 0, 16)
                }),
            },
            Cmd::Stroke {
                path: "M0 0 L1 1".into(),
                stroke: Stroke {
                    width: 1.5,
                    paint: Paint::Linear {
                        from: (0.0, 0.0),
                        to: (5.5, 0.0),
                        stops: stop.clone(),
                    },
                    dash: Some(Dash::Custom(vec![(800000, 200000)])),
                    cap: "round".into(),
                    join: Some(LineJoin::Miter(Some(800000))),
                    head: Some(LineEnd {
                        kind: "oval".into(),
                        w: "sm".into(),
                        len: "lg".into(),
                    }),
                    tail: None,
                },
            },
            Cmd::Image {
                media: "ppt/media/image1.png".into(),
                dst: Rect {
                    x: 1.0,
                    y: 2.0,
                    w: 30.0,
                    h: 40.0,
                },
                src: Some(Rect {
                    x: 0.1,
                    y: 0.0,
                    w: 0.5,
                    h: 0.25,
                }),
                alpha: 0.5,
            },
            Cmd::Restore,
            Cmd::Rect {
                rect: Rect::default(),
                paint: None,
                stroke: None,
            },
            Cmd::Fill {
                path: String::new(),
                paint: Paint::Radial {
                    square: true,
                    from: (1.0, 1.0, 0.0),
                    to: (1.0, 1.0, 9.0, 4.5),
                    stops: stop,
                },
            },
            Cmd::Fill {
                path: String::new(),
                paint: Paint::Tiled {
                    media: "ppt/media/image2.png".into(),
                    alpha: 1.0,
                    tile: Tile {
                        x: 0.0,
                        y: 0.0,
                        sx: 8.0,
                        sy: 8.0,
                        flip: "x".into(),
                    },
                },
            },
            Cmd::Fill {
                path: String::new(),
                paint: Paint::Image {
                    media: "ppt/media/image3.png".into(),
                    dst: Rect {
                        w: 4.0,
                        h: 4.0,
                        ..Rect::default()
                    },
                    src: None,
                    alpha: 1.0,
                },
            },
        ];
        let j = to_json(&dl);
        assert_eq!(
            j,
            concat!(
                r##"{"w":1280,"h":720,"c":[["x",[0.5,0,0,-0.5,10,20]],["S"],["c","M0 0 L1 1 Z"],"##,
                r##"["f","M0 0 L10 0 L10 10 Z",["#","#ff0010",0.2]],"##,
                r##"["s","M0 0 L1 1",[1.5,["l",[0,0,5.5,0],[0,"#010203",1,1,"#040506",0.498]],[8,2],"r","m",["oval","sm","lg"],null]],"##,
                r##"["i","ppt/media/image1.png",[1,2,30,40],[0.1,0,0.5,0.25],0.5],["R"],["r",[0,0,0,0],null,null],"##,
                r##"["f","",["g",[1,1,0,1,1,9,4.5],[0,"#010203",1,1,"#040506",0.498]]],"##,
                r##"["f","",["t","ppt/media/image2.png",[0,0],[8,8],"x",1]],"##,
                r##"["f","",["i","ppt/media/image3.png",[0,0,4,4],null,1]]]}"##
            )
        );
    }
}
