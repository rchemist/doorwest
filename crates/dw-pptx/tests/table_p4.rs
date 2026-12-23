//! P4 acceptance: tables on synthetic decks with a deterministic measurer. Properties, not
//! pixels: the grid, merges, style layering, borders, margins, hit areas, rows that grow.
//! `DW_PPTX_FIXTURES=<dir>` adds checks on the generated table deck.

use dw_pptx::color::Rgba;
use dw_pptx::deck::Deck;
use dw_pptx::edit::SpotKind;
use dw_pptx::pkg::build_zip;
use dw_pptx::table::{self, layout_slide_tables, CellLayout, StyleOrigin, TableBox};
use dw_pptx::text::{FixedMeasurer, LayoutOpts};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#;
const SLIDE_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/></Relationships>"#;
const LAYOUT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#;

const EMU: i64 = 9525;
const DEFAULT_ID: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

fn rgb(hex: u32) -> Rgba {
    Rgba {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
        a: 255,
    }
}

fn tree(shapes: &str) -> String {
    format!(
        r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld>"#
    )
}

fn master() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster {NS}>{}<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:sldMaster>"#,
        tree("")
    )
}

const SLIDE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>
SHAPES
</p:spTree></p:cSld></p:sld>"#;

/// `styles` = the inside of `a:tblStyleLst`; `None` leaves `ppt/tableStyles.xml` out.
fn deck_of(shapes: &str, styles: Option<&str>) -> Deck {
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>"#
    );
    let style_rel = r#"<Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2007/relationships/tableStyles" Target="tableStyles.xml"/>"#;
    let pres_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>{}</Relationships>"#,
        if styles.is_some() { style_rel } else { "" }
    );
    let m = master();
    let slide = SLIDE.replace("SHAPES", shapes);
    let l = layout();
    let ts = styles.map(table_styles);
    let mut parts: Vec<(&str, &[u8], bool)> = vec![
        ("[Content_Types].xml", CT.as_bytes(), true),
        ("_rels/.rels", ROOT_RELS.as_bytes(), true),
        ("ppt/presentation.xml", presentation.as_bytes(), true),
        (
            "ppt/_rels/presentation.xml.rels",
            pres_rels.as_bytes(),
            true,
        ),
        ("ppt/slideMasters/slideMaster1.xml", m.as_bytes(), true),
        ("ppt/slides/slide1.xml", slide.as_bytes(), true),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            SLIDE_RELS.as_bytes(),
            true,
        ),
        ("ppt/slideLayouts/slideLayout1.xml", l.as_bytes(), true),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            LAYOUT_RELS.as_bytes(),
            true,
        ),
    ];
    if let Some(ts) = &ts {
        parts.push(("ppt/tableStyles.xml", ts.as_bytes(), true));
    }
    Deck::open(build_zip(&parts)).unwrap()
}

fn layout() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldLayout {NS} type="obj">{}</p:sldLayout>"#,
        tree("")
    )
}

fn table_styles(inner: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{DEFAULT_ID}">{inner}</a:tblStyleLst>"#
    )
}

/// A table frame at (`x`, `y`) px, `w`×`h` px. `xfrm` replaces the plain transform, `pr`
/// is the whole `a:tblPr`, `cols` the column widths in px, `rows` the rows in px with their
/// cells. A cell is `attrs|text|tcPr`: `2` = `gridSpan="2"`, `R` = `rowSpan="2"`, `h` =
/// `hMerge="1"`, `v` = `vMerge="1"`.
#[allow(clippy::too_many_arguments)]
fn frame(
    id: u32,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    xfrm: Option<&str>,
    pr: &str,
    cols: &[i64],
    rows: &[(i64, &[&str])],
) -> String {
    let xfrm = xfrm.map_or_else(
        || {
            format!(
                r#"<p:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></p:xfrm>"#,
                x * EMU,
                y * EMU,
                w * EMU,
                h * EMU
            )
        },
        str::to_string,
    );
    let grid: String = cols
        .iter()
        .map(|c| format!(r#"<a:gridCol w="{}"/>"#, c * EMU))
        .collect();
    let rows: String = rows
        .iter()
        .map(|(h, cells)| {
            let cells: String = cells
                .iter()
                .map(|c| {
                    let parts: Vec<&str> = c.split('|').collect();
                    let [attrs, text, tcpr] = parts[..] else { unreachable!() };
                    let a = attrs
                        .chars()
                        .map(|k| match k {
                            '2' => " gridSpan=\"2\"",
                            '3' => " gridSpan=\"3\"",
                            'R' => " rowSpan=\"2\"",
                            'h' => " hMerge=\"1\"",
                            'v' => " vMerge=\"1\"",
                            _ => "",
                        })
                        .collect::<String>();
                    let body = if text.is_empty() {
                        r#"<a:p><a:endParaRPr lang="ko-KR"/></a:p>"#.to_string()
                    } else {
                        format!(r#"<a:p><a:r><a:rPr lang="ko-KR"/><a:t>{text}</a:t></a:r></a:p>"#)
                    };
                    // `tcpr` is the inside of `a:tcPr`.
                    format!(
                        r#"<a:tc{a}><a:txBody><a:bodyPr/><a:lstStyle/>{body}</a:txBody><a:tcPr>{tcpr}</a:tcPr></a:tc>"#
                    )
                })
                .collect();
            format!(r#"<a:tr h="{}">{cells}</a:tr>"#, h * EMU)
        })
        .collect();
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="표 {id}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{xfrm}<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl>{pr}<a:tblGrid>{grid}</a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn lay(deck: &Deck) -> TableBox {
    let mut out = layout_slide_tables(deck, 0, &FixedMeasurer, &LayoutOpts::default()).unwrap();
    assert_eq!(out.len(), 1, "one table on the slide");
    out.remove(0)
}

fn at(b: &TableBox, r: usize, c: usize) -> &CellLayout {
    b.layout
        .cells
        .iter()
        .find(|x| x.row == r && x.col == c)
        .unwrap_or_else(|| panic!("no origin cell at {r},{c}"))
}

fn hits(b: &TableBox) -> Vec<table::HitArea> {
    b.layout.hit_areas(b.xfrm.as_ref(), &b.path, b.shape_id)
}

/// Hit area ids, which must be exactly the edit spots of kind `Cell`.
fn ids(b: &TableBox, deck: &Deck) -> Vec<String> {
    let spots: Vec<String> = deck
        .spots(0)
        .unwrap()
        .into_iter()
        .filter(|s| s.kind == SpotKind::Cell)
        .map(|s| s.id)
        .collect();
    let hits: Vec<String> = hits(b).into_iter().map(|h| h.id).collect();
    assert_eq!(hits, spots);
    hits
}

#[test]
fn grid_follows_columns_and_rows() {
    let deck = deck_of(
        &frame(
            5,
            10,
            20,
            600,
            130,
            None,
            "<a:tblPr/>",
            &[100, 200, 300],
            &[(50, &["|a|", "|b|", "|c|"]), (80, &["|d|", "|e|", "|f|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let l = &b.layout;
    assert_eq!(l.col_x, vec![10.0, 110.0, 310.0, 610.0]);
    assert_eq!(l.row_y, vec![20.0, 70.0, 150.0]);
    assert_eq!(l.cells.len(), 6);
    assert_eq!(
        at(&b, 0, 1).rect,
        table::Rect {
            x: 110.0,
            y: 20.0,
            w: 200.0,
            h: 50.0
        }
    );
    assert_eq!(
        at(&b, 1, 2).rect,
        table::Rect {
            x: 310.0,
            y: 70.0,
            w: 300.0,
            h: 80.0
        }
    );
    assert_eq!(l.style, StyleOrigin::Unstyled);
    assert_eq!(ids(&b, &deck).len(), 6);
}

#[test]
fn frame_stretches_the_columns_and_keeps_the_rows() {
    let deck = deck_of(
        &frame(
            5,
            10,
            20,
            1200,
            260,
            None,
            "<a:tblPr/>",
            &[100, 200, 300],
            &[(50, &["|a|", "|b|", "|c|"]), (80, &["|d|", "|e|", "|f|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let l = &b.layout;
    assert_eq!(l.col_x, vec![10.0, 210.0, 610.0, 1210.0]);
    assert_eq!(
        at(&b, 0, 1).rect,
        table::Rect {
            x: 210.0,
            y: 20.0,
            w: 400.0,
            h: 50.0
        }
    );
}

#[test]
fn merge_origins_have_hit_areas_and_continuations_are_covered() {
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            500,
            150,
            None,
            &format!("<a:tblPr firstRow=\"1\" bandRow=\"1\"><a:tableStyleId>{DEFAULT_ID}</a:tableStyleId></a:tblPr>"),
            &[100; 5],
            &[
                (50, &["R|구분|", "2|1분기|", "h||", "2|2분기|", "h||"]),
                (50, &["v||", "|계획|", "2|실적|", "h||", "|비고|"]),
                (50, &["|담당|", "|a|", "|b|", "|c|", "|d|"]),
            ],
        ),
        None,
    );
    let b = lay(&deck);
    let l = &b.layout;
    assert_eq!(l.cells.len(), 11, "continuations are not cells");
    let g = at(&b, 0, 0);
    assert_eq!((g.grid_col, g.col_span, g.row_span), (0, 1, 2));
    assert_eq!(g.rect.h, 100.0);
    let q = at(&b, 0, 1);
    assert_eq!((q.grid_col, q.col_span), (1, 2));
    assert_eq!(q.rect.w, 200.0);
    assert_eq!(
        (at(&b, 0, 3).grid_col, at(&b, 0, 3).col_span),
        (3, 2),
        "a follower inside the declared span does not widen it"
    );
    assert_eq!(at(&b, 1, 2).rect.w, 200.0);
    assert_eq!(
        hits(&b).len(),
        11,
        "every laid-out cell, merge origins included"
    );
    assert_eq!(ids(&b, &deck).len(), 11);
    assert_eq!(
        ids(&b, &deck)[0],
        "ppt/slides/slide1.xml#5/c0,0",
        "the origin of the row-span merge is the first spot in document order"
    );
    assert!(ids(&b, &deck).contains(&"ppt/slides/slide1.xml#5/c0,1".to_string()));
    assert!(!ids(&b, &deck).contains(&"ppt/slides/slide1.xml#5/c0,2".to_string()));
}

#[test]
fn default_style_is_approximated_from_the_theme() {
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            300,
            150,
            None,
            &format!("<a:tblPr firstRow=\"1\" lastRow=\"1\" bandRow=\"1\"><a:tableStyleId>{DEFAULT_ID}</a:tableStyleId></a:tblPr>"),
            &[100; 3],
            &[(50, &["|h1|", "|h2|", "|h3|"]), (50, &["|a|", "|b|", "|c|"]), (50, &["|d|", "|e|", "|f|"]), (50, &["|s1|", "|s2|", "|s3|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let l = &b.layout;
    assert_eq!(l.style, StyleOrigin::BuiltinDefault);
    let a = accent1(&deck);
    assert_eq!(at(&b, 0, 0).fill, Some(a));
    assert_eq!(at(&b, 1, 0).fill, Some(table::tint(a, 0.6)));
    assert_eq!(at(&b, 2, 0).fill, Some(table::tint(a, 0.8)));
    // The last row is a footer bar with a 3 pt white line over it (measured in PowerPoint).
    assert_eq!(at(&b, 3, 1).fill, Some(a));
    assert_eq!(
        at(&b, 3, 1).top,
        table::Edge {
            color: rgb(0xFFFFFF),
            width: 3.0 * 12700.0 / 9525.0
        }
    );
    assert_eq!(
        at(&b, 1, 1).bottom,
        table::Edge {
            color: rgb(0xFFFFFF),
            width: 12700.0 / 9525.0
        },
        "a band row brings no line of its own"
    );
    assert_eq!(
        table::tint(rgb(0x2E6FD8), 0.6),
        rgb(0xCDD5F0),
        "measured on the PowerPoint baseline"
    );
    assert_eq!(table::tint(rgb(0x2E6FD8), 0.8), rgb(0xE8EBF8));
    let white = rgb(0xFFFFFF);
    let line = |w: f64| table::Edge {
        color: white,
        width: w,
    };
    assert_eq!(at(&b, 0, 0).bottom, line(3.0 * 12700.0 / 9525.0));
    assert_eq!(at(&b, 1, 0).top, line(3.0 * 12700.0 / 9525.0));
    assert_eq!(at(&b, 1, 0).bottom, line(12700.0 / 9525.0));
    assert_eq!(
        at(&b, 1, 0).right,
        line(12700.0 / 9525.0),
        "banded body: 1pt inner vertical"
    );
    // No outer border.
    assert_eq!(at(&b, 0, 0).top, table::Edge::NONE);
    assert_eq!(at(&b, 0, 0).left, table::Edge::NONE);
    assert_eq!(at(&b, 0, 2).right, table::Edge::NONE);
    assert_eq!(
        at(&b, 3, 0).bottom,
        table::Edge::NONE,
        "the table's bottom edge takes `bottom`, which the body does not define"
    );
}

fn accent1(deck: &Deck) -> Rgba {
    let ctx = deck.slide_context(0).unwrap();
    dw_pptx::color::Color {
        base: dw_pptx::color::ColorBase::Scheme(dw_pptx::color::SchemeColor::Accent1),
        transforms: vec![],
    }
    .resolve(&dw_pptx::color::ColorContext {
        theme: &ctx.theme,
        map: &ctx.master.as_ref().unwrap().color_map,
        ph_color: None,
    })
}

/// Column bands alone follow the columns; with row bands too they show in the second band
/// rows only. Both measured on the default style in PowerPoint.
#[test]
fn default_style_column_bands() {
    let run = |flags: &str, rows: usize| -> (Rgba, Vec<Vec<Option<Rgba>>>) {
        let cells: Vec<Vec<String>> = (0..rows)
            .map(|r| (0..4).map(|c| format!("|r{r}c{c}|")).collect::<Vec<_>>())
            .collect();
        let refs: Vec<Vec<&str>> = cells
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let row_refs: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
        let heights: Vec<(i64, &[&str])> = (0..rows).map(|r| (50, row_refs[r])).collect();
        let deck = deck_of(
            &frame(
                5,
                0,
                0,
                400,
                200,
                None,
                &format!(
                    "<a:tblPr {flags}><a:tableStyleId>{DEFAULT_ID}</a:tableStyleId></a:tblPr>"
                ),
                &[100; 4],
                &heights,
            ),
            None,
        );
        let b = lay(&deck);
        let fills = (0..rows)
            .map(|r| (0..4).map(|c| at(&b, r, c).fill).collect())
            .collect();
        (accent1(&deck), fills)
    };
    let (a, fills) = run("firstRow=\"1\" bandCol=\"1\"", 4);
    let c = table::tint(a, 0.6);
    let e = table::tint(a, 0.8);
    assert_eq!(
        fills,
        [
            [Some(a), Some(a), Some(a), Some(a)],
            [Some(c), Some(e), Some(c), Some(e)],
            [Some(c), Some(e), Some(c), Some(e)],
            [Some(c), Some(e), Some(c), Some(e)]
        ]
    );
    assert_eq!(
        run("bandRow=\"1\" bandCol=\"1\"", 4).1,
        [
            [Some(c), Some(c), Some(c), Some(c)],
            [Some(c), Some(e), Some(c), Some(e)],
            [Some(c), Some(c), Some(c), Some(c)],
            [Some(c), Some(e), Some(c), Some(e)]
        ]
    );
}

/// A frame shorter than its rows does not squeeze them: the table grows past the frame.
/// Measured in PowerPoint.
#[test]
fn short_frame_keeps_the_row_heights() {
    let deck = deck_of(
        &frame(
            5,
            10,
            20,
            600,
            120,
            None,
            "<a:tblPr/>",
            &[300, 300],
            &[
                (50, &["|a|", "|b|"]),
                (50, &["|c|", "|d|"]),
                (50, &["|e|", "|f|"]),
            ],
        ),
        None,
    );
    let b = lay(&deck);
    assert_eq!(
        at(&b, 0, 0).rect,
        table::Rect {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 50.0
        }
    );
    assert_eq!(
        at(&b, 2, 1).rect.y,
        120.0,
        "150 px of rows under a 120 px frame"
    );
}

#[test]
fn missing_or_unknown_style_is_a_plain_grid() {
    let black = table::Edge {
        color: rgb(0),
        width: 6350.0 / 9525.0,
    };
    for (pr, origin) in [
        ("<a:tblPr firstRow=\"1\"/>", StyleOrigin::Unstyled),
        (
            "<a:tblPr><a:tableStyleId>{00000000-0000-0000-0000-000000000000}</a:tableStyleId></a:tblPr>",
            StyleOrigin::Unstyled,
        ),
        (
            "<a:tblPr><a:tableStyleId>{0A7D91C4-9F19-4B1F-9B5B-6B5E5B8C8C8C}</a:tableStyleId></a:tblPr>",
            StyleOrigin::Unknown,
        ),
    ] {
        let deck = deck_of(
            &frame(5, 0, 0, 200, 100, None, pr, &[100, 100], &[(50, &["|a|", "|b|"]), (50, &["|c|", "|d|"])]),
            None,
        );
        let b = lay(&deck);
    let l = &b.layout;
        assert_eq!(l.style, origin);
        for c in &l.cells {
            assert_eq!(c.fill, None);
            for e in [c.top, c.right, c.bottom, c.left] {
                assert_eq!(e, black);
            }
        }
    }
}

#[test]
fn file_style_layers_in_order() {
    let ln = |side: &str, w: i64, c: &str| {
        format!(
            r#"<a:{side}><a:ln w="{w}"><a:solidFill><a:srgbClr val="{c}"/></a:solidFill></a:ln></a:{side}>"#
        )
    };
    let fill =
        |c: &str| format!(r#"<a:fill><a:solidFill><a:srgbClr val="{c}"/></a:solidFill></a:fill>"#);
    let part = |borders: &str, c: &str| {
        format!(
            r#"<a:tcStyle><a:tcBdr>{borders}</a:tcBdr>{}</a:tcStyle>"#,
            fill(c)
        )
    };
    let style = format!(
        r#"<a:tblStyle styleId="{{AAAAAAAA-0000-4000-8000-000000000001}}" styleName="s"><a:wholeTbl><a:tcTxStyle><a:schemeClr val="tx1"/></a:tcTxStyle>{}</a:wholeTbl><a:band1H>{}</a:band1H><a:band2H>{}</a:band2H><a:band1V>{}</a:band1V><a:firstCol><a:tcTxStyle b="on"><a:srgbClr val="FF0000"/></a:tcTxStyle>{}</a:firstCol><a:firstRow>{}</a:firstRow></a:tblStyle>"#,
        part(
            &format!(
                "{}{}",
                ln("left", 12700, "111111"),
                ln("insideH", 12700, "222222")
            ),
            "EEEEEE"
        ),
        part("", "FFE9A8"),
        part("", "DDEEFF"),
        part("", "FFDDEE"),
        part(&ln("right", 25400, "FF0000"), "FFCCAA"),
        part(&ln("bottom", 38100, "00AA00"), "8A5A00"),
    );
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            300,
            200,
            None,
            "<a:tblPr firstRow=\"1\" firstCol=\"1\" bandRow=\"1\" bandCol=\"1\"><a:tableStyleId>{AAAAAAAA-0000-4000-8000-000000000001}</a:tableStyleId></a:tblPr>",
            &[100; 3],
            &[(50, &["|h|", "|h|", "|h|"]), (50, &["|a|", "|b|", "|c|"]), (50, &["|d|", "|e|", "|f|"]), (50, &["|g|", "|i|", "|j|"])],
        ),
        Some(&style),
    );
    let b = lay(&deck);
    let l = &b.layout;
    assert_eq!(l.style, StyleOrigin::File);
    assert_eq!(
        at(&b, 0, 0).fill,
        Some(rgb(0x8A5A00)),
        "firstRow over firstCol"
    );
    assert_eq!(at(&b, 1, 0).fill, Some(rgb(0xFFCCAA)));
    assert_eq!(
        at(&b, 2, 0).fill,
        Some(rgb(0xFFCCAA)),
        "the first column is not banded"
    );
    assert_eq!(
        at(&b, 1, 1).fill,
        Some(rgb(0xFFDDEE)),
        "column bands over row bands"
    );
    assert_eq!(at(&b, 2, 1).fill, Some(rgb(0xFFDDEE)));
    assert_eq!(
        at(&b, 1, 2).fill,
        Some(rgb(0xFFE9A8)),
        "no band2V in the style: the even column band leaves the row band"
    );
    let edge = |w: i64, c: u32| table::Edge {
        color: rgb(c),
        width: w as f64 / 9525.0,
    };
    assert_eq!(
        at(&b, 0, 0).bottom,
        edge(38100, 0x00AA00),
        "the header row draws its own bottom"
    );
    assert_eq!(at(&b, 1, 0).top, edge(38100, 0x00AA00));
    assert_eq!(at(&b, 1, 0).bottom, edge(12700, 0x222222));
    assert_eq!(at(&b, 0, 0).left, edge(12700, 0x111111));
    assert_eq!(
        at(&b, 0, 0).right,
        edge(25400, 0xFF0000),
        "the first column draws its own right under the header too"
    );
    assert_eq!(
        at(&b, 1, 0).right,
        edge(25400, 0xFF0000),
        "the first column draws its own right"
    );
    assert_eq!(at(&b, 1, 1).left, edge(25400, 0xFF0000));
}

const LN: &str =
    r#"<a:{side} w="{w}"><a:solidFill><a:srgbClr val="{c}"/></a:solidFill></a:{side}>"#;

fn edge(w: i64, c: u32) -> table::Edge {
    table::Edge {
        color: rgb(c),
        width: w as f64 / 9525.0,
    }
}

/// `a:lnT`-like element, `side` bare.
fn ln(side: &str, w: i64, c: &str) -> String {
    LN.replace("{side}", side)
        .replace("{w}", &w.to_string())
        .replace("{c}", c)
}

#[test]
fn cell_borders_override_the_style_and_settle_shared_edges() {
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            200,
            100,
            None,
            "<a:tblPr/>",
            &[100, 100],
            &[
                (
                    50,
                    &[
                        &format!(
                            "|a|{}{}<a:noFill/>",
                            ln("lnL", 19050, "FF0000"),
                            ln("lnB", 12700, "0000FF")
                        ),
                        "|b|",
                    ],
                ),
                (50, &[&format!("|c|{}", ln("lnT", 38100, "00FF00")), "|d|"]),
            ],
        ),
        None,
    );
    let b = lay(&deck);
    let a = at(&b, 0, 0);
    // The cell's own left line, and its own `a:noFill` over the (absent) style fill.
    assert_eq!(a.left, edge(19050, 0xFF0000));
    assert_eq!(a.fill, None);
    // A shared edge is one line in both cells: the first cell's, whatever the next says.
    assert_eq!(
        a.bottom,
        edge(12700, 0x0000FF),
        "1pt blue over 3pt green: measured"
    );
    assert_eq!(at(&b, 1, 0).top, edge(12700, 0x0000FF));
    // Untouched edges keep the style's.
    let hair = edge(6350, 0);
    assert_eq!(a.top, hair);
    assert_eq!(
        a.right, hair,
        "right side of (0,0) meets left of (0,1): both the style's line"
    );
    assert_eq!(at(&b, 1, 1).left, hair);
    assert_eq!(at(&b, 1, 1).bottom, hair);
}

/// Every pair of cell borders on one shared edge of a table without a style, as measured in
/// PowerPoint: the first cell's border (its right or bottom) decides, and the default grid
/// line it does not state stays black even against the next cell's `a:noFill`.
#[test]
fn shared_edges_follow_the_first_cell() {
    let none = "<a:noFill/>";
    // [first cell's side, next cell's side]: a line, `a:noFill` or nothing stated.
    let red = ln("lnR", 12700, "FF0000");
    let blue = ln("lnL", 38100, "0000FF");
    let thin_red = ln("lnR", 12700, "FF0000");
    let thin_blue = ln("lnL", 12700, "0000FF");
    let no_r = format!("<a:lnR>{none}</a:lnR>");
    let no_l = format!("<a:lnL>{none}</a:lnL>");
    let cases: [(&str, &str, table::Edge); 7] = [
        (&red, &blue, edge(12700, 0xFF0000)),
        (
            &ln("lnR", 38100, "0000FF"),
            &ln("lnL", 12700, "FF0000"),
            edge(38100, 0x0000FF),
        ),
        (&thin_red, &thin_blue, edge(12700, 0xFF0000)),
        (&no_r, &thin_blue, table::Edge::NONE),
        (&thin_red, &no_l, edge(12700, 0xFF0000)),
        (&thin_red, "", edge(12700, 0xFF0000)),
        // Nothing stated on the first side: the default black line, in the next cell's width.
        ("", &thin_blue, edge(12700, 0x000000)),
    ];
    for (a, b, want) in cases {
        let side = |first: &str, next: &str| {
            format!("||{a}{b}")
                .replace("lnR", first)
                .replace("lnL", next)
        };
        let two = lay(&deck_of(
            &frame(
                5,
                0,
                0,
                200,
                100,
                None,
                "<a:tblPr/>",
                &[100, 100],
                &[(50, &[&side("lnR", "lnL"), &side("lnR", "lnL")])],
            ),
            None,
        ));
        assert_eq!(at(&two, 0, 0).right, want, "{a:?} | {b:?}");
        assert_eq!(at(&two, 0, 1).left, want, "one line on both sides");
        let stacked = lay(&deck_of(
            &frame(
                5,
                0,
                0,
                200,
                100,
                None,
                "<a:tblPr/>",
                &[100],
                &[(50, &[&side("lnB", "lnT")]), (50, &[&side("lnB", "lnT")])],
            ),
            None,
        ));
        assert_eq!(at(&stacked, 0, 0).bottom, want, "under: {a:?} | {b:?}");
        assert_eq!(at(&stacked, 1, 0).top, want);
    }
    // The default line against the next cell's `a:noFill` stays a hairline.
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            200,
            100,
            None,
            "<a:tblPr/>",
            &[100, 100],
            &[(50, &["|a|", &format!("|b|{no_l}")])],
        ),
        None,
    );
    let b = lay(&deck);
    assert_eq!(at(&b, 0, 0).right, edge(6350, 0));
    assert_eq!(at(&b, 0, 1).left, edge(6350, 0));
    assert_eq!(
        at(&b, 0, 1).right,
        edge(6350, 0),
        "the table edge is the default line"
    );
}

/// A styled table: the next cell's `a:noFill` leaves the style's line on the shared edge
/// (measured in PowerPoint); its own line replaces it (assumed).
#[test]
fn own_no_fill_keeps_the_style_line() {
    let pr =
        format!("<a:tblPr firstRow=\"1\"><a:tableStyleId>{DEFAULT_ID}</a:tableStyleId></a:tblPr>");
    let white = edge(12700, 0xFFFFFF);
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            200,
            100,
            None,
            &pr,
            &[100, 100],
            &[
                (50, &["|h|", "|h|"]),
                (50, &["|a|", "|b|<a:lnL><a:noFill/></a:lnL>"]),
                (50, &["|c|", &format!("|d|{}", ln("lnL", 25400, "FF0000"))]),
            ],
        ),
        None,
    );
    let b = lay(&deck);
    assert_eq!(
        at(&b, 1, 0).right,
        white,
        "the default style's 1pt inner line"
    );
    assert_eq!(at(&b, 1, 1).left, white);
    assert_eq!(at(&b, 2, 1).left, edge(25400, 0xFF0000), "assumed");
    assert_eq!(at(&b, 2, 0).right, edge(25400, 0xFF0000));
}

#[test]
fn margins_anchor_and_vertical_text() {
    let two = format!(
        "{}{}",
        frame(
            5,
            0,
            0,
            200,
            50,
            None,
            "<a:tblPr/>",
            &[200],
            &[(50, &["|가|"])]
        ),
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="6" name="t6"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="100000"/><a:ext cx="2000000" cy="1000000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="2000000"/></a:tblGrid><a:tr h="1000000"><a:tc><a:txBody><a:bodyPr><a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:r><a:rPr lang="ko-KR" sz="1400"/><a:t>세로</a:t></a:r></a:p></a:txBody><a:tcPr marL="190500" marR="95250" marT="9525" marB="28575" anchor="ctr" vert="vert270"/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
    );
    let deck = deck_of(&two, None);
    let boxes = layout_slide_tables(&deck, 0, &FixedMeasurer, &LayoutOpts::default()).unwrap();
    assert_eq!(boxes.len(), 2);
    let d = &boxes[0].layout.cells[0];
    assert_eq!(d.margins, [9.6, 4.8, 9.6, 4.8], "0.1 in and 0.05 in");
    assert_eq!(
        (d.anchor, d.vert),
        (
            dw_pptx::text::resolve::Anchor::Top,
            dw_pptx::text::resolve::Vert::Horz
        )
    );
    let c = &boxes[1].layout.cells[0];
    assert_eq!(c.margins, [20.0, 1.0, 10.0, 3.0]);
    assert_eq!(c.anchor, dw_pptx::text::resolve::Anchor::Center);
    assert_eq!(c.vert, dw_pptx::text::resolve::Vert::Rot270);
    assert_eq!(c.text.as_ref().map(|t| t.rotation), Some(270));
}

#[test]
fn rows_grow_to_fit_text() {
    let long = "가".repeat(30);
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            100,
            50,
            None,
            "<a:tblPr/>",
            &[100],
            &[(10, &[&format!("|{long}|")]), (40, &["|짧|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let c = at(&b, 0, 0);
    let t = c.text.as_ref().unwrap();
    assert!(t.lines.len() >= 9, "{} lines", t.lines.len());
    assert!(
        !t.overflow,
        "overflow in a box of {} (fit {}, text {}, inset {:?}, height {}, inner {:?})",
        c.rect.h, t.fit_height, t.text_height, t.inset, t.height, b.layout.row_y
    );
    assert!(c.rect.h > 10.0);
    assert_eq!(c.rect.h, t.fit_height);
    assert_eq!(
        b.layout.row_y[2] - b.layout.row_y[1],
        40.0,
        "the next row keeps its height"
    );
}

#[test]
fn style_text_defaults_reach_the_runs() {
    let default =
        format!("<a:tblPr firstRow=\"1\"><a:tableStyleId>{DEFAULT_ID}</a:tableStyleId></a:tblPr>");
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            200,
            100,
            None,
            &default,
            &[100, 100],
            &[(50, &["|머리|", "|h|"]), (50, &["|몸|", "|b|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let run = |r: usize| at(&b, r, 0).text.as_ref().unwrap().lines[0].runs[0].clone();
    let (head, body) = (run(0), run(1));
    assert_eq!(head.color, rgb(0xFFFFFF));
    assert!(head.font.starts_with("700 "), "{}", head.font);
    assert_eq!(body.color, rgb(0));
    assert!(!body.font.contains(" 700 "), "{}", body.font);

    // A style in the file: the first column in red, bold.
    let style = r#"<a:tblStyle styleId="{AAAAAAAA-0000-4000-8000-000000000002}" styleName="s"><a:firstCol><a:tcTxStyle b="on" i="on"><a:srgbClr val="FF0000"/></a:tcTxStyle></a:firstCol><a:firstRow><a:tcTxStyle><a:srgbClr val="0000FF"/></a:tcTxStyle></a:firstRow></a:tblStyle>"#;
    let pr = r#"<a:tblPr firstRow="1" firstCol="1"><a:tableStyleId>{AAAAAAAA-0000-4000-8000-000000000002}</a:tableStyleId></a:tblPr>"#;
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            200,
            100,
            None,
            pr,
            &[100, 100],
            &[(50, &["|a|", "|b|"]), (50, &["|c|", "|d|"])],
        ),
        Some(style),
    );
    let b = lay(&deck);
    let run = |r: usize, c: usize| at(&b, r, c).text.as_ref().unwrap().lines[0].runs[0].clone();
    assert_eq!(run(1, 0).color, rgb(0xFF0000));
    assert!(
        run(1, 0).font.starts_with("italic 700"),
        "{}",
        run(1, 0).font
    );
    assert_eq!(run(0, 0).color, rgb(0x0000FF), "firstRow over firstCol");
    assert_eq!(
        run(1, 1).color,
        rgb(0),
        "nothing in the style: the default text color"
    );
}

#[test]
fn multiline_cell_input_is_stored_as_paragraphs() {
    let mut deck = deck_of(
        &frame(
            5,
            0,
            0,
            600,
            20,
            None,
            "<a:tblPr/>",
            &[300, 300],
            &[(20, &["|가|", "|나|"]), (20, &["|다|", "|라|"])],
        ),
        None,
    );
    let b = layout_slide_tables(&deck, 0, &FixedMeasurer, &LayoutOpts::default())
        .unwrap()
        .remove(0);
    let id = ids(&b, &deck).swap_remove(1);
    deck.set_text(&id, "첫 줄\n둘째 줄\n셋째 줄").unwrap();
    let reopened = Deck::open(deck.save().unwrap()).unwrap();
    let text: Vec<String> = reopened
        .spots(0)
        .unwrap()
        .into_iter()
        .filter(|s| s.id == id)
        .map(|s| s.text)
        .collect();
    assert_eq!(text, ["첫 줄\n둘째 줄\n셋째 줄".to_string()]);
    let after = layout_slide_tables(&reopened, 0, &FixedMeasurer, &LayoutOpts::default())
        .unwrap()
        .remove(0);
    let c = at(&after, 0, 1);
    assert_eq!(
        c.text.as_ref().unwrap().lines.len(),
        3,
        "one line per paragraph"
    );
    assert!(c.rect.h > 20.0, "the row grew: {}", c.rect.h);
}

#[test]
fn hit_areas_follow_the_frame_rotation_and_flips() {
    let xfrm = r#"<p:xfrm rot="5400000"><a:off x="95250" y="190500"/><a:ext cx="1905000" cy="952500"/></p:xfrm>"#;
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            0,
            0,
            Some(xfrm),
            "<a:tblPr/>",
            &[100, 100],
            &[(50, &["|a|", "|b|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let p = hits(&b)[0].poly;
    // The frame is twice the declared height but the row keeps its 50px: the cell is
    // (10,20)–(110,70), turned 90° clockwise around the frame center (110,70).
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    assert!(near(p[0], [160.0, -30.0]), "{p:?}");
    assert!(near(p[2], [110.0, 70.0]), "{p:?}");
    let xfrm = r#"<p:xfrm flipH="1"><a:off x="95250" y="190500"/><a:ext cx="1905000" cy="952500"/></p:xfrm>"#;
    let deck = deck_of(
        &frame(
            5,
            0,
            0,
            0,
            0,
            Some(xfrm),
            "<a:tblPr/>",
            &[100, 100],
            &[(50, &["|a|", "|b|"])],
        ),
        None,
    );
    let b = lay(&deck);
    let p = hits(&b)[0].poly;
    assert!(
        near(p[0], [210.0, 20.0]),
        "mirrored: the first cell sits on the right: {p:?}"
    );
    assert!(near(p[2], [110.0, 70.0]), "{p:?}");
}

#[test]
fn corner_parts_and_table_background() {
    let fill =
        |c: &str| format!(r#"<a:fill><a:solidFill><a:srgbClr val="{c}"/></a:solidFill></a:fill>"#);
    // A style part's border: `a:bottom` wrapping `a:ln` (a cell's own `a:lnB` is bare).
    let sln = |side: &str, w: i64, c: &str| {
        format!(
            r#"<a:{side}><a:ln w="{w}"><a:solidFill><a:srgbClr val="{c}"/></a:solidFill></a:ln></a:{side}>"#
        )
    };
    let corner = |tag: &str, c: &str, borders: &str| {
        format!(
            r#"<a:{tag}><a:tcTxStyle b="on"><a:srgbClr val="FF0000"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{borders}</a:tcBdr>{}</a:tcStyle></a:{tag}>"#,
            fill(c)
        )
    };
    // XSD order: tblBg, firstCol, lastRow, seCell, swCell, firstRow, neCell, nwCell. A
    // background written straight under `a:tblBg` (no `a:fill`) is read too.
    let style = format!(
        r#"<a:tblStyle styleId="{{AAAAAAAA-0000-4000-8000-000000000002}}" styleName="corners"><a:tblBg><a:solidFill><a:srgbClr val="808080"/></a:solidFill></a:tblBg><a:firstCol><a:tcStyle>{}</a:tcStyle></a:firstCol><a:lastRow><a:tcStyle>{}</a:tcStyle></a:lastRow><a:seCell><a:tcStyle>{}</a:tcStyle></a:seCell>{}<a:firstRow><a:tcStyle>{}</a:tcStyle></a:firstRow>{}{}</a:tblStyle>"#,
        fill("F5D27A"),
        fill("008000"),
        fill("00AA00"),
        corner("swCell", "0000AA", &sln("bottom", 38100, "FF00FF")),
        fill("8A5A00"),
        corner("neCell", "AA00AA", ""),
        corner(
            "nwCell",
            "0000FF",
            &format!(
                "{}{}",
                sln("top", 12700, "FF0000"),
                sln("left", 12700, "FF0000")
            )
        )
    );
    let deck_of_flags = |flags: &str| {
        deck_of(
            &frame(
                5,
                0,
                0,
                300,
                200,
                None,
                &format!(
                    r#"<a:tblPr {flags}><a:tableStyleId>{{AAAAAAAA-0000-4000-8000-000000000002}}</a:tableStyleId></a:tblPr>"#
                ),
                &[100; 3],
                &[
                    (50, &["|a|", "|b|", "|c|"]),
                    (50, &["|d|", "|e|", "|f|"]),
                    (50, &["|g|", "|h|", "|i|"]),
                ],
            ),
            Some(&style),
        )
    };
    let deck = deck_of_flags("firstRow=\"1\" lastRow=\"1\" firstCol=\"1\" lastCol=\"1\"");
    let b = lay(&deck);
    assert_eq!(b.layout.bg, Some(rgb(0x808080)), "a:tblBg under the cells");
    assert_eq!(
        at(&b, 0, 0).fill,
        Some(rgb(0x0000FF)),
        "nwCell over firstRow and firstCol"
    );
    assert_eq!(at(&b, 0, 2).fill, Some(rgb(0xAA00AA)));
    assert_eq!(at(&b, 2, 0).fill, Some(rgb(0x0000AA)));
    assert_eq!(at(&b, 2, 2).fill, Some(rgb(0x00AA00)));
    assert_eq!(at(&b, 1, 1).fill, None, "no part covers the middle");
    // The corner part's own lines are the two table edges it sits on.
    assert_eq!(at(&b, 0, 0).top, edge(12700, 0xFF0000));
    assert_eq!(at(&b, 0, 0).left, edge(12700, 0xFF0000));
    assert_eq!(at(&b, 0, 0).right, table::Edge::NONE);
    assert_eq!(at(&b, 2, 0).bottom, edge(38100, 0xFF00FF));
    assert!(at(&b, 0, 0).text.is_some(), "text laid out");

    // One flag alone makes no corner: the cell is just a first-row, last-row or first-column
    // cell. Fill of (0,0), (0,2), (2,0), (2,2) by flags.
    let (fr, lr, fc) = (rgb(0x8A5A00), rgb(0x008000), rgb(0xF5D27A));
    let none = None;
    let corners = [rgb(0x0000FF), rgb(0xAA00AA), rgb(0x0000AA), rgb(0x00AA00)];
    for (flags, want) in [
        ("firstRow=\"1\"", [Some(fr), Some(fr), none, none]),
        ("lastRow=\"1\"", [none, none, Some(lr), Some(lr)]),
        (
            "firstCol=\"1\" lastCol=\"1\"",
            [Some(fc), none, Some(fc), none],
        ),
        (
            "firstRow=\"1\" lastRow=\"1\" firstCol=\"1\" lastCol=\"1\"",
            corners.map(Some),
        ),
    ] {
        let b = lay(&deck_of_flags(flags));
        assert_eq!(
            [
                at(&b, 0, 0).fill,
                at(&b, 0, 2).fill,
                at(&b, 2, 0).fill,
                at(&b, 2, 2).fill
            ],
            want,
            "{flags}"
        );
    }

    // The model keeps the background and the four corner parts.
    let s = &deck.table_styles()[0];
    assert_eq!(
        s.tbl_bg,
        Some(dw_pptx::model::fill::Fill::Solid(
            dw_pptx::color::Color::srgb(0x80, 0x80, 0x80)
        ))
    );
    assert!(
        s.se_cell.is_some() && s.sw_cell.is_some() && s.ne_cell.is_some() && s.nw_cell.is_some()
    );
    assert_eq!(s.nw_cell.as_ref().unwrap().bold, Some(true));
}

#[test]
fn fixture_table_deck() {
    let Some(dir) = std::env::var_os("DW_PPTX_FIXTURES").map(std::path::PathBuf::from) else {
        return;
    };
    let bytes = std::fs::read(dir.join("tables.pptx")).unwrap();
    let deck = Deck::open(bytes).unwrap();
    for i in 0..deck.slide_count() {
        let boxes = layout_slide_tables(&deck, i, &FixedMeasurer, &LayoutOpts::default()).unwrap();
        assert_eq!(boxes.len(), 1, "slide {i}");
        let b = &boxes[0];
        let spots: Vec<String> = deck
            .spots(i)
            .unwrap()
            .into_iter()
            .filter(|s| s.kind == SpotKind::Cell)
            .map(|s| s.id)
            .collect();
        let hits: Vec<String> = b
            .layout
            .hit_areas(b.xfrm.as_ref(), &b.path, b.shape_id)
            .into_iter()
            .map(|h| h.id)
            .collect();
        assert_eq!(hits, spots, "slide {i}");
    }
    // The theme's accent 1 is `2E6FD8`: the banded body of the default style.
    let first = layout_slide_tables(&deck, 0, &FixedMeasurer, &LayoutOpts::default())
        .unwrap()
        .remove(0);
    assert_eq!(first.layout.style, StyleOrigin::BuiltinDefault);
    let fills: Vec<Option<Rgba>> = first.layout.cells.iter().map(|c| c.fill).collect();
    assert!(fills.contains(&Some(rgb(0xCDD5F0))), "{fills:?}");
    assert!(fills.contains(&Some(rgb(0xE8EBF8))), "{fills:?}");
}

/// Editing the origin of a gridSpan / rowSpan merge saves in place: the merge attributes and
/// the continuation cells stay byte-identical, and the saved deck reopens with the new text
/// on the same grid. `DW_PPTX_P7_OUT=<file>` also writes the saved deck for LibreOffice.
#[test]
fn merge_origin_edit_round_trips_through_save() {
    let mut deck = deck_of(
        &frame(
            5,
            0,
            0,
            500,
            150,
            None,
            "<a:tblPr firstRow=\"1\"/>",
            &[100; 5],
            &[
                (50, &["R|구분|", "2|1분기|", "h||", "2|2분기|", "h||"]),
                (50, &["v||", "|계획|", "2|실적|", "h||", "|비고|"]),
                (50, &["|담당|", "|a|", "|b|", "|c|", "|d|"]),
            ],
        ),
        None,
    );
    let src = deck.save().unwrap();
    deck.set_text("ppt/slides/slide1.xml#5/c0,0", "분류\n새 줄")
        .unwrap();
    deck.set_text("ppt/slides/slide1.xml#5/c1,2", "실적 합계")
        .unwrap();
    for cont in ["c0,2", "c1,0", "c1,3"] {
        assert!(deck
            .set_text(&format!("ppt/slides/slide1.xml#5/{cont}"), "x")
            .is_err());
    }
    let out = deck.save().unwrap();
    if let Ok(p) = std::env::var("DW_PPTX_P7_OUT") {
        std::fs::write(p, &out).unwrap();
    }
    let xml = |bytes: &[u8]| {
        String::from_utf8(
            dw_pptx::pkg::Zip::parse(bytes.to_vec())
                .unwrap()
                .read("ppt/slides/slide1.xml")
                .unwrap(),
        )
        .unwrap()
    };
    let (before, after) = (xml(&src), xml(&out));
    for attr in [
        "rowSpan=\"2\"",
        "gridSpan=\"2\"",
        "hMerge=\"1\"",
        "vMerge=\"1\"",
    ] {
        assert_eq!(
            before.matches(attr).count(),
            after.matches(attr).count(),
            "{attr}"
        );
    }
    assert!(after.contains("<a:t>분류</a:t>") && after.contains("<a:t>새 줄</a:t>"));
    assert!(after.contains("<a:t>실적 합계</a:t>"));
    let again = Deck::open(out).unwrap();
    let b = lay(&again);
    assert_eq!(b.layout.cells.len(), 11);
    assert_eq!(
        (at(&b, 0, 0).row_span, at(&b, 1, 2).col_span),
        (2, 2),
        "merge geometry unchanged"
    );
    let texts: Vec<String> = again
        .spots(0)
        .unwrap()
        .into_iter()
        .filter(|s| s.kind == SpotKind::Cell)
        .map(|s| s.text)
        .collect();
    assert_eq!(texts[0], "분류\n새 줄");
    assert!(texts.contains(&"실적 합계".to_string()));
}
