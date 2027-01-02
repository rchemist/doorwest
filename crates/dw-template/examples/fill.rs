//! 템플릿 하나를 채워 본다: `fill 틀.pptx 칸.json 값.json|blank 결과.pptx`
use std::{env, fs, process::exit};

fn main() {
    let a: Vec<String> = env::args().skip(1).collect();
    let [template, slots, values, out] = a.as_slice() else {
        eprintln!("fill <template> <slots.json> <values.json|blank|sample> <out>");
        exit(2);
    };
    let slots: Vec<dw_template::Slot> = serde_json::from_slice(&fs::read(slots).unwrap()).unwrap();
    let values = if values == "blank" {
        dw_template::blank(&slots)
    } else if values == "sample" {
        slots
            .iter()
            .filter_map(|s| Some((s.name.clone(), s.sample.clone()?)))
            .collect()
    } else {
        serde_json::from_slice(&fs::read(values).unwrap()).unwrap()
    };
    match dw_template::fill(&fs::read(template).unwrap(), &slots, &values) {
        Ok(bytes) => fs::write(out, bytes).unwrap(),
        Err(e) => {
            eprintln!("{e}");
            exit(1);
        }
    }
}
