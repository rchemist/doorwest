//! `cargo run --release --example dump_text -- <input>`: every text of an HWP, HWPX or
//! DOCX file as rhwp's model holds it, one paragraph a line, then object counts. Used to
//! compare a conversion with its source.

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::ShapeObject;

#[derive(Default)]
struct Counts {
    tables: usize,
    pictures: usize,
    equations: usize,
}

fn shape(object: &ShapeObject, counts: &mut Counts) {
    if let ShapeObject::Group(group) = object {
        group.children.iter().for_each(|child| shape(child, counts));
    }
    if matches!(object, ShapeObject::Picture(_)) {
        counts.pictures += 1;
    }
    if let Some(drawing) = object.drawing() {
        if let Some(text_box) = &drawing.text_box {
            walk(&text_box.paragraphs, counts);
        }
        if let Some(caption) = &drawing.caption {
            walk(&caption.paragraphs, counts);
        }
    }
}

fn walk(paragraphs: &[Paragraph], counts: &mut Counts) {
    for paragraph in paragraphs {
        println!("{}", paragraph.text);
        for control in &paragraph.controls {
            match control {
                Control::Table(table) => {
                    counts.tables += 1;
                    table.cells.iter().for_each(|c| walk(&c.paragraphs, counts));
                    if let Some(caption) = &table.caption {
                        walk(&caption.paragraphs, counts);
                    }
                }
                Control::Picture(picture) => {
                    counts.pictures += 1;
                    if let Some(caption) = &picture.caption {
                        walk(&caption.paragraphs, counts);
                    }
                }
                Control::Shape(object) => shape(object, counts),
                Control::Equation(_) => counts.equations += 1,
                Control::Header(header) => walk(&header.paragraphs, counts),
                Control::Footer(footer) => walk(&footer.paragraphs, counts),
                Control::Footnote(note) => walk(&note.paragraphs, counts),
                Control::Endnote(note) => walk(&note.paragraphs, counts),
                _ => {}
            }
        }
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: dump_text <input>");
    let data = std::fs::read(path).expect("cannot read the input");
    let document = if dw_convert::is_docx(&data) {
        dw_convert::import_docx(&data).expect("cannot import").0
    } else {
        rhwp::parser::parse_document(&data).expect("cannot parse")
    };
    let mut counts = Counts::default();
    for section in &document.sections {
        walk(&section.paragraphs, &mut counts);
    }
    println!(
        "\u{1}tables={} pictures={} equations={}",
        counts.tables, counts.pictures, counts.equations
    );
}
