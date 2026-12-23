//! Model checks on the generated synthetic decks (`DW_PPTX_FIXTURES=<dir>`; skipped when unset).
use std::collections::BTreeSet;
use std::path::PathBuf;

use dw_pptx::color::{ColorContext, Rgba};
use dw_pptx::deck::Deck;
use dw_pptx::model::deck::Background;
use dw_pptx::model::fill::{BlipMode, Fill};
use dw_pptx::model::shape::*;
use dw_pptx::model::theme::ThemeSlot;

fn open(name: &str) -> Option<Deck> {
    let dir = PathBuf::from(std::env::var_os("DW_PPTX_FIXTURES")?);
    Some(Deck::open(std::fs::read(dir.join(format!("{name}.pptx"))).unwrap()).unwrap())
}

fn flat<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
    for s in shapes {
        out.push(s);
        if let Shape::Group(g) = s {
            flat(&g.children, out);
        }
    }
}

#[test]
fn preset_grid_has_every_preset_name() {
    let Some(d) = open("shapes-grid") else { return };
    let s = d.slide(0).unwrap();
    let mut all = vec![];
    flat(&s.common.shapes, &mut all);
    let names: BTreeSet<_> = all
        .iter()
        .filter_map(|s| match s {
            Shape::Sp(sp) => match &sp.base.props.geometry {
                Some(Geometry::Preset { name, .. }) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(names.len() >= 187, "{}", names.len());
}

#[test]
fn custom_geometry_and_connectors() {
    let Some(d) = open("custgeom-connectors") else {
        return;
    };
    let s = d.slide(0).unwrap();
    let custom = s.common.shapes.iter().filter(|s| matches!(s, Shape::Sp(sp) if matches!(sp.base.props.geometry, Some(Geometry::Custom(ref c)) if c.paths.iter().any(|p| !p.cmds.is_empty())))).count();
    let cxn = s
        .common
        .shapes
        .iter()
        .filter(|s| matches!(s, Shape::Cxn(_)))
        .count();
    assert!(custom >= 3 && cxn >= 2, "{custom} {cxn}");
}

#[test]
fn group_transforms_and_pictures_resolve() {
    let Some(d) = open("group-rotate-flip") else {
        return;
    };
    let s = d.slide(1).unwrap();
    let g = s
        .common
        .shapes
        .iter()
        .find_map(|s| {
            if let Shape::Group(g) = s {
                Some(g)
            } else {
                None
            }
        })
        .unwrap();
    let x = g.base.props.xfrm.unwrap();
    assert_eq!((x.ch_ext_cx, x.ch_ext_cy), (2000, 1200));
    assert!(!g.children.is_empty());
    let d = open("images-crop").unwrap();
    let s = d.slide(0).unwrap();
    for sh in &s.common.shapes {
        if let Shape::Pic(p) = sh {
            let part = p
                .blip
                .as_ref()
                .and_then(|b| b.part.clone())
                .expect("blip target");
            assert!(d
                .media(&part)
                .unwrap()
                .starts_with(&[0x89, b'P', b'N', b'G']));
        }
    }
}

#[test]
fn tables_charts_and_table_styles() {
    let Some(d) = open("tables") else { return };
    let mut merged = false;
    for i in 0..d.slide_count() {
        for sh in &d.slide(i).unwrap().common.shapes {
            if let Shape::Frame(f) = sh {
                if let FrameContent::Table(t) = &f.content {
                    merged |= t
                        .rows
                        .iter()
                        .flat_map(|r| &r.cells)
                        .any(|c| c.grid_span > 1 || c.row_span > 1 || c.h_merge || c.v_merge);
                }
            }
        }
    }
    assert!(merged);
    assert!(d
        .table_styles()
        .iter()
        .any(|s| s.id == "{D3A1B2C4-0000-4000-8000-00D00E57E571}"));
    let c = open("charts").unwrap();
    let mut n = 0;
    for i in 0..c.slide_count() {
        for sh in &c.slide(i).unwrap().common.shapes {
            if let Shape::Frame(f) = sh {
                if let FrameContent::Chart { part: Some(p), .. } = &f.content {
                    assert!(c.part(p).is_ok());
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, 8);
}

#[test]
fn placeholders_inherit_geometry_from_layout_or_master() {
    let Some(d) = open("placeholders-inherit") else {
        return;
    };
    let mut checked = 0;
    for i in 0..d.slide_count() {
        let cx = d.slide_context(i).unwrap();
        for sh in &cx.slide.common.shapes {
            let Some(b) = sh.base() else { continue };
            let Some(ph) = &b.ph else { continue };
            if b.props.xfrm.is_none() {
                let inh = dw_pptx::style::inherited(ph, cx.layout.as_deref(), cx.master.as_deref());
                let x = dw_pptx::style::effective_xfrm(b, &inh)
                    .unwrap_or_else(|| panic!("slide {i} {} has no inherited xfrm", b.name));
                assert!(x.ext_cx > 0 && x.ext_cy > 0);
                checked += 1;
            }
        }
    }
    assert!(checked >= 3, "{checked}");
}

#[test]
fn backgrounds_and_theme_colors() {
    let Some(d) = open("fills-bg") else { return };
    assert!(matches!(
        d.slide(0).unwrap().common.background,
        Some(Background::Fill(Fill::Gradient { .. }))
    ));
    match &d.slide(1).unwrap().common.background {
        Some(Background::Fill(Fill::Blip(b))) => assert!(matches!(b.mode, BlipMode::Tile(_))),
        o => panic!("{o:?}"),
    }
    let d = open("theme-colors").unwrap();
    let cx = d.slide_context(0).unwrap();
    let map = &cx.master.as_ref().unwrap().color_map;
    let ctx = ColorContext {
        theme: &cx.theme,
        map,
        ph_color: None,
    };
    let accent1 = cx.theme.colors.get(ThemeSlot::Accent1);
    let mut plain = 0;
    let mut varied = BTreeSet::new();
    for sh in &cx.slide.common.shapes {
        if let Shape::Sp(sp) = sh {
            if let Some(Fill::Solid(c)) = &sp.base.props.fill {
                let r = c.resolve(&ctx);
                if sp.base.name.starts_with("accent1") {
                    varied.insert((r.r, r.g, r.b));
                    if c.transforms.is_empty() {
                        assert_eq!(r, Rgba::rgb(accent1.0, accent1.1, accent1.2));
                        plain += 1;
                    }
                }
            }
        }
    }
    assert!(plain >= 1 && varied.len() >= 5, "{plain} {}", varied.len());
}

#[test]
fn unknown_content_is_kept_and_text_found() {
    let Some(d) = open("altcontent-unknown") else {
        return;
    };
    let s = d.slide(0).unwrap();
    assert!(s
        .common
        .shapes
        .iter()
        .any(|s| matches!(s, Shape::Unknown { .. })));
    assert!(d.spots(0).unwrap().iter().any(|s| !s.text.is_empty()));
}
