//! P6a acceptance: one display list per slide with text, tables and chart slots, on a hand-built
//! deck and the deterministic measurer. Properties, not pixels: z-order, the font string the
//! text was measured with, decoration segments, the frame transform of table cells, slots.

use dw_pptx::deck::Deck;
use dw_pptx::geom::Mat;
use dw_pptx::pkg::build_zip;
use dw_pptx::render::{to_json, Cmd, DisplayList, TextRun};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#;
const PRES_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
const SLIDE_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/></Relationships>"#;
const LAYOUT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#;
const EMU: i64 = 9525;

fn tree(shapes: &str) -> String {
    format!(
        r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld>"#
    )
}

/// Slide of `shapes`; the master carries `master_shapes` (a text box drawn on every slide).
fn deck_of(shapes: &str, master_shapes: &str) -> Deck {
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>"#
    );
    let master = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster {NS}>{}<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:sldMaster>"#,
        tree(master_shapes)
    );
    let slide = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {NS}>{}</p:sld>"#,
        tree(shapes)
    );
    let layout = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldLayout {NS} type="obj">{}</p:sldLayout>"#,
        tree("")
    );
    let parts: Vec<(&str, &[u8], bool)> = vec![
        ("[Content_Types].xml", CT.as_bytes(), true),
        ("_rels/.rels", ROOT_RELS.as_bytes(), true),
        ("ppt/presentation.xml", presentation.as_bytes(), true),
        (
            "ppt/_rels/presentation.xml.rels",
            PRES_RELS.as_bytes(),
            true,
        ),
        ("ppt/slideMasters/slideMaster1.xml", master.as_bytes(), true),
        ("ppt/slides/slide1.xml", slide.as_bytes(), true),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            SLIDE_RELS.as_bytes(),
            true,
        ),
        ("ppt/slideLayouts/slideLayout1.xml", layout.as_bytes(), true),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            LAYOUT_RELS.as_bytes(),
            true,
        ),
    ];
    Deck::open(build_zip(&parts)).unwrap()
}

/// A text box `x,y,w,h` px with `fill`, a `line` and the paragraphs' runs. `xf` adds attrs to `a:xfrm`.
fn sp(id: u32, (x, y, w, h): (i64, i64, i64, i64), xf: &str, body: &str, body_pr: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s{id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm{xf}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FFEEDD"/></a:solidFill><a:ln w="19050"><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln></p:spPr><p:txBody><a:bodyPr {body_pr}/><a:lstStyle/>{body}</p:txBody></p:sp>"#,
        x * EMU,
        y * EMU,
        w * EMU,
        h * EMU
    )
}

fn para(rpr: &str, text: &str) -> String {
    format!(r#"<a:p><a:r><a:rPr lang="ko-KR" sz="2000" {rpr}/><a:t>{text}</a:t></a:r></a:p>"#)
}

fn texts(dl: &DisplayList) -> Vec<&TextRun> {
    dl.cmds
        .iter()
        .filter_map(|c| match c {
            Cmd::Text(t) => Some(&**t),
            _ => None,
        })
        .collect()
}

/// Index of the first command matching `f`.
fn at(dl: &DisplayList, f: impl Fn(&Cmd) -> bool) -> usize {
    dl.cmds.iter().position(f).expect("command not found")
}

#[test]
fn shape_text_sits_between_fill_and_line_with_the_measured_font() {
    let deck = deck_of(
        &sp(2, (100, 100, 300, 100), "", &para("", "안녕 Hello"), ""),
        "",
    );
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let fill = at(&dl, |c| matches!(c, Cmd::Fill { .. }));
    let text = at(&dl, |c| matches!(c, Cmd::Text(_)));
    let line = at(&dl, |c| matches!(c, Cmd::Stroke { .. }));
    assert!(
        fill < text && text < line,
        "fill {fill} text {text} line {line}"
    );
    // the stroke needs the shape's transform again after the text's own
    assert!(matches!(dl.cmds[line - 1], Cmd::Transform(_)));
    let runs = texts(&dl);
    assert!(!runs.is_empty());
    let t = runs[0];
    assert!(t.font.contains("26.667px"), "20 pt = 26.667 px: {}", t.font);
    assert!(t.text.contains("안녕"));
    // box-space → slide: the text origin lands inside the 300×100 box at (100,100)
    let Cmd::Transform(m) = dl.cmds[text - 1].clone() else {
        panic!("text starts with its own transform")
    };
    assert!(
        (m.e - 100.0).abs() < 20.0 && (m.f - 100.0).abs() < 20.0,
        "{m:?}"
    );
}

#[test]
fn underline_strike_and_outline_are_segments_of_the_run() {
    let body = format!(
        "{}{}",
        para(r#"u="sng""#, "밑줄"),
        para(r#"strike="sngStrike""#, "취소")
    );
    let deck = deck_of(&sp(2, (0, 0, 400, 200), "", &body, ""), "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let runs = texts(&dl);
    let u = runs.iter().find(|t| t.text == "밑줄").unwrap();
    assert_eq!(u.decor.len(), 1);
    assert!(u.decor[0].y > u.y, "the underline is below the baseline");
    assert!(u.decor[0].x1 > u.decor[0].x0);
    let s = runs.iter().find(|t| t.text == "취소").unwrap();
    assert_eq!(s.decor.len(), 1);
    assert!(s.decor[0].y < s.y, "the strike runs through the glyphs");
    let j = to_json(&dl);
    assert!(j.contains(r#"["T","밑줄","#), "{j}");
}

#[test]
fn flip_v_turns_the_text_over_and_flip_h_leaves_it() {
    let tf = |xf: &str| {
        let deck = deck_of(&sp(2, (100, 100, 300, 100), xf, &para("", "A"), ""), "");
        let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
        let i = at(&dl, |c| matches!(c, Cmd::Text(_)));
        let Cmd::Transform(m) = dl.cmds[i - 1].clone() else {
            panic!()
        };
        m
    };
    let plain = tf("");
    let fh = tf(r#" flipH="1""#);
    let fv = tf(r#" flipV="1""#);
    assert!(
        (plain.a - 1.0).abs() < 1e-4 && (fh.a - 1.0).abs() < 1e-4,
        "{plain:?} {fh:?}"
    );
    assert!(
        (fv.a + 1.0).abs() < 1e-4 && (fv.d + 1.0).abs() < 1e-4,
        "{fv:?}"
    );
}

#[test]
fn vertical_text_is_turned_and_cjk_stays_upright() {
    let deck = deck_of(
        &sp(
            2,
            (100, 100, 100, 300),
            "",
            &para("", "세로쓰기"),
            r#"vert="eaVert""#,
        ),
        "",
    );
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let runs = texts(&dl);
    assert!(!runs.is_empty());
    // upright glyphs are drawn un-turned: the transform just before each text has no rotation
    for (i, c) in dl.cmds.iter().enumerate() {
        if matches!(c, Cmd::Text(_)) {
            let Cmd::Transform(m) = dl.cmds[i - 1].clone() else {
                panic!("a text follows its transform")
            };
            assert!(m.b.abs() < 1e-4 && m.c.abs() < 1e-4, "{m:?}");
        }
    }
}

#[test]
fn master_text_is_drawn_with_the_master_layer() {
    let deck = deck_of("", &sp(5, (10, 10, 200, 50), "", &para("", "머리글"), ""));
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    assert!(texts(&dl).iter().any(|t| t.text.contains("머리글")));
}

fn table(id: u32, xfrm: &str) -> String {
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{xfrm}<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="{c}"/><a:gridCol w="{c}"/></a:tblGrid><a:tr h="{h}"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="ko-KR" sz="1400"/><a:t>가</a:t></a:r></a:p></a:txBody><a:tcPr><a:lnB w="19050"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:lnB><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:tcPr></a:tc><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="ko-KR" sz="1400"/><a:t>나</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
        c = 1000 * EMU,
        h = 300 * EMU
    )
}

fn xfrm(x: i64, y: i64, attrs: &str) -> String {
    format!(
        r#"<p:xfrm{attrs}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></p:xfrm>"#,
        x * EMU,
        y * EMU,
        2000 * EMU,
        300 * EMU
    )
}

#[test]
fn table_cells_are_fills_then_text_then_edges_inside_the_frame_transform() {
    let deck = deck_of(&table(7, &xfrm(50, 60, "")), "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    assert!(dl.skips().is_empty(), "{:?}", dl.skips());
    let fill = at(&dl, |c| matches!(c, Cmd::Rect { paint: Some(_), .. }));
    let text = at(&dl, |c| matches!(c, Cmd::Text(_)));
    let edge = at(&dl, |c| matches!(c, Cmd::Stroke { .. }));
    assert!(fill < text && text < edge);
    let t = texts(&dl)
        .into_iter()
        .map(|t| t.text.clone())
        .collect::<Vec<_>>();
    assert_eq!(t, ["가", "나"]);
    // an unrotated frame: its transform is the identity (cells are in slide px)
    assert_eq!(dl.cmds[fill - 1], Cmd::Transform(Mat::IDENTITY));
}

#[test]
fn a_rotated_table_frame_turns_its_cells_around_the_frame_centre() {
    let deck = deck_of(&table(7, &xfrm(50, 60, r#" rot="5400000""#)), "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let fill = at(&dl, |c| matches!(c, Cmd::Rect { paint: Some(_), .. }));
    let Cmd::Transform(m) = dl.cmds[fill - 1].clone() else {
        panic!()
    };
    // 90° clockwise: x axis → down
    assert!(m.a.abs() < 1e-4 && (m.b - 1.0).abs() < 1e-4, "{m:?}");
}

#[test]
fn a_chart_frame_is_a_slot_in_z_order() {
    let chart = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="c"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="952500" y="1905000"/><a:ext cx="3810000" cy="1905000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId9"/></a:graphicData></a:graphic></p:graphicFrame>"#;
    let shapes = format!(
        "{}{chart}{}",
        sp(2, (0, 0, 50, 50), "", &para("", "앞"), ""),
        sp(3, (0, 0, 50, 50), "", &para("", "뒤"), "")
    );
    let deck = deck_of(&shapes, "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    assert!(!dl.skips().contains(&"chart"));
    let slot = at(&dl, |c| matches!(c, Cmd::Chart { .. }));
    let first = at(&dl, |c| matches!(c, Cmd::Text(t) if t.text.contains('앞')));
    let last = at(&dl, |c| matches!(c, Cmd::Text(t) if t.text.contains('뒤')));
    assert!(first < slot && slot < last);
    let Cmd::Chart { index, id, rect } = dl.cmds[slot].clone() else {
        unreachable!()
    };
    assert_eq!((index, id), (0, 9));
    assert_eq!((rect.w, rect.h), (400.0, 200.0));
    let Cmd::Transform(m) = dl.cmds[slot - 1].clone() else {
        panic!()
    };
    assert_eq!((m.e, m.f), (100.0, 200.0));
    assert!(to_json(&dl).contains(r#"["C",0,9,[0,0,400,200]]"#));
}

/// A group child's own extent is in child units: 1000 EMU wide here, 1500× that on the slide.
/// Its text still lays out in the scaled box.
#[test]
fn text_in_a_scaled_group_child_is_laid_out_in_the_scaled_box() {
    let child = format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="3" name="A"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="600"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/>{}</p:txBody></p:sp>"#,
        para("", "A1")
    );
    let group = format!(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="2" name="g"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/><a:chOff x="0" y="0"/><a:chExt cx="2000" cy="1200"/></a:xfrm></p:grpSpPr>{child}</p:grpSp>"#,
        100 * EMU,
        100 * EMU,
        400 * EMU,
        240 * EMU
    );
    let deck = deck_of(&group, "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    assert!(
        texts(&dl).iter().any(|t| t.text.contains("A1")),
        "the child's text is drawn"
    );
}

fn scaled_group(attrs: &str) -> String {
    let child = format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="3" name="A"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="600"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="19050"><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln></p:spPr><p:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/>{}</p:txBody></p:sp>"#,
        para("", "A1")
    );
    format!(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="2" name="g"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm{attrs}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/><a:chOff x="0" y="0"/><a:chExt cx="2000" cy="1200"/></a:xfrm></p:grpSpPr>{child}</p:grpSp>"#,
        100 * EMU,
        100 * EMU,
        400 * EMU,
        240 * EMU
    )
}

/// A line keeps its declared weight (19050 EMU = 2 px) on the slide whatever the group's scale.
#[test]
fn a_group_child_line_keeps_its_declared_weight_on_the_slide() {
    let deck = deck_of(&scaled_group(""), "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let i = at(&dl, |c| matches!(c, Cmd::Stroke { .. }));
    let Cmd::Stroke { stroke, .. } = &dl.cmds[i] else {
        unreachable!()
    };
    // strokes are drawn in slide px: the width is the slide width
    let on_slide = stroke.width;
    assert!((on_slide - 2.0).abs() < 0.05, "{on_slide}");
}

/// A horizontally flipped group mirrors the boxes, not the text: it is neither turned over nor
/// mirrored.
#[test]
fn text_in_a_flipped_group_is_not_turned_over() {
    let deck = deck_of(&scaled_group(" flipH=\"1\""), "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let t = at(&dl, |c| matches!(c, Cmd::Text(_)));
    let Cmd::Transform(m) = &dl.cmds[t - 1] else {
        panic!("text starts with its own transform")
    };
    assert!(m.a > 0.99 && m.d > 0.99 && m.b.abs() < 0.01, "{m:?}");
}

/// `mc:AlternateContent`: the Fallback branch is drawn (a Choice may be math or a chart the
/// engine cannot draw), it is not an edit spot, and plain shapes beside it still are.
#[test]
fn alternate_content_draws_its_fallback_and_is_not_an_edit_spot() {
    let alt = format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" Requires="a14">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        sp(2, (10, 10, 300, 100), "", &para("", "Choice쪽"), ""),
        sp(3, (10, 10, 300, 100), "", &para("", "Fallback쪽"), "")
    );
    let plain = sp(4, (10, 200, 300, 100), "", &para("", "보통"), "");
    let deck = deck_of(&format!("{alt}{plain}"), "");
    let dl = dw_pptx::render::render_slide(&deck, 0).unwrap();
    let t: Vec<String> = texts(&dl).iter().map(|r| r.text.clone()).collect();
    assert!(t.iter().any(|x| x.contains("Fallback")), "{t:?}");
    assert!(!t.iter().any(|x| x.contains("Choice")), "{t:?}");
    let spots = deck.spots(0).unwrap();
    assert_eq!(
        spots.len(),
        1,
        "{:?}",
        spots.iter().map(|s| &s.text).collect::<Vec<_>>()
    );
    assert_eq!(spots[0].text, "보통");
}
