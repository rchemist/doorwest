//! `Deck`: an opened presentation package. Parsing is lazy (a slide is read the first time it
//! is asked for); edits live in `modified` and the original package stays untouched until `save`.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::err;
use crate::error::{Error, Result};
use crate::model::deck::{Layout, Master, Presentation, Slide, SlideSize};
use crate::model::parse::{self, Ctx};
use crate::model::table::TableStyle;
use crate::model::theme::Theme;
use crate::opc::{self, ContentTypes, Rels};
use crate::pkg::Zip;
use crate::xml;

#[derive(Default)]
struct Cache {
    slides: BTreeMap<usize, Rc<Slide>>,
    layouts: BTreeMap<String, Rc<Layout>>,
    masters: BTreeMap<String, Rc<Master>>,
    themes: BTreeMap<String, Rc<Theme>>,
    table_styles: Option<Rc<Vec<TableStyle>>>,
}

pub struct Deck {
    pub(crate) zip: Zip,
    /// Parts whose bytes differ from the package (decompressed, current).
    pub(crate) modified: BTreeMap<String, Vec<u8>>,
    pres_path: String,
    pres: Presentation,
    pub content_types: ContentTypes,
    cache: RefCell<Cache>,
}

/// Everything needed to draw or lay out one slide.
pub struct SlideContext {
    pub index: usize,
    pub slide: Rc<Slide>,
    pub layout: Option<Rc<Layout>>,
    pub master: Option<Rc<Master>>,
    pub theme: Rc<Theme>,
}

impl Deck {
    pub fn open(bytes: Vec<u8>) -> Result<Deck> {
        let zip = Zip::parse(bytes)?;
        let content_types = match zip.read("[Content_Types].xml") {
            Ok(b) => ContentTypes::parse(&b)?,
            Err(_) => return err!("pptx: [Content_Types].xml is missing"),
        };
        let root_rels = zip
            .read("_rels/.rels")
            .ok()
            .map(|b| Rels::parse(&b))
            .transpose()?
            .unwrap_or_default();
        let pres_path = root_rels
            .first_of("officeDocument")
            .map(|r| opc::resolve("", &r.target))
            .filter(|p| zip.contains(p))
            .unwrap_or_else(|| "ppt/presentation.xml".to_string());
        if !zip.contains(&pres_path) {
            return err!("pptx: no presentation part");
        }
        let mut deck = Deck {
            zip,
            modified: BTreeMap::new(),
            pres_path,
            pres: Presentation::default(),
            content_types,
            cache: RefCell::new(Cache::default()),
        };
        deck.load_presentation()?;
        Ok(deck)
    }

    fn load_presentation(&mut self) -> Result<()> {
        let bytes = self.part(&self.pres_path)?;
        let doc = xml::parse(&bytes)?;
        let rels = self.rels(&self.pres_path);
        let cx = Ctx {
            part: &self.pres_path,
            rels: &rels,
        };
        self.pres = parse::presentation(&doc.root, &cx);
        Ok(())
    }

    /// Current (edited or original) decompressed bytes of a part.
    pub fn part(&self, name: &str) -> Result<Vec<u8>> {
        match self.modified.get(name) {
            Some(b) => Ok(b.clone()),
            None => self.zip.read(name),
        }
    }

    /// Relationships of `part`; empty when it has none.
    pub fn rels(&self, part: &str) -> Rels {
        self.part(&opc::rels_name(part))
            .ok()
            .and_then(|b| Rels::parse(&b).ok())
            .unwrap_or_default()
    }

    pub fn presentation(&self) -> &Presentation {
        &self.pres
    }

    pub fn slide_count(&self) -> usize {
        self.pres.slide_paths.len()
    }

    pub fn slide_size(&self) -> SlideSize {
        self.pres.slide_size
    }

    pub fn slide_path(&self, i: usize) -> Option<&str> {
        self.pres.slide_paths.get(i).map(|s| s.as_str())
    }

    pub fn slide_index(&self, path: &str) -> Option<usize> {
        self.pres.slide_paths.iter().position(|p| p == path)
    }

    pub fn slide(&self, i: usize) -> Result<Rc<Slide>> {
        if let Some(s) = self.cache.borrow().slides.get(&i) {
            return Ok(s.clone());
        }
        let path = self
            .slide_path(i)
            .ok_or_else(|| Error::new(format!("pptx: no slide {i}")))?
            .to_string();
        let s = Rc::new(self.parse_part(&path, parse::slide)?);
        self.cache.borrow_mut().slides.insert(i, s.clone());
        Ok(s)
    }

    /// Number of chart frames on slide `i` (groups included). The webview loads the chart wasm only when this is > 0.
    pub fn slide_chart_count(&self, i: usize) -> Result<usize> {
        use crate::model::shape::{FrameContent, Shape};
        fn count(shapes: &[Shape]) -> usize {
            shapes
                .iter()
                .map(|s| match s {
                    Shape::Frame(f) => matches!(f.content, FrameContent::Chart { .. }) as usize,
                    Shape::Group(g) => count(&g.children),
                    _ => 0,
                })
                .sum()
        }
        Ok(count(&self.slide(i)?.common.shapes))
    }

    pub fn layout(&self, path: &str) -> Result<Rc<Layout>> {
        if let Some(s) = self.cache.borrow().layouts.get(path) {
            return Ok(s.clone());
        }
        let s = Rc::new(self.parse_part(path, parse::layout)?);
        self.cache
            .borrow_mut()
            .layouts
            .insert(path.to_string(), s.clone());
        Ok(s)
    }

    pub fn master(&self, path: &str) -> Result<Rc<Master>> {
        if let Some(s) = self.cache.borrow().masters.get(path) {
            return Ok(s.clone());
        }
        let s = Rc::new(self.parse_part(path, parse::master)?);
        self.cache
            .borrow_mut()
            .masters
            .insert(path.to_string(), s.clone());
        Ok(s)
    }

    pub fn theme(&self, path: &str) -> Result<Rc<Theme>> {
        if let Some(s) = self.cache.borrow().themes.get(path) {
            return Ok(s.clone());
        }
        let bytes = self.part(path)?;
        let doc = xml::parse(&bytes)?;
        let rels = self.rels(path);
        let t = Rc::new(parse::theme(
            &doc.root,
            &Ctx {
                part: path,
                rels: &rels,
            },
        ));
        self.cache
            .borrow_mut()
            .themes
            .insert(path.to_string(), t.clone());
        Ok(t)
    }

    /// Styles defined in `ppt/tableStyles.xml` (empty when the part is missing).
    pub fn table_styles(&self) -> Rc<Vec<TableStyle>> {
        if let Some(t) = &self.cache.borrow().table_styles {
            return t.clone();
        }
        let list = self
            .pres_rel_target("tableStyles")
            .and_then(|p| {
                let b = self.part(&p).ok()?;
                let doc = xml::parse(&b).ok()?;
                let rels = self.rels(&p);
                Some(parse::table_styles(
                    &doc.root,
                    &Ctx {
                        part: &p,
                        rels: &rels,
                    },
                ))
            })
            .unwrap_or_default();
        let rc = Rc::new(list);
        self.cache.borrow_mut().table_styles = Some(rc.clone());
        rc
    }

    fn pres_rel_target(&self, kind: &str) -> Option<String> {
        let rels = self.rels(&self.pres_path);
        let r = rels.first_of(kind)?;
        Some(opc::resolve(&self.pres_path, &r.target))
    }

    /// Slide plus the layout, master and theme it inherits from.
    pub fn slide_context(&self, i: usize) -> Result<SlideContext> {
        let slide = self.slide(i)?;
        let layout = slide
            .layout_path
            .as_deref()
            .and_then(|p| self.layout(p).ok());
        let master_path = layout
            .as_ref()
            .and_then(|l| l.master_path.clone())
            .or_else(|| self.pres.master_paths.first().cloned());
        let master = master_path.as_deref().and_then(|p| self.master(p).ok());
        let theme = master
            .as_ref()
            .and_then(|m| m.theme_path.as_deref())
            .and_then(|p| self.theme(p).ok())
            .unwrap_or_else(|| Rc::new(Theme::office_default()));
        Ok(SlideContext {
            index: i,
            slide,
            layout,
            master,
            theme,
        })
    }

    /// Raw bytes of a media part (picture), decompressed.
    pub fn media(&self, path: &str) -> Result<Vec<u8>> {
        self.part(path)
    }

    fn parse_part<T>(&self, path: &str, f: impl Fn(&str, &xml::Elem, &Ctx) -> T) -> Result<T> {
        let bytes = self.part(path)?;
        let doc = xml::parse(&bytes)?;
        let rels = self.rels(path);
        Ok(f(
            path,
            &doc.root,
            &Ctx {
                part: path,
                rels: &rels,
            },
        ))
    }

    pub(crate) fn invalidate(&self, part: &str) {
        let mut c = self.cache.borrow_mut();
        c.slides.retain(|i, _| {
            self.pres
                .slide_paths
                .get(*i)
                .map(|p| p != part)
                .unwrap_or(false)
        });
        c.layouts.remove(part);
        c.masters.remove(part);
        c.themes.remove(part);
        if part.ends_with("tableStyles.xml") {
            c.table_styles = None;
        }
    }

    pub(crate) fn reset_after_commit(&mut self, bytes: Vec<u8>) -> Result<()> {
        self.zip = Zip::parse(bytes)?;
        self.modified.clear();
        *self.cache.borrow_mut() = Cache::default();
        self.load_presentation()
    }
}
