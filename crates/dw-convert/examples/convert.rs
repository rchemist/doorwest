//! `cargo run --release --example convert -- <input> <output>`: DOCX input becomes HWPX,
//! HWP/HWPX input becomes DOCX. Prints the loss report as JSON.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: convert <input> <output>");
        return ExitCode::from(2);
    };
    let run = || -> Result<String, Box<dyn std::error::Error>> {
        let data = std::fs::read(input)?;
        let (bytes, report) = if dw_convert::is_docx(&data) {
            dw_convert::docx_to_hwpx(&data)?
        } else {
            let export = dw_convert::hwp_to_docx(&data)?;
            (export.bytes, export.report)
        };
        std::fs::write(output, bytes)?;
        Ok(report.to_json())
    };
    match run() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
