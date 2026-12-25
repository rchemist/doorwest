//! What changed between two versions of one document.
//!
//! [`compare`] takes the two files as bytes and returns a serializable [`Report`]: the changed
//! paragraphs and cells in document order, where they are, and the old and new text with the
//! changed span inside it. It never calls two files identical when their content differs: if
//! all text is equal but something else is not, [`Report::formatting_only`] is set.
//!
//! The report holds no sentences; the app words it in the user's language.

mod diff;
mod hwp;
mod ooxml;
mod package;
mod units;
mod words;
mod xlsx;
mod xml;

use serde::{Deserialize, Serialize};

/// Largest input file accepted.
const MAX_INPUT: usize = 256 * 1024 * 1024;
/// Changes listed in a report by default; the counts include the ones left out.
pub const DEFAULT_MAX_CHANGES: usize = 2000;
/// Parsing walks nested structures recursively, so it gets a stack of its own.
const STACK: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// HWP or HWPX; which one is read from the bytes, so the two sides may differ.
    Hwp,
    Hwpx,
    Docx,
    Xlsx,
    Pptx,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub max_changes: usize,
    /// Look up page numbers for HWP/HWPX (lays the newer document out).
    pub pages: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_changes: DEFAULT_MAX_CHANGES,
            pages: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Same content. Document properties (author, saved time, previews) are not content.
    pub identical: bool,
    /// All text and cell values are the same, but something else differs (formatting,
    /// pictures, layout, or the two files are of different formats).
    pub formatting_only: bool,
    /// `changes` was cut at the limit.
    pub truncated: bool,
    pub counts: Counts,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub moved: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
    /// Same text in another position.
    Moved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub kind: ChangeKind,
    /// Position in the newer version; for `removed`, in the older one.
    pub place: Place,
    /// Position in the older version, for `changed` and `moved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_place: Option<Place>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<Side>,
}

/// One side's text. `spans` are the words that differ, in order, as `(start, end)` in UTF-16 code
/// units (the offsets a webview uses); it is empty when this side only lacks what the other has.
/// Very long text is cut around the first difference and marked with `…`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Side {
    pub text: String,
    pub spans: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Area {
    #[default]
    Body,
    Header,
    Footer,
    Footnote,
    Endnote,
    TextBox,
    Caption,
    Comment,
    Equation,
    MasterPage,
    Slide,
    Notes,
    Sheet,
    /// The name of a sheet (added, removed or renamed).
    SheetName,
}

/// Where a change is. Numbers count from 1; `None` means it does not apply or is unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Place {
    pub area: Area,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<usize>,
    /// HWP/HWPX body only: the page on which the containing paragraph starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    /// Paragraph in its section (or in its header, note, text box).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraph: Option<usize>,
    /// Set together with `row` and `column` for a table cell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// Spreadsheet address such as `B7`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The file, or what it unpacks to, is over a limit.
    TooLarge,
    /// The file cannot be read.
    Broken,
    /// The file is password protected.
    Encrypted,
    /// The file is not of the given kind.
    WrongKind,
    /// The reader failed unexpectedly.
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Version {
    Old,
    New,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Error {
    pub code: ErrorCode,
    /// Which of the two files, when it is one of them.
    pub version: Option<Version>,
    /// For logs, not for the screen.
    pub detail: String,
}

impl Error {
    pub(crate) fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            version: None,
            detail: detail.into(),
        }
    }
    pub(crate) fn broken(detail: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::Broken, detail.to_string())
    }
    pub(crate) fn of(mut self, version: Version) -> Self {
        self.version = Some(version);
        self
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} ({:?}): {}", self.code, self.version, self.detail)
    }
}

impl std::error::Error for Error {}

/// Compares `old` with `new`.
pub fn compare(old: &[u8], new: &[u8], kind: Kind) -> Result<Report, Error> {
    compare_with(old, new, kind, Options::default())
}

pub fn compare_with(old: &[u8], new: &[u8], kind: Kind, options: Options) -> Result<Report, Error> {
    checked(old, new, kind, options, None)
}

/// As [`compare`], opening password-protected HWP/HWPX with `password`.
pub fn compare_unlocking(
    old: &[u8],
    new: &[u8],
    kind: Kind,
    password: &str,
) -> Result<Report, Error> {
    checked(old, new, kind, Options::default(), Some(password))
}

fn checked(
    old: &[u8],
    new: &[u8],
    kind: Kind,
    options: Options,
    password: Option<&str>,
) -> Result<Report, Error> {
    for (data, version) in [(old, Version::Old), (new, Version::New)] {
        if data.len() > MAX_INPUT {
            return Err(Error::new(ErrorCode::TooLarge, "input file").of(version));
        }
    }
    if old == new {
        return Ok(units::Collector::new(options.max_changes).finish(true));
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(scope, || run(old, new, kind, options, password))
            .map_err(|e| Error::new(ErrorCode::Internal, e.to_string()))?
            .join()
            .unwrap_or_else(|_| Err(Error::new(ErrorCode::Internal, "the reader panicked")))
    })
}

fn run(
    old: &[u8],
    new: &[u8],
    kind: Kind,
    options: Options,
    password: Option<&str>,
) -> Result<Report, Error> {
    let mut out = units::Collector::new(options.max_changes);
    let same = match kind {
        Kind::Hwp | Kind::Hwpx => hwp::compare(old, new, password, options.pages, &mut out)?,
        Kind::Docx | Kind::Pptx | Kind::Xlsx => ooxml::compare(old, new, kind, &mut out)?,
    };
    Ok(out.finish(same))
}
