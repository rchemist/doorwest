//! Pictures, text boxes and basic shapes as DrawingML.

use super::para::Story;
use super::props::{color, emu};
use super::{escape, Part, Writer};
use rhwp::model::image::Picture;
use rhwp::model::shape::{
    Caption, CommonObjAttr, DrawingObjAttr, HorzAlign, HorzRelTo, ShapeObject, TextWrap, VertAlign,
    VertRelTo,
};
use rhwp::model::style::FillType;
use rhwp::model::table::VerticalAlign;

const PICTURE_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const SHAPE_URI: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

/// File extension and content type of image bytes, judged by their signature.
pub(crate) fn image_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpeg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF8") {
        Some(("gif", "image/gif"))
    } else if bytes.starts_with(b"BM") {
        Some(("bmp", "image/bmp"))
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        Some(("tiff", "image/tiff"))
    } else if bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
        || bytes.starts_with(&[0x01, 0x00, 0x09, 0x00])
    {
        Some(("wmf", "image/x-wmf"))
    } else if bytes.len() > 44 && bytes.starts_with(&[1, 0, 0, 0]) && &bytes[40..44] == b" EMF" {
        Some(("emf", "image/x-emf"))
    } else {
        None
    }
}

/// Size and transform of a drawing.
struct Frame {
    width: i64,
    height: i64,
    rotation: i64,
    flip_h: bool,
    flip_v: bool,
}

impl Frame {
    fn transform(&self) -> String {
        let mut attributes = String::new();
        if self.rotation != 0 {
            attributes.push_str(&format!(" rot=\"{}\"", self.rotation * 60_000));
        }
        if self.flip_h {
            attributes.push_str(" flipH=\"1\"");
        }
        if self.flip_v {
            attributes.push_str(" flipV=\"1\"");
        }
        format!(
            "<a:xfrm{attributes}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
            emu(self.width),
            emu(self.height)
        )
    }
}

impl Writer<'_> {
    /// `w:drawing` around a graphic, inline or anchored as the object is placed.
    fn frame_drawing(
        &mut self,
        common: &CommonObjAttr,
        offset: (i64, i64),
        frame: &Frame,
        uri: &str,
        graphic: &str,
    ) -> String {
        self.drawings += 1;
        let id = self.drawings;
        let extent = format!(
            "<wp:extent cx=\"{}\" cy=\"{}\"/>",
            emu(frame.width),
            emu(frame.height)
        );
        let properties = format!(
            "<wp:docPr id=\"{id}\" name=\"Object {id}\" descr=\"{}\"/>",
            escape(&common.description)
        );
        let graphic = format!(
            "<a:graphic><a:graphicData uri=\"{uri}\">{graphic}</a:graphicData></a:graphic>"
        );
        if common.treat_as_char {
            return format!(
                "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">{extent}{properties}{graphic}</wp:inline></w:drawing>"
            );
        }
        let horizontal_from = match common.horz_rel_to {
            HorzRelTo::Paper => "page",
            HorzRelTo::Page => "margin",
            HorzRelTo::Column | HorzRelTo::Para => "column",
        };
        let vertical_from = match common.vert_rel_to {
            VertRelTo::Paper => "page",
            VertRelTo::Page => "margin",
            VertRelTo::Para => "paragraph",
        };
        // Offsets are signed values stored in an unsigned field.
        let x = i64::from(common.horizontal_offset as i32) + offset.0;
        let y = i64::from(common.vertical_offset as i32) + offset.1;
        let horizontal = match common.horz_align {
            HorzAlign::Left => format!("<wp:posOffset>{}</wp:posOffset>", emu(x)),
            HorzAlign::Center => "<wp:align>center</wp:align>".into(),
            HorzAlign::Right => "<wp:align>right</wp:align>".into(),
            HorzAlign::Inside => "<wp:align>inside</wp:align>".into(),
            HorzAlign::Outside => "<wp:align>outside</wp:align>".into(),
        };
        let vertical = match common.vert_align {
            _ if vertical_from == "paragraph" => format!("<wp:posOffset>{}</wp:posOffset>", emu(y)),
            VertAlign::Top => format!("<wp:posOffset>{}</wp:posOffset>", emu(y)),
            VertAlign::Center => "<wp:align>center</wp:align>".into(),
            VertAlign::Bottom => "<wp:align>bottom</wp:align>".into(),
            VertAlign::Inside => "<wp:align>inside</wp:align>".into(),
            VertAlign::Outside => "<wp:align>outside</wp:align>".into(),
        };
        let (wrap, behind) = match common.text_wrap {
            TextWrap::Square | TextWrap::Tight | TextWrap::Through => {
                ("<wp:wrapSquare wrapText=\"bothSides\"/>", 0)
            }
            TextWrap::TopAndBottom => ("<wp:wrapTopAndBottom/>", 0),
            TextWrap::BehindText => ("<wp:wrapNone/>", 1),
            TextWrap::InFrontOfText => ("<wp:wrapNone/>", 0),
        };
        let margin = &common.margin;
        format!(
            "<w:drawing><wp:anchor distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" simplePos=\"0\" relativeHeight=\"{}\" behindDoc=\"{behind}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"{horizontal_from}\">{horizontal}</wp:positionH><wp:positionV relativeFrom=\"{vertical_from}\">{vertical}</wp:positionV>{extent}<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>{wrap}{properties}<wp:cNvGraphicFramePr/>{graphic}</wp:anchor></w:drawing>",
            emu(i64::from(margin.top.max(0))),
            emu(i64::from(margin.bottom.max(0))),
            emu(i64::from(margin.left.max(0))),
            emu(i64::from(margin.right.max(0))),
            common.z_order.clamp(0, 1_000_000) + 1,
        )
    }

    fn picture_size(picture: &Picture) -> (i64, i64) {
        let attr = &picture.shape_attr;
        let current = (
            i64::from(attr.current_width),
            i64::from(attr.current_height),
        );
        let common = (
            i64::from(picture.common.width),
            i64::from(picture.common.height),
        );
        let preferred = if attr.rotation_angle != 0 {
            current
        } else {
            common
        };
        if preferred.0 > 0 && preferred.1 > 0 {
            preferred
        } else if current.0 > 0 && current.1 > 0 {
            current
        } else {
            common
        }
    }

    fn picture_graphic(&mut self, picture: &Picture, frame: &Frame, part: &mut Part) -> String {
        let id = picture.image_attr.bin_data_id;
        let content = &self.doc.bin_data_content;
        let bytes = crate::compat::content_index(content, id).and_then(|index| {
            content[index]
                .data
                .load_limited(rhwp::model::bin_data::MAX_BIN_DATA_BYTES)
        });
        let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) else {
            if picture.image_attr.external_path.is_some() {
                self.report
                    .add("image.external", "linked picture file not embedded");
            } else {
                self.report.add("image.missing", "picture data not found");
            }
            return String::new();
        };
        let Some((extension, content_type)) = image_type(&bytes) else {
            self.report
                .add("image.format", "picture format that Word cannot show");
            return String::new();
        };
        let pixels = crate::compat::image_dimensions(&bytes);
        let relation = self.media(id, bytes, extension, content_type, part);
        if picture.image_attr.brightness != 0
            || picture.image_attr.contrast != 0
            || picture.image_attr.transparency != 0
        {
            self.report.add(
                "image.adjustment",
                "picture brightness, contrast or transparency",
            );
        }
        // The renderer owns the meaning of the stored crop edges.
        let mut crop = String::new();
        let c = &picture.crop;
        if c.right > c.left && c.bottom > c.top {
            if let Some((w, h)) = pixels {
                let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
                let reference =
                    (picture.img_dim.0 > 0 && picture.img_dim.1 > 0).then_some(picture.img_dim);
                let (x, y, cw, ch) =
                    crate::compat::crop_window((c.left, c.top, c.right, c.bottom), reference, w, h);
                let part_of = |value: f64| (value * 100_000.0).round().clamp(0.0, 99_000.0) as i64;
                let (left, top) = (part_of(x / w), part_of(y / h));
                let (right, bottom) = (part_of((w - x - cw) / w), part_of((h - y - ch) / h));
                if left + top + right + bottom > 200 {
                    crop = format!(
                        "<a:srcRect l=\"{left}\" t=\"{top}\" r=\"{right}\" b=\"{bottom}\"/>"
                    );
                }
            }
        }
        format!(
            "<pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"image.{extension}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{relation}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>",
            frame.transform()
        )
    }

    pub(super) fn picture(&mut self, picture: &Picture, part: &mut Part) -> String {
        let (width, height) = Self::picture_size(picture);
        let frame = Frame {
            width,
            height,
            rotation: i64::from(picture.shape_attr.rotation_angle),
            flip_h: picture.shape_attr.horz_flip,
            flip_v: picture.shape_attr.vert_flip,
        };
        let graphic = self.picture_graphic(picture, &frame, part);
        if graphic.is_empty() {
            return String::new();
        }
        self.frame_drawing(&picture.common, (0, 0), &frame, PICTURE_URI, &graphic)
    }

    /// Caption paragraphs of a floating or inline object.
    pub(super) fn caption(&mut self, caption: Option<&Caption>, part: &mut Part) -> Option<String> {
        let caption = caption?;
        let text = self.story(&caption.paragraphs, Story::Cell, part, None);
        (!text.is_empty()).then_some(text)
    }

    pub(super) fn shape(&mut self, object: &ShapeObject, part: &mut Part) -> String {
        let common = object.common().clone();
        self.shape_at(object, &common, (0, 0), false, part)
    }

    fn shape_at(
        &mut self,
        object: &ShapeObject,
        common: &CommonObjAttr,
        offset: (i64, i64),
        child: bool,
        part: &mut Part,
    ) -> String {
        let (drawing, geometry) = match object {
            ShapeObject::Line(s) => (&s.drawing, "line"),
            ShapeObject::Rectangle(s) => (
                &s.drawing,
                if s.round_rate > 0 {
                    "roundRect"
                } else {
                    "rect"
                },
            ),
            ShapeObject::Ellipse(s) => (&s.drawing, "ellipse"),
            ShapeObject::Arc(s) => (&s.drawing, ""),
            ShapeObject::Polygon(s) => (&s.drawing, ""),
            ShapeObject::Curve(s) => (&s.drawing, ""),
            ShapeObject::Group(group) => {
                self.report
                    .add("shape.group", "grouped objects placed one by one");
                let mut out = String::new();
                for item in &group.children {
                    let attr = match item {
                        ShapeObject::Group(g) => &g.shape_attr,
                        ShapeObject::Picture(p) => &p.shape_attr,
                        ShapeObject::Line(s) => &s.drawing.shape_attr,
                        ShapeObject::Rectangle(s) => &s.drawing.shape_attr,
                        ShapeObject::Ellipse(s) => &s.drawing.shape_attr,
                        ShapeObject::Arc(s) => &s.drawing.shape_attr,
                        ShapeObject::Polygon(s) => &s.drawing.shape_attr,
                        ShapeObject::Curve(s) => &s.drawing.shape_attr,
                        ShapeObject::Chart(s) => &s.drawing.shape_attr,
                        ShapeObject::Ole(s) => &s.drawing.shape_attr,
                    };
                    let mut placed = common.clone();
                    placed.width = attr.current_width;
                    placed.height = attr.current_height;
                    let offset = (
                        offset.0 + i64::from(attr.offset_x),
                        offset.1 + i64::from(attr.offset_y),
                    );
                    let captioned = match item {
                        ShapeObject::Picture(p) => p.caption.is_some(),
                        other => other.drawing().is_some_and(|d| d.caption.is_some()),
                    };
                    if captioned {
                        self.report
                            .add("caption.group", "caption of an object inside a group");
                    }
                    out.push_str(&self.shape_at(item, &placed, offset, true, part));
                }
                return out;
            }
            ShapeObject::Picture(picture) => {
                let mut placed = picture.as_ref().clone();
                if child {
                    placed.common = common.clone();
                }
                return self.picture(&placed, part);
            }
            ShapeObject::Chart(_) => {
                self.report.add("object.chart", "chart not carried over");
                return String::new();
            }
            ShapeObject::Ole(_) => {
                self.report
                    .add("object.ole", "embedded OLE object not carried over");
                return String::new();
            }
        };
        let geometry = if geometry.is_empty() {
            self.report.add(
                "shape.freeform",
                "arc, polygon or curve drawn as its bounding box",
            );
            if drawing.text_box.is_none() {
                return String::new();
            }
            "rect"
        } else {
            geometry
        };
        let frame = Frame {
            width: i64::from(common.width.max(1)),
            height: i64::from(common.height.max(1)),
            rotation: i64::from(drawing.shape_attr.rotation_angle),
            flip_h: drawing.shape_attr.horz_flip,
            flip_v: drawing.shape_attr.vert_flip,
        };
        self.word_shape(common, offset, &frame, drawing, geometry, part)
    }

    fn word_shape(
        &mut self,
        common: &CommonObjAttr,
        offset: (i64, i64),
        frame: &Frame,
        drawing: &DrawingObjAttr,
        geometry: &str,
        part: &mut Part,
    ) -> String {
        let fill = match drawing.fill.fill_type {
            FillType::Solid => drawing
                .fill
                .solid
                .as_ref()
                .and_then(|solid| color(solid.background_color)),
            FillType::Gradient => {
                self.report
                    .add("fill.gradient", "gradient kept as its first color");
                drawing
                    .fill
                    .gradient
                    .as_ref()
                    .and_then(|g| g.colors.first().copied())
                    .and_then(color)
            }
            FillType::Image => {
                self.report
                    .add("fill.image", "background image of a box not carried over");
                None
            }
            FillType::None => None,
        };
        let fill = match fill {
            Some(value) if geometry != "line" => {
                format!("<a:solidFill><a:srgbClr val=\"{value}\"/></a:solidFill>")
            }
            _ => "<a:noFill/>".into(),
        };
        let line = &drawing.border_line;
        let outline = if line.width > 0 {
            format!(
                "<a:ln w=\"{}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln>",
                emu(i64::from(line.width)),
                color(line.color).unwrap_or_else(|| "000000".into())
            )
        } else {
            "<a:ln><a:noFill/></a:ln>".into()
        };
        let mut text = String::new();
        let mut body = String::from("<wps:bodyPr/>");
        if let Some(text_box) = &drawing.text_box {
            // Word does not allow a text box inside a text box.
            if self.in_text_box {
                self.report.add(
                    "textBox.nested",
                    "text box inside a text box written as text",
                );
            }
            let was = self.in_text_box;
            self.in_text_box = true;
            let content = self.story(&text_box.paragraphs, Story::TextBox, part, None);
            self.in_text_box = was;
            text = format!("<wps:txbx><w:txbxContent>{content}</w:txbxContent></wps:txbx>");
            let anchor = match text_box.vertical_align {
                VerticalAlign::Top => "t",
                VerticalAlign::Center => "ctr",
                VerticalAlign::Bottom => "b",
            };
            body = format!(
                "<wps:bodyPr lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" anchor=\"{anchor}\"/>",
                emu(i64::from(text_box.margin_left)),
                emu(i64::from(text_box.margin_top)),
                emu(i64::from(text_box.margin_right)),
                emu(i64::from(text_box.margin_bottom))
            );
        }
        let graphic = format!(
            "<wps:wsp><wps:cNvSpPr/><wps:spPr>{}<a:prstGeom prst=\"{geometry}\"><a:avLst/></a:prstGeom>{fill}{outline}</wps:spPr>{text}{body}</wps:wsp>",
            frame.transform()
        );
        self.frame_drawing(common, offset, frame, SHAPE_URI, &graphic)
    }
}
