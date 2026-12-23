//! Windows 인쇄. HWP는 화면의 WebView2가 쪽 SVG를 인쇄·PDF로 내고, Office는 엔진이 뽑은 PDF를
//! Windows 인쇄 창(PrintDlg)에 넘겨 쪽마다 Windows.Data.Pdf로 그려 프린터에 보낸다.

use std::path::Path;
use std::sync::mpsc;

use tauri::WebviewWindow;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Environment6, ICoreWebView2_16, ICoreWebView2_7,
    COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER,
};
use webview2_com::PrintToPdfCompletedHandler;
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{
    DeleteDC, GetDeviceCaps, SetBrushOrgEx, SetStretchBltMode, StretchDIBits, BITMAPINFO,
    DEVMODEW, DIB_RGB_COLORS, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DMPAPER_A3, DMPAPER_A4,
    DMPAPER_A5, DMPAPER_B4, DMPAPER_B5, DMPAPER_LEGAL, DMPAPER_LETTER, DM_ORIENTATION,
    DM_PAPERSIZE, HALFTONE, HDC, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX,
    PHYSICALOFFSETY, PHYSICALWIDTH, SRCCOPY,
};
use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, PrintDlgW, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC, PD_RETURNDEFAULT,
    PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW,
};

use crate::store::StoreError;

const MM_PER_INCH: f64 = 25.4;
/// Office 인쇄의 그림 해상도 상한(프린터가 더 촘촘해도 A4 한 쪽이 35MB를 넘지 않게).
const MAX_RENDER_DPI: f64 = 300.0;

/// 메인 스레드의 WebView2에서 `start`를 돌리고, 그것이 `tx`로 보낸 결과를 기다린다.
async fn on_webview<T: Send + 'static>(
    window: &WebviewWindow,
    start: impl FnOnce(tauri::webview::PlatformWebview, mpsc::Sender<windows::core::Result<T>>)
        + Send
        + 'static,
) -> Result<T, StoreError> {
    let (tx, rx) = mpsc::channel();
    window.with_webview(move |wv| start(wv, tx)).map_err(|_| StoreError("io"))?;
    tauri::async_runtime::spawn_blocking(move || rx.recv())
        .await
        .map_err(|_| StoreError("io"))?
        .map_err(|_| StoreError("io"))?
        .map_err(|e| {
            crate::log_dw(&format!("webview print failed: {e}"));
            StoreError("io")
        })
}

/// 창 없이 `path`에 PDF를 쓴다. 용지는 문서 쪽 크기, 여백 0(여백은 쪽 SVG 안에 있다).
pub async fn export_pdf(
    window: &WebviewWindow,
    path: String,
    width_mm: f64,
    height_mm: f64,
) -> Result<bool, StoreError> {
    on_webview(window, move |wv, tx| {
        let done = tx.clone();
        let started = (|| unsafe {
            let view: ICoreWebView2_7 = wv.controller().CoreWebView2()?.cast()?;
            let environment: ICoreWebView2Environment6 = wv.environment().cast()?;
            let settings = environment.CreatePrintSettings()?;
            settings.SetPageWidth(width_mm / MM_PER_INCH)?;
            settings.SetPageHeight(height_mm / MM_PER_INCH)?;
            settings.SetMarginTop(0.0)?;
            settings.SetMarginBottom(0.0)?;
            settings.SetMarginLeft(0.0)?;
            settings.SetMarginRight(0.0)?;
            settings.SetShouldPrintBackgrounds(true)?;
            settings.SetShouldPrintHeaderAndFooter(false)?;
            let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
                let _ = done.send(result.map(|()| ok));
                Ok(())
            }));
            view.PrintToPdf(&HSTRING::from(path.as_str()), &settings, &handler)
        })();
        if let Err(e) = started {
            let _ = tx.send(Err(e));
        }
    })
    .await
}

/// WebView2의 인쇄 미리 보기를 연다. 인쇄했는지 취소했는지는 알 수 없어 열면 true다.
pub async fn show_print_ui(window: &WebviewWindow) -> Result<bool, StoreError> {
    on_webview(window, |wv, tx| {
        let shown = (|| unsafe {
            let view: ICoreWebView2_16 = wv.controller().CoreWebView2()?.cast()?;
            view.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER)
        })();
        let _ = tx.send(shown.map(|()| true));
    })
    .await
}

// ── Office: PDF → Windows 인쇄 창 ──────────────
/// PDF를 인쇄 창에 넘긴다. 인쇄하면 true, 취소하면 false. 막는 함수라 일꾼 스레드에서 부른다.
pub fn print_pdf(owner: isize, path: &Path, page_sized: bool) -> Result<bool, String> {
    let document = load(path)?;
    let pages = document.PageCount().map_err(text)?;
    if pages == 0 {
        return Err("empty pdf".into());
    }
    let first = document.GetPage(0).map_err(text)?.Size().map_err(text)?;
    let size_mm = |dip: f32| f64::from(dip) / 96.0 * MM_PER_INCH;
    let (width, height) = (size_mm(first.Width), size_mm(first.Height));
    // 인쇄 창은 STA 스레드에서 띄운다(프린터 드라이버의 속성 창이 COM을 쓴다).
    let chosen = std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let chosen = ask(HWND(owner as *mut _), width, height, page_sized, pages);
        if com.is_ok() {
            CoUninitialize();
        }
        chosen
    })
    .join()
    .map_err(|_| "dialog thread".to_string())??;
    let Some(job) = chosen else { return Ok(false) };
    let printed = send(&document, job.hdc(), job.from, job.to, None);
    drop(job);
    printed
}

fn text(e: windows::core::Error) -> String {
    e.to_string()
}

fn load(path: &Path) -> Result<PdfDocument, String> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))
        .and_then(|op| op.join())
        .map_err(text)?;
    PdfDocument::LoadFromFileAsync(&file).and_then(|op| op.join()).map_err(text)
}

/// 인쇄 창에서 고른 프린터와 쪽 범위(0부터, `to` 포함). 버려질 때 DC를 닫는다.
struct Job {
    hdc: isize,
    from: u32,
    to: u32,
}

impl Job {
    fn hdc(&self) -> HDC {
        HDC(self.hdc as *mut _)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.hdc());
        }
    }
}

/// 문서 쪽 크기에 맞는 표준 용지(각 변 2mm 안). 없으면 프린터 기본 용지에 맞춰 줄인다.
fn standard_paper(width_mm: f64, height_mm: f64) -> Option<i16> {
    let (short, long) = (width_mm.min(height_mm), width_mm.max(height_mm));
    [
        (DMPAPER_A3, 297.0, 420.0),
        (DMPAPER_A4, 210.0, 297.0),
        (DMPAPER_A5, 148.0, 210.0),
        (DMPAPER_B4, 257.0, 364.0),
        (DMPAPER_B5, 182.0, 257.0),
        (DMPAPER_LETTER, 215.9, 279.4),
        (DMPAPER_LEGAL, 215.9, 355.6),
    ]
    .iter()
    .find(|(_, w, h)| (short - w).abs() < 2.0 && (long - h).abs() < 2.0)
    .map(|(id, ..)| *id as i16)
}

unsafe fn free(handle: HGLOBAL) {
    if !handle.is_invalid() {
        let _ = GlobalFree(Some(handle));
    }
}

unsafe fn ask(
    owner: HWND,
    width_mm: f64,
    height_mm: f64,
    page_sized: bool,
    pages: u32,
) -> Result<Option<Job>, String> {
    let size = std::mem::size_of::<PRINTDLGW>() as u32;
    // 기본 프린터의 설정을 받아 방향(과 용지)을 문서에 맞춰 둔다. 프린터가 없으면 창이 알린다.
    let mut defaults = PRINTDLGW { lStructSize: size, Flags: PD_RETURNDEFAULT, ..Default::default() };
    if PrintDlgW(&mut defaults).as_bool() && !defaults.hDevMode.is_invalid() {
        let mode = GlobalLock(defaults.hDevMode) as *mut DEVMODEW;
        if !mode.is_null() {
            (*mode).dmFields |= DM_ORIENTATION;
            (*mode).Anonymous1.Anonymous1.dmOrientation =
                if width_mm > height_mm { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT } as i16;
            if let Some(paper) = standard_paper(width_mm, height_mm).filter(|_| page_sized) {
                (*mode).dmFields |= DM_PAPERSIZE;
                (*mode).Anonymous1.Anonymous1.dmPaperSize = paper;
            }
            let _ = GlobalUnlock(defaults.hDevMode);
        }
    }
    let last = pages.min(u32::from(u16::MAX)) as u16;
    let mut dialog = PRINTDLGW {
        lStructSize: size,
        hwndOwner: owner,
        hDevMode: defaults.hDevMode,
        hDevNames: defaults.hDevNames,
        Flags: PD_RETURNDC | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
        nMinPage: 1,
        nMaxPage: last,
        nFromPage: 1,
        nToPage: last,
        nCopies: 1,
        ..Default::default()
    };
    let accepted = PrintDlgW(&mut dialog).as_bool();
    let failure = CommDlgExtendedError();
    free(dialog.hDevMode);
    free(dialog.hDevNames);
    if !accepted {
        return match failure.0 {
            0 => Ok(None),
            code => Err(format!("print dialog {code:#x}")),
        };
    }
    let flags = dialog.Flags;
    let (from, to) = if flags.contains(PD_PAGENUMS) {
        (dialog.nFromPage, dialog.nToPage)
    } else {
        (1, last)
    };
    Ok(Some(Job {
        hdc: dialog.hDC.0 as isize,
        from: u32::from(from).saturating_sub(1),
        to: u32::from(to).saturating_sub(1),
    }))
}

/// 고른 쪽을 프린터 DC에 그린다. `output`은 파일로 받는 프린터(PDF 프린터)의 저장 경로.
/// 파일 이름 창에서 취소하면 false.
fn send(document: &PdfDocument, hdc: HDC, from: u32, to: u32, output: Option<&Path>) -> Result<bool, String> {
    let name = HSTRING::from("DoorWest");
    let output = output.map(|p| HSTRING::from(p.as_os_str()));
    let info = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(name.as_ptr()),
        lpszOutput: output.as_ref().map_or(PCWSTR::null(), |o| PCWSTR(o.as_ptr())),
        ..Default::default()
    };
    if unsafe { StartDocW(hdc, &info) } <= 0 {
        let error = windows::core::Error::from_thread();
        // ERROR_CANCELLED(1223)
        return if error.code().0 as u32 == 0x8007_04C7 { Ok(false) } else { Err(text(error)) };
    }
    let last = document.PageCount().map_err(text)?.saturating_sub(1);
    let drawn = (from..=to.min(last)).try_for_each(|index| {
        let page = document.GetPage(index).map_err(text)?;
        draw(&page, hdc)
    });
    unsafe {
        if drawn.is_err() {
            AbortDoc(hdc);
        } else if EndDoc(hdc) <= 0 {
            return Err("end doc".into());
        }
    }
    drawn.map(|()| true)
}

/// PDF 한 쪽을 종이 가운데에 실제 크기로(종이보다 크면 줄여) 그린다.
fn draw(page: &PdfPage, hdc: HDC) -> Result<(), String> {
    let size = page.Size().map_err(text)?;
    let cap = |index| unsafe { f64::from(GetDeviceCaps(Some(hdc), index)) };
    let (dpi_x, dpi_y) = (cap(LOGPIXELSX), cap(LOGPIXELSY));
    let (paper_w, paper_h) = (cap(PHYSICALWIDTH), cap(PHYSICALHEIGHT));
    let width_in = f64::from(size.Width) / 96.0;
    let height_in = f64::from(size.Height) / 96.0;
    let fit = (paper_w / (width_in * dpi_x)).min(paper_h / (height_in * dpi_y)).min(1.0);
    let (w, h) = (width_in * dpi_x * fit, height_in * dpi_y * fit);
    let render_width = (width_in * fit * dpi_x.min(MAX_RENDER_DPI)).round().max(1.0) as u32;
    let bitmap = render(page, render_width)?;
    // BMP = 파일 머리 14바이트 + BITMAPINFO + 화소. 화소 자리는 파일 머리의 10~13바이트에 있다.
    let pixels = bitmap
        .get(10..14)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .filter(|&at| at >= 54 && at < bitmap.len())
        .ok_or("bad bitmap")?;
    // BITMAPINFO는 4바이트 정렬이 필요한데 파일 안에서는 14바이트째라 옮겨 담는다.
    let mut header = vec![0u32; (pixels - 14).div_ceil(4)];
    unsafe {
        std::ptr::copy_nonoverlapping(bitmap[14..pixels].as_ptr(), header.as_mut_ptr().cast::<u8>(), pixels - 14);
    }
    let info = header.as_ptr().cast::<BITMAPINFO>();
    let (bw, bh) = unsafe { ((*info).bmiHeader.biWidth, (*info).bmiHeader.biHeight.abs()) };
    unsafe {
        if StartPage(hdc) <= 0 {
            return Err("start page".into());
        }
        SetStretchBltMode(hdc, HALFTONE);
        let _ = SetBrushOrgEx(hdc, 0, 0, None);
        let lines = StretchDIBits(
            hdc,
            ((paper_w - w) / 2.0 - cap(PHYSICALOFFSETX)).round() as i32,
            ((paper_h - h) / 2.0 - cap(PHYSICALOFFSETY)).round() as i32,
            w.round() as i32,
            h.round() as i32,
            0,
            0,
            bw,
            bh,
            Some(bitmap[pixels..].as_ptr().cast()),
            info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        if lines == 0 {
            return Err("draw page".into());
        }
        if EndPage(hdc) <= 0 {
            return Err("end page".into());
        }
    }
    Ok(())
}

/// 쪽을 흰 바탕의 BMP 바이트로 그린다.
fn render(page: &PdfPage, width: u32) -> Result<Vec<u8>, String> {
    let run = || -> windows::core::Result<Vec<u8>> {
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width)?;
        options.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
        let length = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(length)?.join()?;
        let mut bytes = vec![0; length as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    };
    run().map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::CreateDCW;

    /// 빈 A4 쪽에 검은 네모만 있는 합성 PDF.
    fn synthetic_pdf(pages: usize) -> Vec<u8> {
        let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
        objects.push(format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")));
        let content = 3 + pages;
        for _ in 0..pages {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {content} 0 R >>"
            ));
        }
        let stream = "100 100 200 200 re f";
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let xref = out.len();
        out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
        for at in offsets {
            out.push_str(&format!("{at:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        out.into_bytes()
    }

    fn write(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("doorwest-test-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn paper_matches_standard_sizes_in_both_orientations() {
        assert_eq!(standard_paper(209.97, 297.04), Some(DMPAPER_A4 as i16));
        assert_eq!(standard_paper(297.0, 210.0), Some(DMPAPER_A4 as i16));
        assert_eq!(standard_paper(254.0, 142.9), None);
    }

    #[test]
    fn synthetic_pdf_renders_to_a_bitmap() {
        let path = write("render.pdf", &synthetic_pdf(2));
        let document = load(&path).unwrap();
        assert_eq!(document.PageCount().unwrap(), 2);
        let bitmap = render(&document.GetPage(0).unwrap(), 600).unwrap();
        assert_eq!(&bitmap[..2], b"BM");
        let _ = std::fs::remove_file(path);
    }

    /// 가상 프린터 "Microsoft Print to PDF"에 파일로 인쇄한다(실제 프린터는 쓰지 않는다).
    #[test]
    #[ignore = "Microsoft Print to PDF가 있는 PC에서만"]
    fn prints_every_page_to_the_pdf_printer() {
        let source = write("source.pdf", &synthetic_pdf(3));
        let output = std::env::temp_dir().join(format!("doorwest-test-{}-printed.pdf", std::process::id()));
        let printer = HSTRING::from("Microsoft Print to PDF");
        let hdc = unsafe { CreateDCW(None, &printer, None, None) };
        assert!(!hdc.is_invalid());
        let job = Job { hdc: hdc.0 as isize, from: 0, to: 2 };
        assert!(send(&load(&source).unwrap(), job.hdc(), job.from, job.to, Some(&output)).unwrap());
        drop(job);
        // 스풀러가 파일을 다 쓸 때까지 기다린다.
        let pages = (0..100).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            load(&output).ok().and_then(|d| d.PageCount().ok())
        });
        assert_eq!(pages, Some(3));
        let _ = std::fs::remove_file(source);
        let _ = std::fs::remove_file(output);
    }

    /// 인쇄 창을 띄운다. 바깥에서 창을 닫으면(취소) false다.
    #[test]
    #[ignore = "로그인한 화면에서 사람이나 스크립트가 창을 닫아야 끝난다"]
    fn cancelled_dialog_prints_nothing() {
        let path = write("dialog.pdf", &synthetic_pdf(2));
        assert_eq!(print_pdf(0, &path, true), Ok(false));
        let _ = std::fs::remove_file(path);
    }
}
