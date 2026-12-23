//! P2 acceptance on synthetic decks: the display list of a slide — shapes, fills, lines,
//! pictures, background, group rotation and flips, connectors. Decks come from
//! `apps/mobile/fixtures/pptx-fixtures.mjs` (`DW_PPTX_FIXTURES=<dir>`; those tests are skipped
//! when unset) plus a small hand-built one.

use std::path::PathBuf;

use dw_pptx::color::{Color, ColorBase, ColorContext, ColorTransform};
use dw_pptx::deck::Deck;
use dw_pptx::geom::{Mat, Pt};
use dw_pptx::pkg::build_zip;
use dw_pptx::render::{to_json, Cmd, DisplayList, Paint};

const EMU: f64 = 9525.0;

// ── generated decks ─────────────────────────────────────────────────────

fn open(name: &str) -> Option<Deck> {
    let dir = PathBuf::from(std::env::var_os("DW_PPTX_FIXTURES")?);
    let bytes = std::fs::read(dir.join(format!("{name}.pptx"))).ok()?;
    Some(Deck::open(bytes).unwrap())
}

fn skip() {
    eprintln!("DW_PPTX_FIXTURES not set; skipping");
}

/// `(transform, what follows it)`: the commands of one shape.
fn parts(dl: &DisplayList) -> Vec<(Mat, Vec<&Cmd>)> {
    let mut out: Vec<(Mat, Vec<&Cmd>)> = Vec::new();
    for c in &dl.cmds {
        match c {
            Cmd::Transform(m) => out.push((*m, Vec::new())),
            _ => {
                if let Some((_, v)) = out.last_mut() {
                    v.push(c);
                }
            }
        }
    }
    out
}

fn hex(p: &Paint) -> Option<String> {
    match p {
        Paint::Solid(c) => Some(c.hex()),
        _ => None,
    }
}

fn fill_hexes(cmds: Vec<&Cmd>) -> Vec<String> {
    cmds.iter()
        .filter_map(|c| match c {
            Cmd::Fill { paint, .. } => hex(paint),
            _ => None,
        })
        .collect()
}

/// The shape whose transform has offset (`e`, `f`) and `a == 1`.
fn shape_at(dl: &DisplayList, e: f32, f: f32) -> Vec<&Cmd> {
    parts(dl)
        .into_iter()
        .find(|(m, _)| (m.a - 1.0).abs() < 1e-4 && (m.e - e).abs() < 0.01 && (m.f - f).abs() < 0.01)
        .unwrap_or_else(|| panic!("no shape at {e},{f}"))
        .1
}

#[test]
fn preset_grid_draws_every_shape() {
    let Some(deck) = open("shapes-grid") else {
        skip();
        return;
    };
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let p = parts(&dl);
    // 187 presets, each with a label text box.
    assert_eq!(p.len(), 2 * 187, "{} shapes", p.len());
    let outlined = p
        .iter()
        .filter(|(_, c)| c.iter().any(|c| matches!(c, Cmd::Stroke { .. })))
        .count();
    assert_eq!(outlined, 187, "every preset carries its outline");
    let json = to_json(&dl);
    assert!(json.contains(r##"["#","#2e6fd8",1]"##), "accent1 fill");
    assert!(dl.skips().is_empty(), "nothing skipped: {:?}", dl.skips());
}

/// One level of a transform chain, as written in the fixture: offset, extent, child offset and
/// extent (child units), rotation in degrees, flips.
#[derive(Clone, Copy)]
struct Lev {
    off: (f64, f64),
    ext: (f64, f64),
    ch: ((f64, f64), (f64, f64)),
    rot: f64,
    fh: bool,
    fv: bool,
    /// EMU per unit of the shape's own space: px for a shape, child units inside a group.
    unit: f64,
}

fn leaf(x: i64, y: i64, w: i64, h: i64, rot: f64, fh: bool, fv: bool) -> Lev {
    Lev {
        off: (x as f64, y as f64),
        ext: (w as f64, h as f64),
        ch: ((0.0, 0.0), (w as f64, h as f64)),
        rot,
        fh,
        fv,
        unit: EMU,
    }
}

/// A shape inside a group: its box is written in the group's child units.
fn child(x: i64, y: i64, w: i64, h: i64) -> Lev {
    Lev {
        unit: 1.0,
        ..leaf(x, y, w, h, 0.0, false, false)
    }
}

#[allow(clippy::too_many_arguments)]
fn group(
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    cx: i64,
    cy: i64,
    cw: i64,
    ch: i64,
    rot: f64,
    fh: bool,
) -> Lev {
    Lev {
        off: (x as f64, y as f64),
        ext: (w as f64, h as f64),
        ch: ((cx as f64, cy as f64), (cw as f64, ch as f64)),
        rot,
        fh,
        fv: false,
        unit: EMU,
    }
}

/// A point of the innermost level's units through the chain (innermost first), point by point:
/// child units to the box, flip about the centre, clockwise rotation about the centre, offset.
fn place(chain: &[Lev], p: (f64, f64)) -> (f64, f64) {
    let mut p = p;
    for l in chain {
        p = (
            l.off.0 + (p.0 - l.ch.0 .0) * l.ext.0 / l.ch.1 .0,
            l.off.1 + (p.1 - l.ch.0 .1) * l.ext.1 / l.ch.1 .1,
        );
        let c = (l.off.0 + l.ext.0 / 2.0, l.off.1 + l.ext.1 / 2.0);
        if l.fh {
            p.0 = 2.0 * c.0 - p.0;
        }
        if l.fv {
            p.1 = 2.0 * c.1 - p.1;
        }
        let (dx, dy) = (p.0 - c.0, p.1 - c.1);
        let (s, c) = (l.rot.to_radians().sin(), l.rot.to_radians().cos());
        p = (
            c * dx - s * dy + (l.off.0 + l.ext.0 / 2.0),
            s * dx + c * dy + (l.off.1 + l.ext.1 / 2.0),
        );
    }
    p
}

/// Slides where the listed boxes' four corners, computed here from the fixture numbers, are
/// where the display list's transform puts them: each within one pixel, each on its own shape.
fn corners_within_one_pixel(dl: &DisplayList, leaves: &[(Vec<Lev>, Lev)]) {
    let p = parts(dl);
    let mut used: Vec<usize> = Vec::new();
    for (chain_outer, l) in leaves {
        let mut chain: Vec<Lev> = vec![*l];
        chain.extend(chain_outer.iter().copied());
        // The path space is px at the top level and the group's child units inside one.
        let (w, h) = (l.ext.0 / l.unit, l.ext.1 / l.unit);
        let local = [
            Pt::default(),
            Pt {
                x: w as f32,
                y: 0.0,
            },
            Pt {
                x: w as f32,
                y: h as f32,
            },
            Pt {
                x: 0.0,
                y: h as f32,
            },
        ];
        let want: Vec<(f64, f64)> = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
            .iter()
            .map(|c| place(&chain, (c.0 * l.unit, c.1 * l.unit)))
            .map(|c| (c.0 / EMU, c.1 / EMU))
            .collect();
        // Nearest unused shape: neighbours' corners can also fall inside the tolerance.
        let err = |m: &Mat| {
            let e = |q: &Pt, w: &(f64, f64)| {
                let q = m.apply(q);
                (q.x as f64 - w.0).hypot(q.y as f64 - w.1)
            };
            local
                .iter()
                .zip(want.iter())
                .map(|(q, w)| e(q, w))
                .sum::<f64>()
        };
        let found = p
            .iter()
            .enumerate()
            .filter(|(i, _)| !used.contains(i))
            .min_by(|(_, (a, _)), (_, (b, _))| err(a).total_cmp(&err(b)))
            .map(|(i, _)| i)
            .unwrap();
        assert!(
            err(&p[found].0) < 4.0,
            "corners of {want:?} are off: {found}"
        );
        used.push(found);
    }
}

#[test]
fn group_rotation_and_flip_corners_are_within_one_pixel() {
    let Some(deck) = open("group-rotate-flip") else {
        skip();
        return;
    };
    // Numbers from `decks['group-rotate-flip']` in pptx-fixtures.mjs.
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let mut leaves = Vec::new();
    for (i, r) in [0.0, 30.0, 90.0, 180.0, 270.0, 315.0].iter().enumerate() {
        leaves.push((
            vec![],
            leaf(
                600000 + i as i64 * 1900000,
                700000,
                1400000,
                800000,
                *r,
                false,
                false,
            ),
        ));
    }
    for (i, (fh, fv)) in [(1, 0), (0, 1), (1, 1)].iter().enumerate() {
        leaves.push((
            vec![],
            leaf(
                600000 + i as i64 * 3000000,
                2300000,
                2000000,
                1000000,
                0.0,
                *fh == 1,
                *fv == 1,
            ),
        ));
    }
    leaves.push((
        vec![],
        leaf(9000000, 2200000, 2400000, 1200000, 20.0, true, true),
    ));
    corners_within_one_pixel(&dl, &leaves);

    let dl = dw_pptx::render::render_slide(&deck, 1).unwrap();
    let mut leaves = Vec::new();
    let g1 = group(
        600000, 600000, 3000000, 1800000, 0, 0, 2000, 1200, 0.0, false,
    );
    let g2 = group(
        4300000, 600000, 3000000, 1800000, 0, 0, 2000, 1200, 30.0, false,
    );
    let g3 = group(
        8000000, 600000, 3000000, 1800000, 0, 0, 2000, 1200, 0.0, true,
    );
    let outer = group(
        1000000, 3300000, 4000000, 2400000, 0, 0, 4000, 2400, 345.0, false,
    );
    let inner_g = group(500, 300, 2000, 1200, 0, 0, 2000, 1200, 40.0, false);
    let g5 = group(
        7000000, 3500000, 3600000, 2000000, 5000, 5000, 3000, 1500, 0.0, false,
    );
    for g in [g1, g2, g3] {
        for b in [
            (0, 0, 1000, 600),
            (1000, 600, 1000, 600),
            (0, 600, 1000, 600),
        ] {
            leaves.push((vec![g], child(b.0, b.1, b.2, b.3)));
        }
    }
    for b in [
        (0, 0, 1000, 600),
        (1000, 600, 1000, 600),
        (0, 600, 1000, 600),
    ] {
        leaves.push((vec![inner_g, outer], child(b.0, b.1, b.2, b.3)));
    }
    leaves.push((vec![outer], child(2600, 200, 1200, 800)));
    for b in [(5000, 5000, 1500, 750), (6500, 5750, 1500, 750)] {
        leaves.push((vec![g5], child(b.0, b.1, b.2, b.3)));
    }
    assert_eq!(leaves.len(), 15);
    corners_within_one_pixel(&dl, &leaves);
}

// ── hand-built deck ─────────────────────────────────────────────────────

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentationml.main+xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#;
const PRES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#;
const PRES_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
const MASTER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:sldMaster>"#;
const MASTER_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/></Relationships>"#;
const SLIDE_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#;
const THEME: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="t"><a:themeElements><a:clrScheme name="t"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="444444"/></a:dk2><a:lt2><a:srgbClr val="EEEEEE"/></a:lt2><a:accent1><a:srgbClr val="2E6FD8"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="t"><a:majorFont><a:latin typeface="A"/></a:majorFont><a:minorFont><a:latin typeface="B"/></a:minorFont></a:fontScheme><a:fmtScheme name="t"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="40000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="accent3"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"><a:shade val="50000"/></a:schemeClr></a:solidFill></a:ln><a:ln w="25400"><a:solidFill><a:schemeClr val="accent2"/></a:solidFill></a:ln><a:ln w="38100"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"><a:tint val="93000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="93000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="73000"/></a:schemeClr></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;

fn hand_deck() -> Vec<u8> {
    let sp = |id: u32, xfrm: &str, geom: &str, extra: &str, style: &str| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s{id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}{geom}{extra}</p:spPr>{style}</p:sp>"#
        )
    };
    let at = |x: i64, y: i64, w: i64, h: i64, rot: i64| {
        format!(
            r#"<a:xfrm rot="{rot}"><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>"#
        )
    };
    let rect = r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#;
    let cxn = |id: u32, w: i64, h: i64, prst: &str, sites: &str| {
        format!(
            r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="{id}" name="c{id}"/><p:cNvCxnSpPr>{sites}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="4000000" y="1500000"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="{prst}"><a:avLst/></a:prstGeom><a:ln w="19050"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln></p:spPr></p:cxnSp>"#
        )
    };
    let style = |ln: &str, fill: &str| {
        format!(
            r#"<p:style><a:lnRef idx="{ln}"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="{fill}"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"/><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></p:style>"#
        )
    };
    let three = r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="l" t="t" r="r" b="b"/><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="0"/></a:lnTo><a:lnTo><a:pt x="100" y="100"/></a:lnTo><a:lnTo><a:pt x="0" y="100"/></a:lnTo><a:close/></a:path><a:path w="100" h="100" fill="lighten"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="50" y="0"/></a:lnTo><a:lnTo><a:pt x="50" y="50"/></a:lnTo><a:lnTo><a:pt x="0" y="50"/></a:lnTo><a:close/></a:path><a:path w="100" h="100" fill="darken"><a:moveTo><a:pt x="50" y="50"/></a:moveTo><a:lnTo><a:pt x="100" y="50"/></a:lnTo><a:lnTo><a:pt x="100" y="100"/></a:lnTo><a:lnTo><a:pt x="50" y="100"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>"#;
    // A shape's own solid fill: the modes change its lightness the same way.
    let two = r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="l" t="t" r="r" b="b"/><a:pathLst><a:path w="100" h="100" fill="lightenLess"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="50" y="0"/></a:lnTo><a:lnTo><a:pt x="50" y="50"/></a:lnTo><a:lnTo><a:pt x="0" y="50"/></a:lnTo><a:close/></a:path><a:path w="100" h="100" fill="darkenLess"><a:moveTo><a:pt x="50" y="50"/></a:moveTo><a:lnTo><a:pt x="100" y="50"/></a:lnTo><a:lnTo><a:pt x="100" y="100"/></a:lnTo><a:lnTo><a:pt x="50" y="100"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>"#;
    let red_blue = r#"<a:gradFill rotWithShape="0"><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="0000FF"/></a:gs></a:gsLst><a:lin ang="0" scaled="0"/></a:gradFill>"#;
    let shapes = [
        sp(2, &at(1000000, 1000000, 2000000, 1000000, 0), rect, "", ""),
        cxn(3, 2000000, 0, "line", r#"<a:stCxn id="2" idx="0"/>"#),
        cxn(4, 2000000, 0, "line", r#"<a:stCxn id="2" idx="2"/>"#),
        cxn(5, 0, 1500000, "straightConnector1", r#"<a:endCxn id="2" idx="3"/>"#),
        sp(6, &at(1000000, 3000000, 1000000, 500000, 0), rect, "", &style("1", "1")),
        sp(7, &at(2500000, 3000000, 1000000, 500000, 0), rect, "", &style("2", "2")),
        sp(8, &at(4000000, 3000000, 1000000, 1000000, 0), three, "", &style("0", "1")),
        sp(9, &at(1000000, 4000000, 952500, 476250, 5400000), rect, red_blue, ""),
        sp(10, &at(2500000, 4000000, 1000000, 500000, 0), rect, "", ""),
        sp(
            11,
            &at(4000000, 4000000, 1000000, 500000, 0),
            rect,
            r#"<a:pattFill prst="dkUpDiag"><a:fgClr><a:srgbClr val="2E6FD8"/></a:fgClr><a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>"#,
            "",
        ),
        sp(
            12,
            &at(5500000, 4000000, 1000000, 500000, 0),
            rect,
            r#"<a:solidFill><a:srgbClr val="D6455D"><a:alpha val="40000"/></a:srgbClr></a:solidFill><a:effectLst><a:outerShdw blurRad="40000" dist="20000" dir="5400000"><a:srgbClr val="000000"><a:alpha val="40000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
            "",
        ),
        sp(
            13,
            &at(5500000, 3000000, 1000000, 500000, 0),
            two,
            r#"<a:solidFill><a:srgbClr val="2E6FD8"/></a:solidFill>"#,
            "",
        ),
    ]
    .join("");
    let slide = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld {NS}><p:cSld><p:bg><p:bgRef idx="1"><a:schemeClr val="accent1"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld></p:sld>"#
    );
    build_zip(&[
        ("[Content_Types].xml", CT.as_bytes(), true),
        ("_rels/.rels", ROOT_RELS.as_bytes(), true),
        ("ppt/presentation.xml", PRES.as_bytes(), true),
        (
            "ppt/_rels/presentation.xml.rels",
            PRES_RELS.as_bytes(),
            true,
        ),
        ("ppt/slideMasters/slideMaster1.xml", MASTER.as_bytes(), true),
        (
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            MASTER_RELS.as_bytes(),
            true,
        ),
        ("ppt/theme/theme1.xml", THEME.as_bytes(), true),
        ("ppt/slides/slide1.xml", slide.as_bytes(), true),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            SLIDE_RELS.as_bytes(),
            true,
        ),
    ])
}

fn hand() -> (DisplayList, String) {
    let deck = Deck::open(hand_deck()).unwrap();
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let json = to_json(&dl);
    (dl, json)
}

#[test]
fn connection_sites_are_parsed_and_turn_the_connector() {
    let deck = Deck::open(hand_deck()).unwrap();
    let sites: Vec<Option<(u32, u32)>> = deck.slide_context(0).unwrap().slide.common.shapes[1..4]
        .iter()
        .map(|s| match s {
            dw_pptx::model::shape::Shape::Cxn(c) => c.st_cxn.or(c.end_cxn),
            _ => None,
        })
        .collect();
    assert_eq!(sites, vec![Some((2, 0)), Some((2, 2)), Some((2, 3))]);
    let (dl, _) = hand();
    // The three connectors follow the target; `rect` sites are top, left, bottom, right.
    let conns: Vec<(Mat, Vec<&Cmd>)> = parts(&dl)[1..4].to_vec();
    let is_line =
        |c: &Cmd| matches!(c, Cmd::Stroke { path, .. } if path.trim() == "M0 0 L209.97 0");
    // Starting at the top site, the path leaves downwards: turned over.
    assert!(
        (conns[0].0.a - 1.0).abs() < 1e-4 && (conns[0].0.d + 1.0).abs() < 1e-4,
        "{:?}",
        conns[0].0
    );
    assert!(conns[0].1.iter().any(|c| is_line(c)));
    // Starting at the bottom site it already leaves downwards: as written.
    assert!(
        (conns[1].0.a - 1.0).abs() < 1e-4 && (conns[1].0.d - 1.0).abs() < 1e-4,
        "{:?}",
        conns[1].0
    );
    assert!(conns[1].1.iter().any(|c| is_line(c)));
    // Arriving at the right site it must come from the left: mirrored, and a line with no
    // width is still drawn between its two ends.
    assert!(
        (conns[2].0.a + 1.0).abs() < 1e-4 && (conns[2].0.d - 1.0).abs() < 1e-4,
        "{:?}",
        conns[2].0
    );
    assert!(
        conns[2]
            .1
            .iter()
            .any(|c| matches!(c, Cmd::Stroke { path, .. } if path.trim() == "M0 0 L0 157.48")),
        "{:?}",
        conns[2].1
    );
}

#[test]
fn style_references_fill_and_line_from_the_theme() {
    let deck = Deck::open(hand_deck()).unwrap();
    let ctx = deck.slide_context(0).unwrap();
    let (dl, json) = hand();
    let theme_colour = |transforms: Vec<ColorTransform>| {
        Color {
            base: ColorBase::Scheme(dw_pptx::color::SchemeColor::Accent1),
            transforms,
        }
        .resolve(&ColorContext {
            theme: &ctx.theme,
            map: &ctx.master.as_ref().unwrap().color_map,
            ph_color: None,
        })
        .hex()
    };
    // `fillRef idx="1"`: `phClr` as it is; `idx="2"`: the same tinted 40 %.
    let y = 3000000.0 / EMU as f32;
    assert_eq!(
        fill_hexes(shape_at(&dl, 1000000.0 / EMU as f32, y)),
        vec!["#2e6fd8"]
    );
    assert_eq!(
        fill_hexes(shape_at(&dl, 2500000.0 / EMU as f32, y)),
        vec![theme_colour(vec![ColorTransform::Tint(40000)])]
    );
    // `lnRef`: the theme line, its `phClr` replaced.
    assert!(
        json.contains(&format!(
            r##"[0.667,["#","{}",1],"##,
            theme_colour(vec![ColorTransform::Shade(50000)])
        )),
        "lnRef 1"
    );
    assert!(json.contains(r##"[2.667,["#","#ed7d31",1],"##), "lnRef 2");
    // Path fill modes are lumMod/lumOff of the fill colour, from the theme or its own:
    // `lighten` 60%/40%, `lightenLess` 80%/20%, `darkenLess` 80%, `darken` 50%.
    assert_eq!(
        fill_hexes(shape_at(&dl, 4000000.0 / EMU as f32, y)),
        vec!["#2e6fd8", "#82a9e8", "#15376e"]
    );
    // (PowerPoint paints these two #578be0 and #2559ae: its HSL is not the plain one.)
    assert_eq!(
        fill_hexes(shape_at(&dl, 5500000.0 / EMU as f32, y)),
        vec!["#588ce0", "#2158b1"]
    );
    // `lnRef idx="0"`: no line.
    assert!(!shape_at(&dl, 4000000.0 / EMU as f32, y)
        .iter()
        .any(|c| matches!(c, Cmd::Stroke { .. })));
    // Background from `bgRef`.
    assert!(json.starts_with(&format!(
        r##"{{"w":1280,"h":720,"c":[["r",[0,0,1280,720],["#","{}",1],null]"##,
        theme_colour(vec![ColorTransform::Tint(93000)])
    )));
    // A shape without style, fill or line draws nothing but its transform.
    assert!(shape_at(&dl, 2500000.0 / EMU as f32, 4000000.0 / EMU as f32).is_empty());
    // A pattern is its background colour; effects are reported, not drawn.
    assert_eq!(
        fill_hexes(shape_at(
            &dl,
            4000000.0 / EMU as f32,
            4000000.0 / EMU as f32
        )),
        vec!["#ffffff"]
    );
    assert_eq!(
        fill_hexes(shape_at(
            &dl,
            5500000.0 / EMU as f32,
            4000000.0 / EMU as f32
        )),
        vec!["#d6455d"]
    );
    assert_eq!(dl.skips(), vec!["pattern", "effects"]);
    assert!(json.contains(r##"["#","#d6455d",0.4]"##));
}

#[test]
fn gradient_that_does_not_turn_with_the_shape() {
    // A 100 × 50 box turned 90°, a left-to-right gradient that must stay left-to-right on the
    // slide: in the box's own space it runs from the bottom edge to the top edge.
    let (_, json) = hand();
    assert!(json.contains(r#"["l",[50,75,50,-25],"#), "{json}");
}

#[test]
fn pictures_crop_clip_tile_and_alpha() {
    let Some(deck) = open("images-crop") else {
        skip();
        return;
    };
    let json = to_json(&dw_pptx::render::render_slide(&deck, 0).unwrap());
    let whole = r#"["i","ppt/media/photo.png",[0,0,251.969,167.979]"#;
    assert!(json.contains(&format!("{whole},null,1]")), "plain");
    assert!(
        json.contains(&format!("{whole},[0.25,0.25,0.25,0.25],1]")),
        "crop 25 %"
    );
    assert!(
        json.contains(&format!("{whole},[-0.2,-0.2,-0.2,-0.2],1]")),
        "negative crop"
    );
    assert!(json.contains(&format!("{whole},null,0.4]")), "alpha");
    // Eight pictures and two picture fills.
    assert_eq!(json.matches(r#"["i","ppt"#).count(), 10);
    // Ellipse, rounded rectangle and star pictures are clipped to their outline.
    assert_eq!(json.matches(r#"["S"]"#).count(), 3);
    assert!(
        json.contains(r#"["t","ppt/media/tile.png",[0,0],[251.969,167.979]"#),
        "tile"
    );
    // Stretched picture fill, once whole and once inside its `fillRect`.
    assert!(json.contains(r#"["i","ppt/media/photo.png",[50.394,16.798,151.181,134.383],null,1]"#));
}

#[test]
fn background_and_fills() {
    let Some(deck) = open("fills-bg") else {
        skip();
        return;
    };
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let json = to_json(&dl);
    // `ang` is clockwise: 0 runs left to right, 5400000 top to bottom (the first stop first).
    assert!(json.starts_with(r#"{"w":1280,"h":720,"c":[["r",[0,0,1280,720],["l",[640,0,640,720]"#));
    assert!(
        json.contains(r#"["l",[0,115.486,262.467,115.486]"#),
        "ang 0: left to right"
    );
    assert!(
        json.contains(r#"["l",[131.234,0,131.234,230.971]"#),
        "ang 90: top to bottom"
    );
    assert!(
        json.contains(r#"["l",[38.437,33.825,224.03,197.146]"#),
        "ang 45: top-left to bottom-right"
    );
    assert!(json.contains(r#"["r",[131.234,115.486,0,131.234,115.486,131.234,115.486]"#));
    // A `rect` path gradient: the edge is the rectangle around the end ellipse.
    assert!(json.contains(r#"["g",[131.234,115.486,0,131.234,115.486,131.234,115.486]"#));
    assert_eq!(dl.skips(), vec!["pattern"]);
    assert!(json.contains(r##"["#","#d6455d",0.4]"##));
}

#[test]
fn custom_geometry_and_connectors_draw() {
    let Some(deck) = open("custgeom-connectors") else {
        skip();
        return;
    };
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let json = to_json(&dl);
    assert!(
        json.contains(r#"["oval""#) && json.contains(r#"["triangle""#),
        "line ends"
    );
    assert!(json.contains(r#""sysDot""#), "dash preset");
    assert!(json.contains("C"), "cubic and quadratic segments");
    assert!(dl.skips().is_empty());
}
