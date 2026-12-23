//! P3 acceptance: text layout on synthetic decks with a deterministic measurer
//! (Hangul/CJK = 1 em, Latin by class). Properties, not pixels: line counts, break positions,
//! fit inside the box, bullet labels, rotation, bidi order.
//! Decks are built inline; `DW_PPTX_FIXTURES=<dir>` adds checks on the generated fixture decks.

use std::path::PathBuf;

use dw_pptx::deck::Deck;
use dw_pptx::pkg::build_zip;
use dw_pptx::text::slide::{layout_slide_text, TextBox};
use dw_pptx::text::{FixedMeasurer, LayoutOpts};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#;
const PRES_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide2.xml"/></Relationships>"#;
const SLIDE_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/></Relationships>"#;
const LAYOUT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#;
const MASTER_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/></Relationships>"#;

fn pres() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>"#
    )
}

fn tree(shapes: &str) -> String {
    format!(
        r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld>"#
    )
}

/// Master: title and body placeholders, a bulleted body style, a title style.
fn master() -> String {
    let ph = |id: u32, ty: &str, x: i64, y: i64, w: i64, h: i64| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{ty}"/><p:cNvSpPr/><p:nvPr><p:ph type="{ty}"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang="ko-KR"/></a:p></p:txBody></p:sp>"#
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster {NS}>{}<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:txStyles><p:titleStyle><a:lvl1pPr algn="ctr"><a:defRPr sz="4400" b="1"/></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr marL="342900" indent="-342900"><a:buFont typeface="Arial"/><a:buChar char="&#8226;"/><a:defRPr sz="2800"/></a:lvl1pPr><a:lvl2pPr marL="742950" indent="-285750"><a:buChar char="&#8211;"/><a:defRPr sz="2400"/></a:lvl2pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#,
        tree(
            &(ph(2, "title", 609600, 274638, 10972800, 1143000)
                + &ph(3, "body", 609600, 1600200, 10972800, 4525963))
        )
    )
}

fn layout() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldLayout {NS} type="obj">{}</p:sldLayout>"#,
        tree("")
    )
}

fn slide(shapes: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld {NS}>{}</p:sld>"#,
        tree(shapes)
    )
}

fn deck_of(slide1: &str, slide2: &str) -> Deck {
    let p = pres();
    let m = master();
    let l = layout();
    let s1 = slide(slide1);
    let s2 = slide(slide2);
    Deck::open(build_zip(&[
        ("[Content_Types].xml", CT.as_bytes(), true),
        ("_rels/.rels", ROOT_RELS.as_bytes(), true),
        ("ppt/presentation.xml", p.as_bytes(), true),
        (
            "ppt/_rels/presentation.xml.rels",
            PRES_RELS.as_bytes(),
            true,
        ),
        ("ppt/slideMasters/slideMaster1.xml", m.as_bytes(), true),
        (
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            MASTER_RELS.as_bytes(),
            true,
        ),
        ("ppt/slideLayouts/slideLayout1.xml", l.as_bytes(), true),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            LAYOUT_RELS.as_bytes(),
            true,
        ),
        ("ppt/slides/slide1.xml", s1.as_bytes(), true),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            SLIDE_RELS.as_bytes(),
            true,
        ),
        ("ppt/slides/slide2.xml", s2.as_bytes(), true),
        (
            "ppt/slides/_rels/slide2.xml.rels",
            SLIDE_RELS.as_bytes(),
            true,
        ),
    ]))
    .unwrap()
}

const EMU: i64 = 9525;

/// A text shape. `x y w h` in px; `body_pr` is the whole `<a:bodyPr .../>` element.
fn shape(id: u32, x: i64, y: i64, w: i64, h: i64, body_pr: &str, paras: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s{id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody>{body_pr}<a:lstStyle/>{paras}</p:txBody></p:sp>"#,
        x * EMU,
        y * EMU,
        w * EMU,
        h * EMU
    )
}

fn bare_shape(id: u32, body_pr: &str, paras: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="b{id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody>{body_pr}<a:lstStyle/>{paras}</p:txBody></p:sp>"#
    )
}

fn para(text: &str, ppr: &str, sz: u32) -> String {
    format!(r#"<a:p>{ppr}<a:r><a:rPr lang="ko-KR" sz="{sz}"/><a:t>{text}</a:t></a:r></a:p>"#)
}

const BP: &str = r#"<a:bodyPr lIns="0" tIns="0" rIns="0" bIns="0" wrap="square"/>"#;

fn lay(d: &Deck, i: usize) -> Vec<TextBox> {
    layout_slide_text(d, i, &FixedMeasurer, &LayoutOpts::default()).unwrap()
}

fn texts(b: &TextBox) -> Vec<String> {
    b.body.lines.iter().map(|l| l.text.clone()).collect()
}

// ── Korean line breaking ─────────────────────────────────────────────────

#[test]
fn korean_breaks_between_words_not_syllables() {
    // 12 pt = 16 px per syllable; a 160 px box holds 10 syllables
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            160,
            400,
            BP,
            &para("가나다 라마바 사아자 차카타파", "", 1200),
        ),
        "",
    );
    let t = texts(&lay(&d, 0)[0]);
    assert_eq!(t, vec!["가나다 라마바 사아자", "차카타파"]);
}

#[test]
fn long_word_breaks_at_syllables_and_punctuation_does_not_start_a_line() {
    // box fits 5 syllables; the word is 7 syllables + a period
    let d = deck_of(
        &shape(2, 0, 0, 80, 400, BP, &para("가나다라마바사.", "", 1200)),
        "",
    );
    let t = texts(&lay(&d, 0)[0]);
    assert_eq!(t.len(), 2, "{t:?}");
    assert!(!t[1].starts_with('.'), "{t:?}");
    assert_eq!(t.concat(), "가나다라마바사.");
}

#[test]
fn closing_punctuation_may_hang_when_enabled() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            82,
            400,
            BP,
            &para("가나다라마.", "<a:pPr hangingPunct=\"1\"/>", 1200),
        ),
        "",
    );
    let t = texts(&lay(&d, 0)[0]);
    // 5 syllables fill the line; the period hangs instead of pulling a syllable down
    assert_eq!(t, vec!["가나다라마."]);
}

#[test]
fn opening_bracket_does_not_end_a_line() {
    let d = deck_of(
        &shape(2, 0, 0, 80, 400, BP, &para("가나다라(마바사", "", 1200)),
        "",
    );
    let t = texts(&lay(&d, 0)[0]);
    assert!(!t[0].ends_with('('), "{t:?}");
}

#[test]
fn latin_words_break_at_spaces_and_long_latin_words_break_by_character() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            100,
            400,
            BP,
            &para("aaa bbb ccc abcdefghijklmnopqrstuvwxyz", "", 1200),
        ),
        "",
    );
    let t = texts(&lay(&d, 0)[0]);
    assert!(t[0].starts_with("aaa bbb"));
    assert!(t.len() >= 3);
    assert_eq!(
        t.join("").replace(' ', ""),
        "aaabbbcccabcdefghijklmnopqrstuvwxyz"
    );
}

#[test]
fn explicit_breaks_and_empty_paragraphs() {
    let d = deck_of(
        &shape(2, 0, 0, 300, 400, BP,
            "<a:p><a:r><a:rPr sz=\"1200\"/><a:t>one</a:t></a:r><a:br/><a:r><a:rPr sz=\"1200\"/><a:t>two</a:t></a:r></a:p><a:p><a:endParaRPr sz=\"2000\"/></a:p><a:p><a:r><a:rPr sz=\"1200\"/><a:t>three</a:t></a:r></a:p>"),
        "",
    );
    let b = &lay(&d, 0)[0];
    assert_eq!(texts(b), vec!["one", "two", "", "three"]);
    // the empty paragraph takes the height of its endParaRPr (20 pt), not of the 12 pt text
    let h = |i: usize| b.body.lines[i].height;
    assert!(h(2) > h(0) * 1.5, "{} vs {}", h(2), h(0));
}

// ── alignment, spacing ───────────────────────────────────────────────────

#[test]
fn alignment_and_justify() {
    let txt = "가나다 라마바 사아자 차카타 파하";
    let mk = |algn: &str| {
        deck_of(
            &shape(
                2,
                0,
                0,
                176,
                400,
                BP,
                &para(txt, &format!("<a:pPr algn=\"{algn}\"/>"), 1200),
            ),
            "",
        )
    };
    let l = &lay(&mk("l"), 0)[0].body.lines[0];
    assert!(l.x.abs() < 0.01);
    let c = &lay(&mk("ctr"), 0)[0].body.lines[0];
    assert!((c.x - (176.0 - c.width) / 2.0).abs() < 0.01);
    let r = &lay(&mk("r"), 0)[0].body.lines[0];
    assert!((r.x + r.width - 176.0).abs() < 0.01);
    let j = lay(&mk("just"), 0);
    let lines = &j[0].body.lines;
    assert!(lines.len() >= 2);
    // justified: full width, and the last line stays ragged
    assert!((lines[0].width - 176.0).abs() < 0.01, "{}", lines[0].width);
    assert!(lines.last().unwrap().width < 176.0);
    // Korean justification spreads over characters: more runs than words
    assert!(lines[0].runs.len() > 3);
}

#[test]
fn line_and_paragraph_spacing() {
    let d = deck_of(
        &shape(2, 0, 0, 400, 400, BP,
            &(para("가", "<a:pPr><a:lnSpc><a:spcPct val=\"200000\"/></a:lnSpc><a:spcAft><a:spcPts val=\"1200\"/></a:spcAft></a:pPr>", 1200)
            + &para("나", "<a:pPr><a:lnSpc><a:spcPts val=\"3000\"/></a:lnSpc></a:pPr>", 1200)
            + &para("다", "", 1200))),
        "",
    );
    let b = &lay(&d, 0)[0];
    let ls = &b.body.lines;
    let natural = 16.0 * 1.2; // FixedMeasurer: ascent .95 + descent .25 em
    assert!((ls[0].height - natural * 2.0).abs() < 0.01);
    // 12 pt space after = 16 px
    assert!((ls[1].y - (ls[0].y + ls[0].height + 16.0)).abs() < 0.01);
    // exact 30 pt = 40 px
    assert!((ls[1].height - 40.0).abs() < 0.01);
    assert!((ls[2].height - natural).abs() < 0.01);
}

#[test]
fn anchors_place_the_text_block() {
    let mk = |anchor: &str| {
        deck_of(
            &shape(
                2,
                0,
                0,
                200,
                100,
                &format!(
                    "<a:bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"{anchor}\"/>"
                ),
                &para("가", "", 1200),
            ),
            "",
        )
    };
    let top = lay(&mk("t"), 0)[0].body.lines[0].y;
    let ctr = lay(&mk("ctr"), 0)[0].body.lines[0].y;
    let bot = lay(&mk("b"), 0)[0].body.lines[0].y;
    assert!(top.abs() < 0.01);
    assert!((ctr - (100.0 - 19.2) / 2.0).abs() < 0.01);
    assert!((bot - (100.0 - 19.2)).abs() < 0.01);
}

// ── runs, tabs, effects ──────────────────────────────────────────────────

#[test]
fn run_formatting_reaches_the_glyph_runs() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            600,
            100,
            BP,
            r#"<a:p><a:r><a:rPr sz="1200" b="1" i="1" u="sng" strike="sngStrike" spc="300"><a:solidFill><a:srgbClr val="C0392B"/></a:solidFill><a:highlight><a:srgbClr val="FFFF00"/></a:highlight></a:rPr><a:t>fmt</a:t></a:r><a:r><a:rPr sz="1200" baseline="30000"/><a:t>up</a:t></a:r></a:p>"#,
        ),
        "",
    );
    let runs = &lay(&d, 0)[0].body.lines[0].runs;
    let r = &runs[0];
    assert!(r.font.starts_with("italic 700 16px"), "{}", r.font);
    assert_eq!(r.underline.as_deref(), Some("sng"));
    assert_eq!(r.strike.as_deref(), Some("sngStrike"));
    assert_eq!((r.color.r, r.color.g, r.color.b), (0xC0, 0x39, 0x2B));
    assert_eq!(r.highlight.map(|h| (h.r, h.g, h.b)), Some((255, 255, 0)));
    assert!((r.letter_spacing - 4.0).abs() < 0.01); // 3 pt
    let sup = &runs[1];
    assert!(sup.size_px < r.size_px && sup.rise > 0.0);
}

#[test]
fn tab_stops_advance_to_the_next_stop() {
    let d = deck_of(
        &shape(2, 0, 0, 600, 100, BP,
            "<a:p><a:pPr><a:tabLst><a:tab pos=\"1905000\" algn=\"l\"/></a:tabLst></a:pPr><a:r><a:rPr sz=\"1200\"/><a:t>ab</a:t></a:r><a:r><a:rPr sz=\"1200\"/><a:t>\t</a:t></a:r><a:r><a:rPr sz=\"1200\"/><a:t>cd</a:t></a:r></a:p>"),
        "",
    );
    let runs = &lay(&d, 0)[0].body.lines[0].runs;
    // 1905000 EMU = 200 px: the second word starts exactly there
    let cd = runs.iter().find(|r| r.text == "cd").unwrap();
    assert!((cd.x - 200.0).abs() < 0.01, "{}", cd.x);
}

#[test]
fn slide_number_fields_show_the_slide_number() {
    let f = r#"<a:p><a:r><a:rPr sz="1200"/><a:t>p. </a:t></a:r><a:fld id="{1}" type="slidenum"><a:rPr sz="1200"/><a:t>1</a:t></a:fld></a:p>"#;
    let d = deck_of(
        &shape(2, 0, 0, 300, 50, BP, f),
        &shape(2, 0, 0, 300, 50, BP, f),
    );
    assert_eq!(texts(&lay(&d, 0)[0]), vec!["p. 1"]);
    assert_eq!(texts(&lay(&d, 1)[0]), vec!["p. 2"]);
}

#[test]
fn caps_and_theme_font_tokens() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            300,
            50,
            BP,
            r#"<a:p><a:r><a:rPr sz="1200" cap="all"><a:latin typeface="+mj-lt"/></a:rPr><a:t>abc</a:t></a:r></a:p>"#,
        ),
        "",
    );
    let r = &lay(&d, 0)[0].body.lines[0].runs[0];
    assert_eq!(r.text, "ABC");
    // `+mj-lt` resolved through the theme (the office default theme here), never left as a token
    assert!(!r.font.contains('+'), "{}", r.font);
}

#[test]
fn serif_faces_fall_back_to_noto_serif() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            300,
            50,
            BP,
            r#"<a:p><a:r><a:rPr sz="1200"><a:ea typeface="바탕"/></a:rPr><a:t>가</a:t></a:r></a:p>"#,
        ),
        "",
    );
    let r = &lay(&d, 0)[0].body.lines[0].runs[0];
    assert!(
        r.font.contains("\"바탕\", \"Noto Serif KR\", serif"),
        "{}",
        r.font
    );
}

// ── inheritance ──────────────────────────────────────────────────────────

fn ph(id: u32, ty: &str, paras: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="ph{id}"/><p:cNvSpPr/><p:nvPr><p:ph type="{ty}"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>"#
    )
}

#[test]
fn placeholder_text_inherits_master_styles_and_geometry() {
    let d = deck_of(
        &(ph(2, "title", "<a:p><a:r><a:rPr lang=\"ko-KR\"/><a:t>제목</a:t></a:r></a:p>")
            + &ph(3, "body", "<a:p><a:r><a:rPr lang=\"ko-KR\"/><a:t>본문</a:t></a:r></a:p><a:p><a:pPr lvl=\"1\"/><a:r><a:rPr lang=\"ko-KR\"/><a:t>하위</a:t></a:r></a:p>")),
        "",
    );
    let boxes = lay(&d, 0);
    let title = &boxes[0];
    assert!((title.rect.x - 609600.0 / 9525.0).abs() < 0.01); // geometry from the master
    let tr = &title.body.lines[0].runs[0];
    assert!(tr.font.starts_with("700 58.667px"), "{}", tr.font); // 44 pt bold from titleStyle
                                                                 // centered from the title style
    let l = &title.body.lines[0];
    assert!((l.x + l.width / 2.0 - title.rect.w / 2.0).abs() < 0.5);
    let body = &boxes[1];
    let size = |i: usize| {
        body.body.lines[i]
            .runs
            .iter()
            .find(|r| !r.bullet)
            .unwrap()
            .size_px
    };
    assert!((size(0) - 28.0 * 96.0 / 72.0).abs() < 0.01);
    assert!((size(1) - 24.0 * 96.0 / 72.0).abs() < 0.01);
    // bullets from the master's bodyStyle, hanging at marL
    let b0 = &body.body.lines[0].runs[0];
    assert!(b0.bullet && b0.text == "\u{2022}");
    let t0 = &body.body.lines[0].runs[1];
    assert!(
        (t0.x - body.body.inset[0] - 342900.0 / 9525.0).abs() < 0.01,
        "text x {} inset {:?} bullet {} w {}",
        t0.x,
        body.body.inset,
        b0.x,
        b0.width
    );
}

// ── bullets ──────────────────────────────────────────────────────────────

#[test]
fn auto_numbers_count_per_level_and_scheme() {
    let item = |lvl: u32, scheme: &str, t: &str| {
        format!(
            r#"<a:p><a:pPr marL="{}" indent="-285750" lvl="{lvl}"><a:buAutoNum type="{scheme}"/></a:pPr><a:r><a:rPr sz="1200"/><a:t>{t}</a:t></a:r></a:p>"#,
            285750 * (lvl + 1)
        )
    };
    let paras = item(0, "arabicPeriod", "a")
        + &item(0, "arabicPeriod", "b")
        + &item(1, "alphaLcParenR", "c")
        + &item(1, "alphaLcParenR", "d")
        + &item(0, "arabicPeriod", "e")
        + &item(0, "romanUcPeriod", "f");
    let d = deck_of(&shape(2, 0, 0, 400, 300, BP, &paras), "");
    let labels: Vec<String> = lay(&d, 0)[0]
        .body
        .lines
        .iter()
        .map(|l| l.runs[0].text.clone())
        .collect();
    assert_eq!(labels, vec!["1.", "2.", "a)", "b)", "3.", "I."]);
}

#[test]
fn bullet_size_color_and_symbol_font() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            400,
            100,
            BP,
            r#"<a:p><a:pPr marL="285750" indent="-285750"><a:buClr><a:srgbClr val="C0392B"/></a:buClr><a:buSzPct val="150000"/><a:buFont typeface="Wingdings"/><a:buChar char="&#167;"/></a:pPr><a:r><a:rPr sz="1200"/><a:t>항목</a:t></a:r></a:p>"#,
        ),
        "",
    );
    let b = &lay(&d, 0)[0].body.lines[0].runs[0];
    assert!(b.bullet);
    assert_eq!(b.text, "\u{25AA}"); // Wingdings § mapped to Unicode
    assert!((b.size_px - 24.0).abs() < 0.01);
    assert_eq!((b.color.r, b.color.g, b.color.b), (0xC0, 0x39, 0x2B));
}

#[test]
fn empty_paragraphs_show_no_bullet() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            400,
            100,
            BP,
            r#"<a:p><a:pPr marL="285750" indent="-285750"><a:buChar char="&#8226;"/></a:pPr><a:endParaRPr sz="1200"/></a:p>"#,
        ),
        "",
    );
    assert!(lay(&d, 0)[0].body.lines[0].runs.is_empty());
}

// ── autofit ──────────────────────────────────────────────────────────────

const LONG: &str = "가나다라마바사아자차카타파하 가나다라마바사아자차카타파하 가나다라마바사아자차카타파하 가나다라마바사아자차카타파하 가나다라마바사아자차카타파하 가나다라마바사아자차카타파하";

#[test]
fn stored_norm_autofit_values_are_used_as_written() {
    let mk = |bp: &str| deck_of(&shape(2, 0, 0, 200, 120, bp, &para(LONG, "", 1800)), "");
    let plain = lay(
        &mk(r#"<a:bodyPr wrap="square"><a:noAutofit/></a:bodyPr>"#),
        0,
    );
    assert!(plain[0].body.overflow);
    assert_eq!(plain[0].body.font_scale, 1.0);
    let fit = lay(
        &mk(
            r#"<a:bodyPr wrap="square"><a:normAutofit fontScale="50000" lnSpcReduction="20000"/></a:bodyPr>"#,
        ),
        0,
    );
    assert_eq!(fit[0].body.font_scale, 0.5);
    let r = &fit[0].body.lines[0].runs[0];
    assert!((r.size_px - 9.0 * 96.0 / 72.0).abs() < 0.01); // 18 pt at 50 %
}

#[test]
fn overflowing_norm_autofit_boxes_refit_after_an_edit() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            200,
            120,
            r#"<a:bodyPr wrap="square"><a:normAutofit/></a:bodyPr>"#,
            &para(LONG, "", 1800),
        ),
        "",
    );
    // the file says 100 %: laid out as stored it overflows
    let stored = layout_slide_text(&d, 0, &FixedMeasurer, &LayoutOpts { refit: false }).unwrap();
    assert!(stored[0].body.overflow);
    let refit = layout_slide_text(&d, 0, &FixedMeasurer, &LayoutOpts { refit: true }).unwrap();
    let b = &refit[0].body;
    assert!(!b.overflow, "scale {}", b.font_scale);
    assert!(b.font_scale < 1.0 && b.font_scale >= 0.25);
    // the text block fits inside the box (insets 3.6 px top and bottom)
    assert!(b.text_height <= 120.0 - 7.2 + 0.5, "text {}", b.text_height);
}

#[test]
fn shape_autofit_reports_the_height_that_holds_the_text() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            200,
            20,
            r#"<a:bodyPr wrap="square" tIns="0" bIns="0"><a:spAutoFit/></a:bodyPr>"#,
            &para(LONG, "", 1200),
        ),
        "",
    );
    let b = &lay(&d, 0)[0].body;
    assert!(b.fit_height > 20.0);
    assert!((b.fit_height - b.lines.iter().map(|l| l.height).sum::<f64>()).abs() < 0.01);
}

#[test]
fn no_wrap_does_not_break_and_keeps_alignment() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            100,
            50,
            r#"<a:bodyPr wrap="none" lIns="0" rIns="0"/>"#,
            &para(
                "가나다 라마바 사아자 차카타 파하 가나다 라마바",
                "<a:pPr algn=\"ctr\"/>",
                1200,
            ),
        ),
        "",
    );
    let b = &lay(&d, 0)[0].body;
    assert_eq!(b.lines.len(), 1);
    let l = &b.lines[0];
    assert!(l.width > 100.0);
    assert!((l.x + l.width / 2.0 - 50.0).abs() < 0.5); // overflows both sides evenly
}

// ── vertical text ────────────────────────────────────────────────────────

#[test]
fn vertical_modes() {
    let mk = |vert: &str| {
        deck_of(
            &shape(
                2,
                0,
                0,
                100,
                300,
                &format!("<a:bodyPr vert=\"{vert}\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/>"),
                &para("세로쓰기 시험 ABC", "", 1200),
            ),
            "",
        )
    };
    let v = &lay(&mk("vert"), 0)[0].body;
    assert_eq!((v.rotation, v.width, v.height), (90, 300.0, 100.0)); // laid out in the rotated box
    assert_eq!(v.lines.len(), 1);
    assert_eq!(lay(&mk("vert270"), 0)[0].body.rotation, 270);
    // eaVert: CJK upright per character, Latin stays a rotated run
    let e = &lay(&mk("eaVert"), 0)[0].body;
    assert!(e.lines[0].runs.iter().any(|r| r.upright && r.text == "세"));
    assert!(e.lines[0]
        .runs
        .iter()
        .any(|r| !r.upright && r.text.contains("ABC")));
    // wordArtVert: every character upright, one cell per character, columns wrap by height
    let short = deck_of(
        &shape(
            2,
            0,
            0,
            100,
            150,
            "<a:bodyPr vert=\"wordArtVert\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/>",
            &para("세로쓰기 시험 ABC", "", 1200),
        ),
        "",
    );
    let w = &lay(&short, 0)[0].body;
    assert!(w.lines.iter().flat_map(|l| &l.runs).all(|r| r.upright));
    assert!(
        w.lines.len() >= 2,
        "{:?}",
        w.lines
            .iter()
            .map(|l| (l.text.clone(), l.width))
            .collect::<Vec<_>>()
    );
    // columns left to right: the first line ends up at the larger layout y
    assert!(w.lines[0].y > w.lines[1].y);
}

// ── bidi ─────────────────────────────────────────────────────────────────

#[test]
fn rtl_runs_are_ordered_visually() {
    let d = deck_of(
        &shape(
            2,
            0,
            0,
            400,
            50,
            BP,
            r#"<a:p><a:pPr algn="r" rtl="1"/><a:r><a:rPr lang="ar-SA" sz="1200"/><a:t>مرحبا</a:t></a:r><a:r><a:rPr lang="ko-KR" sz="1200"/><a:t> 한국어</a:t></a:r></a:p>"#,
        ),
        "",
    );
    let l = &lay(&d, 0)[0].body.lines[0];
    assert_eq!(l.text, "مرحبا 한국어"); // logical order kept for search
    let ar = l.runs.iter().find(|r| r.rtl).unwrap();
    let ko = l.runs.iter().find(|r| r.text.contains("한국어")).unwrap();
    // in an RTL paragraph the first (Arabic) run sits to the right of the Korean one
    assert!(ar.x > ko.x, "arabic {} korean {}", ar.x, ko.x);
    assert!((l.x + l.width - 400.0).abs() < 0.5);
}

// ── missing geometry (the D2 tests, on the new API) ───────────────────────

fn rect_of(b: &TextBox) -> (f64, f64, f64, f64) {
    (b.rect.x, b.rect.y, b.rect.w, b.rect.h)
}

#[test]
fn d2_shape_without_xfrm_becomes_a_full_width_horizontal_paragraph() {
    let d = deck_of(
        &bare_shape(2, "<a:bodyPr/>", &para("주민번호 900101-1234568", "", 1800)),
        "",
    );
    let b = &lay(&d, 0)[0];
    assert!(b.fallback);
    assert_eq!(b.rect.w, 12192000.0 / 9525.0); // slide width
    assert_eq!(b.rect.x, 0.0);
    assert!(b.rect.h >= 1.0);
    assert_eq!(texts(b), vec!["주민번호 900101-1234568"]);
}

#[test]
fn d2_existing_content_stays_and_fallback_boxes_stack_below_it() {
    let d = deck_of(
        &(shape(2, 10, 10, 500, 60, "<a:bodyPr/>", &para("제목", "", 1800))
            + &bare_shape(3, "<a:bodyPr/>", &para("첫째 줄", "", 1800))
            + &bare_shape(4, "<a:bodyPr/>", &para("둘째 줄", "", 1800))),
        "",
    );
    let boxes = lay(&d, 0);
    assert_eq!(rect_of(&boxes[0]), (10.0, 10.0, 500.0, 60.0)); // untouched
    assert!(!boxes[0].fallback);
    let (a, b, c) = (&boxes[0], &boxes[1], &boxes[2]);
    assert!(b.rect.y >= a.rect.y + a.rect.h);
    assert!(c.rect.y >= b.rect.y + b.rect.h);
    assert_eq!(texts(b), vec!["첫째 줄"]);
    assert_eq!(texts(c), vec!["둘째 줄"]);
}

#[test]
fn d2_empty_boxes_and_vertical_boxes_are_left_alone() {
    let d = deck_of(
        &(bare_shape(
            2,
            "<a:bodyPr/>",
            "<a:p><a:endParaRPr lang=\"ko-KR\"/></a:p>",
        ) + &bare_shape(3, "<a:bodyPr vert=\"vert\"/>", &para("세로", "", 1800))),
        "",
    );
    // neither is moved to a fallback position: no text to place / vertical text keeps its (absent) box
    assert!(lay(&d, 0).iter().all(|b| !b.fallback));
}

// ── generated fixture decks ──────────────────────────────────────────────

fn fixture(name: &str) -> Option<Deck> {
    let dir = PathBuf::from(std::env::var_os("DW_PPTX_FIXTURES")?);
    Some(Deck::open(std::fs::read(dir.join(format!("{name}.pptx"))).ok()?).unwrap())
}

#[test]
fn fixture_korean_text_lines_stay_in_their_boxes() {
    let Some(d) = fixture("korean-text") else {
        return;
    };
    for i in 0..d.slide_count() {
        let boxes = lay(&d, i);
        assert!(!boxes.is_empty());
        for b in &boxes {
            for l in &b.body.lines {
                let inner = b.rect.w - b.body.inset[0] - b.body.inset[2];
                assert!(
                    l.width <= inner + 20.0 || b.body.overflow,
                    "{} line {:?}",
                    b.name,
                    l.text
                );
            }
        }
    }
    // slide 3: the stored 70 % fit is used; "no autofit" overflows; spAutoFit reports a taller box
    let boxes = lay(&d, 2);
    let by = |n: &str| boxes.iter().find(|b| b.name.contains(n)).unwrap();
    assert_eq!(by("70%").body.font_scale, 0.7);
    assert!(by("넘침").body.overflow);
    assert!(by("spAutoFit").body.fit_height > by("spAutoFit").rect.h);
}

#[test]
fn fixture_missing_geometry_deck() {
    let Some(d) = fixture("missing-geometry") else {
        return;
    };
    let boxes = lay(&d, 0);
    let fb: Vec<&TextBox> = boxes.iter().filter(|b| b.fallback).collect();
    assert_eq!(fb.len(), 2, "two text shapes lost their xfrm");
    let top = &boxes[0];
    assert!(fb[0].rect.y >= top.rect.y + top.rect.h);
    assert!(fb[1].rect.y >= fb[0].rect.y + fb[0].rect.h);
}

#[test]
fn fixture_placeholders_inherit_text_styles() {
    let Some(d) = fixture("placeholders-inherit") else {
        return;
    };
    for i in 0..d.slide_count() {
        for b in lay(&d, i) {
            for l in &b.body.lines {
                for r in &l.runs {
                    assert!(
                        r.size_px > 4.0 && !r.font.contains('+'),
                        "{} {}",
                        b.name,
                        r.font
                    );
                }
            }
        }
    }
}

#[test]
fn fixture_all_decks_lay_out_without_panicking() {
    let Some(dir) = std::env::var_os("DW_PPTX_FIXTURES").map(PathBuf::from) else {
        return;
    };
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) != Some("pptx")
            || p.to_string_lossy().contains("large-200")
        {
            continue;
        }
        let d = Deck::open(std::fs::read(&p).unwrap()).unwrap();
        for i in 0..d.slide_count() {
            let _ = lay(&d, i);
        }
    }
}

// ── the compact line breaker never allows a break UAX #14 forbids ─────────

#[test]
fn compact_line_breaker_is_never_looser_than_uax14() {
    // Same-text decks laid out narrowly: every line break the engine makes must also be a break
    // opportunity of the reference implementation (Hangul aside, which is stricter by design).
    let corpus = [
        "Hello, world! (see 12,345.67) and \"quoted\" text-with-hyphens, e-mail; 50% off $20 well-known",
        "日本語のテキストです。「括弧」も、句読点も！正しく折り返します。",
        "中文文本，包含标点符号。（括号）还有“引号”。",
        "mixed 中文 and English、with 句読点. End.",
        "a — b – c … d",
    ];
    for text in corpus {
        for w in [100, 120, 144, 200] {
            let d = deck_of(
                &shape(
                    2,
                    0,
                    0,
                    w,
                    600,
                    BP,
                    &para(&text.replace('&', "&amp;").replace('"', "&quot;"), "", 1200),
                ),
                "",
            );
            let b = &lay(&d, 0)[0];
            let ref_breaks: Vec<usize> = unicode_linebreak::linebreaks(text)
                .map(|(i, _)| i)
                .collect();
            let mut pos = 0usize;
            for l in &b.body.lines {
                while text[pos..].starts_with(' ') {
                    pos += 1;
                }
                assert!(
                    text[pos..].starts_with(&l.text),
                    "line {:?} not at {pos} of {text:?}",
                    l.text
                );
                pos += l.text.len();
                if pos == text.len() {
                    break;
                }
                // the break may follow the spaces that were trimmed from the line
                let mut end = pos;
                while text[end..].starts_with(' ') {
                    end += 1;
                }
                assert!(
                    (pos..=end).any(|p| ref_breaks.contains(&p)),
                    "break at {pos} in {text:?} (w={w}) is not a UAX#14 opportunity; line {:?}",
                    l.text
                );
            }
        }
    }
}
