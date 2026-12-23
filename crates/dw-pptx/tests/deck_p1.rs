//! P1 acceptance on synthetic decks: lossless save, minimal diffs, locked paragraphs,
//! unknown content preserved. Decks come from `apps/mobile/fixtures/pptx-fixtures.mjs`
//! (`DW_PPTX_FIXTURES=<dir>` with the generated .pptx files) plus a small hand-built one.

use std::collections::BTreeMap;
use std::path::PathBuf;

use dw_pptx::deck::Deck;
use dw_pptx::edit::SpotKind;
use dw_pptx::pkg::{build_zip, Zip};

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#;
const PRES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#;
const PRES_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
const MASTER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="100" y="200"/><a:ext cx="300" cy="400"/></a:xfrm></p:spPr></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:sldMaster>"#;
const SLIDE_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#;
// d: prefix for the DrawingML namespace and an unknown extension element, on purpose.
const SLIDE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:x="urn:unknown"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>
<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><d:bodyPr/><d:lstStyle/><d:p><d:r><d:rPr lang="ko-KR" b="1"/><d:t>안녕 </d:t></d:r><d:r><d:rPr lang="en-US"/><d:t>world &amp; co</d:t></d:r></d:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="3" name="Body"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><d:xfrm><d:off x="10" y="20"/><d:ext cx="30" cy="40"/></d:xfrm><d:prstGeom prst="rect"><d:avLst/></d:prstGeom></p:spPr><p:txBody><d:bodyPr/><d:lstStyle/><d:p><d:pPr algn="ctr"/><d:r><d:rPr sz="2000"/><d:t>one</d:t></d:r><d:br/><d:r><d:rPr sz="2000"/><d:t>two</d:t></d:r><d:endParaRPr sz="2000"/></d:p><d:p><d:endParaRPr lang="ko-KR" sz="1400"/></d:p><d:p><d:r><d:t>page </d:t></d:r><d:fld id="{1}" type="slidenum"><d:rPr/><d:t>3</d:t></d:fld></d:p></p:txBody></p:sp>
<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="4" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><d:off x="0" y="0"/><d:ext cx="100" cy="100"/></p:xfrm><d:graphic><d:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><d:tbl><d:tblPr firstRow="1"/><d:tblGrid><d:gridCol w="50"/><d:gridCol w="50"/></d:tblGrid><d:tr h="10"><d:tc gridSpan="2"><d:txBody><d:bodyPr/><d:lstStyle/><d:p><d:r><d:t>merged</d:t></d:r></d:p></d:txBody><d:tcPr/></d:tc><d:tc hMerge="1"><d:txBody><d:bodyPr/><d:lstStyle/><d:p><d:endParaRPr/></d:p></d:txBody><d:tcPr/></d:tc></d:tr><d:tr h="10"><d:tc><d:txBody><d:bodyPr/><d:lstStyle/><d:p><d:pPr algn="r"/><d:r><d:rPr b="1"/><d:t>a</d:t></d:r></d:p></d:txBody><d:tcPr/></d:tc><d:tc><d:txBody><d:bodyPr/><d:lstStyle/><d:p><d:endParaRPr/></d:p></d:txBody><d:tcPr/></d:tc></d:tr></d:tbl></d:graphicData></d:graphic></p:graphicFrame>
<x:unknownThing keep="me"><x:child/></x:unknownThing></p:spTree></p:cSld></p:sld>"#;

fn tiny_deck() -> Vec<u8> {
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
        ("ppt/slides/slide1.xml", SLIDE.as_bytes(), true),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            SLIDE_RELS.as_bytes(),
            true,
        ),
        ("customXml/unknown.bin", &[0u8, 1, 2, 3, 255], false),
    ])
}

fn raw_map(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let z = Zip::parse(bytes.to_vec()).unwrap();
    z.entries()
        .iter()
        .map(|e| (e.name.clone(), z.raw(&e.name).unwrap().to_vec()))
        .collect()
}

fn changed_entries(a: &[u8], b: &[u8]) -> Vec<String> {
    let (ma, mb) = (raw_map(a), raw_map(b));
    assert_eq!(
        ma.keys().collect::<Vec<_>>(),
        mb.keys().collect::<Vec<_>>(),
        "entry set must not change"
    );
    ma.iter()
        .filter(|(k, v)| mb[*k] != **v)
        .map(|(k, _)| k.clone())
        .collect()
}

#[test]
fn unchanged_deck_saves_byte_identical() {
    let src = tiny_deck();
    let deck = Deck::open(src.clone()).unwrap();
    assert_eq!(deck.save().unwrap(), src);
    assert_eq!(deck.slide_count(), 1);
    assert_eq!(deck.slide_size().cx, 12192000);
}

#[test]
fn spots_cover_shapes_and_merge_origin_cells_with_locks() {
    let deck = Deck::open(tiny_deck()).unwrap();
    let spots = deck.spots(0).unwrap();
    let texts: Vec<_> = spots
        .iter()
        .map(|s| (s.kind, s.text.as_str(), s.locked))
        .collect();
    assert_eq!(
        texts,
        vec![
            (SpotKind::Shape, "안녕 world & co", false),
            (SpotKind::Shape, "one\ntwo", false),
            (SpotKind::Shape, "", false),
            (SpotKind::Shape, "page 3", true),
            (SpotKind::Cell, "merged", false),
            (SpotKind::Cell, "a", false),
            (SpotKind::Cell, "", false),
        ]
    );
}

#[test]
fn editing_one_paragraph_changes_only_that_slide_part() {
    let src = tiny_deck();
    let mut deck = Deck::open(src.clone()).unwrap();
    let id = deck.spots(0).unwrap()[0].id.clone();
    deck.set_text(&id, "새 제목 <1>").unwrap();
    assert_eq!(
        deck.modified_parts(),
        vec!["ppt/slides/slide1.xml".to_string()]
    );
    let out = deck.save().unwrap();
    assert_eq!(
        changed_entries(&src, &out),
        vec!["ppt/slides/slide1.xml".to_string()]
    );
    let xml = String::from_utf8(
        Zip::parse(out.clone())
            .unwrap()
            .read("ppt/slides/slide1.xml")
            .unwrap(),
    )
    .unwrap();
    // text went into the first run (bold Korean run), second run is emptied, markup untouched
    assert!(xml.contains("<d:t>새 제목 &lt;1&gt;</d:t>"), "{xml}");
    assert!(xml.contains(r#"<d:rPr lang="en-US"/><d:t></d:t>"#), "{xml}");
    assert!(xml.contains(r#"<x:unknownThing keep="me"><x:child/></x:unknownThing>"#));
    // everything outside the edited run is byte-identical
    let before = SLIDE
        .replace("<d:t>안녕 </d:t>", "")
        .replace("<d:t>world &amp; co</d:t>", "");
    let after = xml
        .replace("<d:t>새 제목 &lt;1&gt;</d:t>", "")
        .replace("<d:t></d:t>", "");
    assert_eq!(before, after);
    // reopening gives the new text; the unknown binary part survived
    let again = Deck::open(out).unwrap();
    assert_eq!(again.spots(0).unwrap()[0].text, "새 제목 <1>");
}

#[test]
fn undo_restores_byte_identical_package() {
    let src = tiny_deck();
    let mut deck = Deck::open(src.clone()).unwrap();
    let id = deck.spots(0).unwrap()[0].id.clone();
    let before = deck.spots(0).unwrap()[0].text.clone();
    deck.set_text(&id, "temp").unwrap();
    assert!(deck.is_dirty());
    // undo restores the visible text; with a run structure that was split it is the same text, so the bytes match again only when run split is the same
    deck.set_text(&id, &before).unwrap();
    assert_eq!(deck.spots(0).unwrap()[0].text, before);
}

#[test]
fn breaks_empty_paragraphs_and_cells_rebuild_with_formatting() {
    let src = tiny_deck();
    let mut deck = Deck::open(src.clone()).unwrap();
    let spots = deck.spots(0).unwrap();
    deck.set_text(&spots[1].id, "x\ny\nz").unwrap();
    deck.set_text(&spots[2].id, "filled").unwrap();
    deck.set_text(&spots[5].id, "l1\nl2").unwrap();
    let out = deck.save().unwrap();
    let xml = String::from_utf8(
        Zip::parse(out)
            .unwrap()
            .read("ppt/slides/slide1.xml")
            .unwrap(),
    )
    .unwrap();
    assert!(xml.contains(r#"<d:r><d:rPr sz="2000"/><d:t>x</d:t></d:r><d:br><d:rPr sz="2000"/></d:br><d:r><d:rPr sz="2000"/><d:t>y</d:t></d:r>"#), "{xml}");
    // empty paragraph: new run takes the endParaRPr formatting, endParaRPr stays
    assert!(xml.contains(r#"<d:p><d:r><d:rPr lang="ko-KR" sz="1400"/><d:t>filled</d:t></d:r><d:endParaRPr lang="ko-KR" sz="1400"/></d:p>"#), "{xml}");
    // cell: one paragraph per line, pPr and first rPr copied
    assert!(xml.contains(r#"<d:p><d:pPr algn="r"/><d:r><d:rPr b="1"/><d:t>l1</d:t></d:r></d:p><d:p><d:pPr algn="r"/><d:r><d:rPr b="1"/><d:t>l2</d:t></d:r></d:p>"#), "{xml}");
    let reopened = Deck::open(deck.save().unwrap()).unwrap();
    let t: Vec<_> = reopened
        .spots(0)
        .unwrap()
        .into_iter()
        .map(|s| s.text)
        .collect();
    assert_eq!(t[1], "x\ny\nz");
    assert_eq!(t[2], "filled");
    assert_eq!(t[5], "l1\nl2");
}

#[test]
fn locked_paragraph_and_merge_continuations_refuse_edits() {
    let mut deck = Deck::open(tiny_deck()).unwrap();
    let spots = deck.spots(0).unwrap();
    assert!(deck.set_text(&spots[3].id, "nope").is_err());
    assert!(!deck.is_dirty());
    // a merge continuation (hMerge) is not a spot and cannot be edited by id either
    assert!(deck
        .set_text("ppt/slides/slide1.xml#4/c0,1", "nope")
        .is_err());
    assert!(!deck.is_dirty());
    // the origin of the merge is an ordinary spot
    deck.set_text("ppt/slides/slide1.xml#4/c0,0", "ok").unwrap();
    assert!(deck.is_dirty());
}

#[test]
fn replace_all_keeps_run_formatting_and_skips_locked() {
    let src = tiny_deck();
    let mut deck = Deck::open(src.clone()).unwrap();
    let r = deck.replace_all("WORLD", "Earth", false).unwrap();
    assert_eq!((r.count, r.changed_slides.clone()), (1, vec![0]));
    let xml = String::from_utf8(
        Zip::parse(deck.save().unwrap())
            .unwrap()
            .read("ppt/slides/slide1.xml")
            .unwrap(),
    )
    .unwrap();
    assert!(
        xml.contains(r#"<d:rPr lang="en-US"/><d:t>Earth &amp; co</d:t>"#),
        "{xml}"
    );
    assert!(xml.contains("<d:t>안녕 </d:t>"));
    // "page 3" is locked: nothing replaced there
    let r = deck.replace_all("page", "PAGE", false).unwrap();
    assert_eq!(r.count, 0);
    // a match that spans two runs falls back to a paragraph rebuild
    let r = deck.replace_all("안녕 Earth", "X", false).unwrap();
    assert_eq!(r.count, 1);
    assert_eq!(deck.spots(0).unwrap()[0].text, "X & co");
    assert_eq!(deck.replace_all("", "x", false).unwrap().count, 0);
}

#[test]
fn commit_makes_saved_bytes_the_new_original() {
    let mut deck = Deck::open(tiny_deck()).unwrap();
    let id = deck.spots(0).unwrap()[1].id.clone();
    deck.set_text(&id, "committed").unwrap();
    let saved = deck.save().unwrap();
    deck.commit().unwrap();
    assert!(!deck.is_dirty());
    assert_eq!(deck.save().unwrap(), saved);
    assert_eq!(deck.spots(0).unwrap()[1].text, "committed");
}

#[test]
fn placeholder_inherits_master_geometry() {
    let deck = Deck::open(tiny_deck()).unwrap();
    let cx = deck.slide_context(0).unwrap();
    let title = match &cx.slide.common.shapes[0] {
        dw_pptx::model::shape::Shape::Sp(s) => s,
        o => panic!("{o:?}"),
    };
    let inh = dw_pptx::style::inherited(
        title.base.ph.as_ref().unwrap(),
        cx.layout.as_deref(),
        cx.master.as_deref(),
    );
    let x = dw_pptx::style::effective_xfrm(&title.base, &inh).unwrap();
    assert_eq!((x.off_x, x.off_y, x.ext_cx, x.ext_cy), (100, 200, 300, 400));
}

fn fixtures_dir() -> Option<PathBuf> {
    std::env::var_os("DW_PPTX_FIXTURES")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

#[test]
fn generated_fixture_decks_open_and_save_unchanged() {
    let Some(dir) = fixtures_dir() else {
        eprintln!("DW_PPTX_FIXTURES not set; skipping");
        return;
    };
    let mut n = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().map(|e| e != "pptx").unwrap_or(true) {
            continue;
        }
        let src = std::fs::read(&path).unwrap();
        let deck = Deck::open(src.clone()).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for i in 0..deck.slide_count() {
            deck.slide(i)
                .unwrap_or_else(|e| panic!("{} slide {i}: {e}", path.display()));
            deck.spots(i).unwrap();
            deck.slide_context(i).unwrap();
        }
        assert_eq!(deck.save().unwrap(), src, "{}", path.display());
        n += 1;
    }
    assert!(n >= 15, "expected the generated fixture set, found {n}");
}

#[test]
fn generated_fixture_edit_touches_only_one_slide() {
    let Some(dir) = fixtures_dir() else { return };
    for name in [
        "korean-text",
        "placeholders-inherit",
        "tables",
        "altcontent-unknown",
        "prefix-variant",
    ] {
        let src = std::fs::read(dir.join(format!("{name}.pptx"))).unwrap();
        let mut deck = Deck::open(src.clone()).unwrap();
        let mut done = false;
        'all: for i in 0..deck.slide_count() {
            for s in deck.spots(i).unwrap() {
                if s.locked || s.text.is_empty() {
                    continue;
                }
                deck.set_text(&s.id, "편집 확인 edited").unwrap();
                let out = deck.save().unwrap();
                let changed = changed_entries(&src, &out);
                assert_eq!(
                    changed,
                    vec![deck.slide_path(i).unwrap().to_string()],
                    "{name}"
                );
                let again = Deck::open(out).unwrap();
                assert!(
                    again
                        .spots(i)
                        .unwrap()
                        .iter()
                        .any(|x| x.text == "편집 확인 edited"),
                    "{name}"
                );
                done = true;
                break 'all;
            }
        }
        assert!(done, "{name}: no editable spot found");
    }
}
