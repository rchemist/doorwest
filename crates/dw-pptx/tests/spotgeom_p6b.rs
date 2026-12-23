//! P6b: spot geometry and find lines. Properties on a hand-built deck and the deterministic
//! measurer: a spot's band maps into its box, cell spots cover their cell, a rotated box keeps
//! its text inside, find lines name the glyph runs.

use dw_pptx::deck::Deck;
use dw_pptx::pkg::build_zip;
use dw_pptx::spotgeom::{find_lines_json, spots_json};
use dw_pptx::text::layout::LayoutOpts;
use dw_pptx::text::measure::FixedMeasurer;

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

/// Numbers of the first `"key":[...]` array in `json`.
fn nums(json: &str, key: &str) -> Vec<f64> {
    let k = format!("\"{key}\":[");
    let a = json.find(&k).expect("key") + k.len();
    let b = json[a..].find(']').unwrap() + a;
    json[a..b].split(',').map(|v| v.parse().unwrap()).collect()
}

fn apply(m: &[f64], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Spot objects of the JSON array (the fields hold no braces in these tests).
fn objects(json: &str) -> Vec<&str> {
    json.trim_matches(|c| c == '[' || c == ']')
        .split("},{")
        .collect()
}

fn spots(deck: &Deck) -> String {
    spots_json(deck, 0, &FixedMeasurer, &LayoutOpts::default()).unwrap()
}

#[test]
fn paragraph_bands_stack_inside_the_box_and_carry_the_caption() {
    let body = format!(
        "{}{}{}",
        para("", "접수"),
        para("", "이름: 홍길동"),
        para("", "내용")
    );
    let deck = deck_of(&sp(2, (100, 100, 300, 200), "", &body, ""), "");
    let json = spots(&deck);
    let o = objects(&json);
    assert_eq!(o.len(), 3, "{json}");
    let mut last = f64::MIN;
    for (k, s) in o.iter().enumerate() {
        let (m, b) = (nums(s, "m"), nums(s, "b"));
        let (x, y) = apply(&m, (b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0);
        assert!(
            x > 100.0 && x < 400.0 && y > 100.0 && y < 300.0,
            "{k}: {x},{y}"
        );
        assert!(y > last, "bands run top to bottom");
        last = y;
    }
    assert!(o[1].contains("\"hint\":\"이름\""), "{}", o[1]);
    assert!(o[0].contains("\"hint\":null"), "{}", o[0]);
    assert!(o[0].contains("\"multi\":false"));
}

#[test]
fn a_short_paragraph_above_is_the_caption() {
    let body = format!("{}{}", para("", "성명"), para("", "홍길동"));
    let deck = deck_of(&sp(2, (100, 100, 300, 100), "", &body, ""), "");
    let json = spots(&deck);
    assert!(objects(&json)[1].contains("\"hint\":\"성명\""), "{json}");
}

#[test]
fn a_rotated_box_keeps_its_bands_inside_the_turned_box() {
    // 300×100 box at (100,100) turned 90° around (250,150): it covers x 200..300, y 0..300
    let deck = deck_of(
        &sp(
            2,
            (100, 100, 300, 100),
            r#" rot="5400000""#,
            &para("", "돌린 글"),
            "",
        ),
        "",
    );
    let json = spots(&deck);
    let (m, b) = (nums(&json, "m"), nums(&json, "b"));
    let (x, y) = apply(&m, (b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0);
    assert!(x > 195.0 && x < 305.0, "x {x}");
    assert!(y > 0.0 && y < 300.0, "y {y}");
}

#[test]
fn cell_spots_cover_their_cell_and_name_the_left_cell() {
    let deck = deck_of(&table(4, &xfrm(100, 100, "")), "");
    let json = spots(&deck);
    let o = objects(&json);
    assert_eq!(o.len(), 2, "{json}");
    assert!(o[0].contains("\"kind\":\"cell\"") && o[0].contains("\"multi\":true"));
    assert!(o[1].contains("\"hint\":\"가\""), "{}", o[1]);
    let (m0, m1) = (nums(o[0], "m"), nums(o[1], "m"));
    assert!(m1[4] > m0[4], "second cell starts right of the first");
    let b = nums(o[1], "b");
    assert!(b[1] > 0.0 && b[3] > 0.0);
}

#[test]
fn find_lines_give_runs_with_a_matrix_to_the_slide() {
    let deck = deck_of(
        &sp(2, (100, 100, 300, 100), "", &para("", "찾을 낱말"), ""),
        "",
    );
    let json = find_lines_json(&deck, 0, &FixedMeasurer, &LayoutOpts::default()).unwrap();
    // laid out as one run per word and per space
    assert!(
        json.contains("\"찾을\"") && json.contains("\"낱말\""),
        "{json}"
    );
    let m = nums(&json, "m");
    let r = json.find("\"r\":[[").unwrap();
    let head = &json[r + 6..];
    let tail = &head[head.find("\",").unwrap() + 2..];
    let v: Vec<f64> = tail
        .split(',')
        .take(6)
        .map(|x| x.parse().unwrap())
        .collect();
    // x, width, letterSpacing, baseline, ascent, descent
    let (sx, sy) = apply(&m, v[0], v[3]);
    assert!(
        (100.0..400.0).contains(&sx) && sy > 100.0 && sy < 200.0,
        "{sx},{sy}"
    );
    assert!(v[1] > 20.0, "width {}", v[1]);
}

#[test]
fn find_lines_include_master_text_and_table_cells_but_no_bullets() {
    let deck = deck_of(
        &table(4, &xfrm(100, 100, "")),
        &sp(5, (10, 10, 200, 50), "", &para("", "머리글"), ""),
    );
    let json = find_lines_json(&deck, 0, &FixedMeasurer, &LayoutOpts::default()).unwrap();
    assert!(
        json.contains("\"머리글\"") && json.contains("\"가\"") && json.contains("\"나\""),
        "{json}"
    );
    let bullet = r#"<a:p><a:pPr marL="342900" indent="-342900"><a:buChar char="•"/></a:pPr><a:r><a:rPr lang="ko-KR" sz="2000"/><a:t>항목</a:t></a:r></a:p>"#;
    let deck = deck_of(&sp(2, (100, 100, 300, 100), "", bullet, ""), "");
    let json = find_lines_json(&deck, 0, &FixedMeasurer, &LayoutOpts::default()).unwrap();
    assert!(
        json.contains("\"항목\"") && !json.contains("\"•\""),
        "{json}"
    );
}
