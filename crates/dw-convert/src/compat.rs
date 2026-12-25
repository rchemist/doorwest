//! Small rules rhwp keeps to itself (crate-private there), restated here.

use rhwp::model::bin_data::{BinData, BinDataContent, BinDataType};
use rhwp::model::document::{DocInfo, Document};
use rhwp::model::image::{ImageAttr, Picture};
use rhwp::model::shape::{CommonObjAttr, ShapeComponentAttr};

/// HWPUNIT value of a stored paragraph margin or spacing. The stored value is doubled;
/// an odd one counts in characters of the first style (rhwp
/// `renderer::style_resolver::paragraph_margin_hwpunit`).
pub(crate) fn paragraph_margin_hwpunit(stored: i32, doc_info: &DocInfo) -> f64 {
    if stored % 2 == 0 {
        return f64::from(stored / 2);
    }
    let size = doc_info
        .styles
        .first()
        .and_then(|style| doc_info.char_shapes.get(usize::from(style.char_shape_id)))
        .map(|shape| shape.base_size)
        .filter(|&size| size > 0)
        .unwrap_or(1000);
    f64::from((stored - 1) / 2) * f64::from(size) / 200.0
}

/// Position of BinData `id`: the 1-based record index, then the storage id (rhwp
/// `model::bin_data::content_index`).
pub(crate) fn content_index(contents: &[BinDataContent], id: u16) -> Option<usize> {
    let index = usize::from(id.checked_sub(1)?);
    if index < contents.len() {
        Some(index)
    } else {
        contents.iter().position(|c| c.id == id)
    }
}

/// Adds embedded picture bytes and returns the id pictures refer to.
pub(crate) fn add_picture_data(document: &mut Document, bytes: Vec<u8>, extension: &str) -> u16 {
    let position = document.bin_data_content.len() as u16 + 1;
    document.bin_data_content.push(BinDataContent {
        id: position,
        data: bytes.into(),
        extension: extension.to_string(),
    });
    document.doc_info.bin_data_list.push(BinData {
        // Embedded, stored by default compression, successfully read.
        attr: 0x0101,
        data_type: BinDataType::Embedding,
        storage_id: position,
        extension: Some(extension.to_string()),
        ..Default::default()
    });
    position
}

/// An embedded picture shown at `common`'s size; crop and image size use pixels × 75.
pub(crate) fn picture(common: CommonObjAttr, bin_data_id: u16, pixels: (u32, u32)) -> Picture {
    let (width, height) = (common.width, common.height);
    let full = (
        pixels.0.saturating_mul(75).min(i32::MAX as u32),
        pixels.1.saturating_mul(75).min(i32::MAX as u32),
    );
    let mut picture = Picture {
        common,
        shape_attr: component(width, height),
        border_x: [0, 0, width as i32, 0],
        border_y: [width as i32, height as i32, 0, height as i32],
        img_dim: full,
        image_attr: ImageAttr {
            bin_data_id,
            ..Default::default()
        },
        ..Default::default()
    };
    picture.crop.right = full.0 as i32;
    picture.crop.bottom = full.1 as i32;
    picture
}

/// Shape component of an object that is not transformed.
pub(crate) fn component(width: u32, height: u32) -> ShapeComponentAttr {
    ShapeComponentAttr {
        original_width: width,
        original_height: height,
        current_width: width,
        current_height: height,
        local_file_version: 1,
        render_sx: 1.0,
        render_sy: 1.0,
        ..Default::default()
    }
}

/// Pixel size of a PNG, JPEG, GIF or BMP image.
pub(crate) fn image_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| {
        data.get(i..i + 2)
            .map(|b| u32::from(u16::from_be_bytes([b[0], b[1]])))
    };
    let le16 = |i: usize| {
        data.get(i..i + 2)
            .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let word = |i: usize| data.get(i..i + 4).map(|b| [b[0], b[1], b[2], b[3]]);
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((u32::from_be_bytes(word(16)?), u32::from_be_bytes(word(20)?)));
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let mut i = 2;
        while i + 9 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = data[i + 1];
            if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
                return Some((be16(i + 7)?, be16(i + 5)?));
            }
            i += 2 + be16(i + 2)? as usize;
        }
        return None;
    }
    if data.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if data.starts_with(b"BM") {
        let height = i32::from_le_bytes(word(22)?);
        return Some((u32::from_le_bytes(word(18)?), height.unsigned_abs()));
    }
    None
}

/// The part of an image (in pixels: x, y, width, height) that crop edges keep. `full`
/// is the size of the whole image in crop units; without it a unit is 1/75 pixel.
pub(crate) fn crop_window(
    edges: (i32, i32, i32, i32),
    full: Option<(u32, u32)>,
    width: f64,
    height: f64,
) -> (f64, f64, f64, f64) {
    let (left, top, right, bottom) = edges;
    let (sx, sy) = full
        .filter(|&(w, h)| w > 0 && h > 0)
        .map_or((75.0, 75.0), |(w, h)| {
            (f64::from(w) / width, f64::from(h) / height)
        });
    (
        f64::from(left) / sx,
        f64::from(top) / sy,
        f64::from(right - left) / sx,
        f64::from(bottom - top) / sy,
    )
}
