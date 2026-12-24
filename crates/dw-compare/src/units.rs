//! A document as a sequence of paragraphs and cells, the comparison of two such sequences,
//! and the collection of changes.

use std::collections::HashMap;

use crate::{diff, words, Change, ChangeKind, Counts, Place, Report, Side};

/// Longest text of one side of a change, and the context kept before the first difference.
const MAX_TEXT: usize = 4000;
const CONTEXT: usize = 200;
/// Paragraphs shorter than this are too common to be reported as moved.
const MIN_MOVED: usize = 4;
/// Alike enough to be the same paragraph edited, when a gap holds several.
const ALIKE: f32 = 0.3;

/// A paragraph or a table cell.
#[derive(Debug, Clone)]
pub struct Unit {
    pub text: String,
    pub place: Place,
}

impl Unit {
    fn is_cell(&self) -> bool {
        self.place.table.is_some()
    }
    fn class(&self) -> (u8, bool) {
        (self.place.area as u8, self.is_cell())
    }
}

/// Control characters and object placeholders carry no text a person reads.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|&c| c == '\t' || c == '\n' || !(c.is_control() || c == '\u{fffc}'))
        .collect()
}

pub struct Collector {
    changes: Vec<Change>,
    counts: Counts,
    max: usize,
}

impl Collector {
    pub fn new(max: usize) -> Self {
        Self {
            changes: Vec::new(),
            counts: Counts::default(),
            max,
        }
    }

    pub fn push(
        &mut self,
        kind: ChangeKind,
        old: Option<(&str, &Place)>,
        new: Option<(&str, &Place)>,
    ) {
        match kind {
            ChangeKind::Added => self.counts.added += 1,
            ChangeKind::Removed => self.counts.removed += 1,
            ChangeKind::Changed => self.counts.changed += 1,
            ChangeKind::Moved => self.counts.moved += 1,
        }
        if self.changes.len() >= self.max {
            return;
        }
        // The marked spans of each side, and where to cut a long text around.
        let (old_marks, new_marks, at) = match (kind, old, new) {
            (ChangeKind::Moved, _, _) => (Vec::new(), Vec::new(), 0),
            (_, Some((a, _)), Some((b, _))) => marks(a, b),
            (_, a, b) => {
                let all =
                    |s: Option<(&str, &Place)>| vec![(0, s.map_or(0, |s| s.0.chars().count()))];
                (all(a), all(b), 0)
            }
        };
        let place = new.or(old).map(|s| s.1.clone()).unwrap_or_default();
        self.changes.push(Change {
            kind,
            place,
            old_place: new.and(old).map(|s| s.1.clone()),
            old: old.map(|s| side(s.0, &old_marks, at)),
            new: new.map(|s| side(s.0, &new_marks, at)),
        });
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn changes_mut(&mut self) -> &mut [Change] {
        &mut self.changes
    }

    /// `same_content`: the two files hold the same content apart from the listed changes.
    pub fn finish(self, same_content: bool) -> Report {
        let Counts {
            added,
            removed,
            changed,
            moved,
        } = self.counts;
        let total = added + removed + changed + moved;
        Report {
            identical: total == 0 && same_content,
            formatting_only: total == 0 && !same_content,
            truncated: total > self.changes.len(),
            counts: self.counts,
            changes: self.changes,
        }
    }
}

/// The changed words of two texts as character ranges, and where the texts first differ.
fn marks(a: &str, b: &str) -> (Vec<words::Span>, Vec<words::Span>, usize) {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mut x, mut y) = words::changed(&a, &b);
    // Only the white space differs: mark that stretch.
    if x.is_empty() && y.is_empty() {
        (x, y) = (vec![(head, a.len() - tail)], vec![(head, b.len() - tail)]);
    }
    (x, y, head)
}

/// Cuts long text around the first difference and converts the spans to UTF-16 offsets.
fn side(text: &str, spans: &[words::Span], at: usize) -> Side {
    let chars: Vec<char> = text.chars().collect();
    let (from, to) = if chars.len() <= MAX_TEXT {
        (0, chars.len())
    } else {
        let start = spans.first().map_or(at, |s| s.0).min(chars.len());
        let from = start.saturating_sub(CONTEXT);
        (from, chars.len().min(from + MAX_TEXT))
    };
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    let lead = out.encode_utf16().count();
    let width = |upto: usize| -> usize {
        lead + chars[from..upto.clamp(from, to)]
            .iter()
            .map(|c| c.len_utf16())
            .sum::<usize>()
    };
    let spans = spans
        .iter()
        .map(|&(start, end)| (width(start), width(end)))
        .filter(|(start, end)| start < end)
        .collect();
    out.extend(&chars[from..to]);
    if to < chars.len() {
        out.push('…');
    }
    Side { text: out, spans }
}

enum Op {
    Changed(usize, usize),
    MovedTo(usize, usize),
    Removed(usize),
    Added(usize),
}

/// One number per distinct (area, cell or paragraph, text).
fn keys(old: &[Unit], new: &[Unit]) -> (Vec<u32>, Vec<u32>) {
    let mut ids: HashMap<((u8, bool), &str), u32> = HashMap::new();
    let mut a = Vec::with_capacity(old.len());
    let mut b = Vec::with_capacity(new.len());
    for (units, out) in [(old, &mut a), (new, &mut b)] {
        for unit in units {
            let next = ids.len() as u32;
            out.push(
                *ids.entry((unit.class(), unit.text.as_str()))
                    .or_insert(next),
            );
        }
    }
    (a, b)
}

/// Reports the differences of two sequences in the order of the newer one.
pub fn compare(old: &[Unit], new: &[Unit], out: &mut Collector) {
    let (a, b) = keys(old, new);

    let matched = diff::matches(&a, &b);
    let mut removed = vec![true; old.len()];
    let mut added = vec![true; new.len()];
    for &(i, j) in &matched {
        removed[i] = false;
        added[j] = false;
    }

    // A paragraph removed in one place and added in another has moved.
    let mut gone: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, unit) in old.iter().enumerate().rev() {
        if removed[i] && !unit.is_cell() && unit.text.trim().chars().count() >= MIN_MOVED {
            gone.entry(a[i]).or_default().push(i);
        }
    }
    let mut moved: HashMap<usize, usize> = HashMap::new();
    for (j, id) in b.iter().enumerate() {
        if !added[j] {
            continue;
        }
        if let Some(i) = gone.get_mut(id).and_then(Vec::pop) {
            moved.insert(j, i);
            removed[i] = false;
            added[j] = false;
        }
    }

    // Walk the gaps between matches; what is left in one gap may pair up as edits.
    let mut ops = Vec::new();
    let (mut i0, mut j0) = (0, 0);
    for &(i1, j1) in matched.iter().chain([(old.len(), new.len())].iter()) {
        let gone: Vec<usize> = (i0..i1).filter(|&i| removed[i]).collect();
        let came: Vec<usize> = (j0..j1).filter(|&j| added[j]).collect();
        let lone = gone.len() == 1 && came.len() == 1;
        let paired = diff::pairs(gone.len(), came.len(), |x, y| {
            let (u, v) = (&old[gone[x]], &new[came[y]]);
            if u.class() != v.class() {
                return None;
            }
            let same_cell =
                u.is_cell() && (u.place.row, u.place.column) == (v.place.row, v.place.column);
            let alike = diff::similarity(&u.text, &v.text);
            (lone || same_cell || alike >= ALIKE)
                .then_some(alike + if same_cell { 1.0 } else { 0.01 })
        });
        let mut x = 0;
        let mut next = paired.iter().peekable();
        for (j, is_added) in added.iter().enumerate().take(j1).skip(j0) {
            if let Some(&i) = moved.get(&j) {
                ops.push(Op::MovedTo(i, j));
                continue;
            }
            if !is_added {
                continue;
            }
            let y = came.iter().position(|&c| c == j).unwrap_or(0);
            match next.peek() {
                Some(&&(px, py)) if py == y => {
                    ops.extend(gone[x..px].iter().map(|&i| Op::Removed(i)));
                    ops.push(Op::Changed(gone[px], j));
                    x = px + 1;
                    next.next();
                }
                _ => ops.push(Op::Added(j)),
            }
        }
        ops.extend(gone[x..].iter().map(|&i| Op::Removed(i)));
        (i0, j0) = (i1 + 1, j1 + 1);
    }

    for op in ops {
        let at = |u: &'_ Unit| (u.text.clone(), u.place.clone());
        let (kind, a, b) = match op {
            Op::Changed(i, j) => (ChangeKind::Changed, Some(at(&old[i])), Some(at(&new[j]))),
            Op::MovedTo(i, j) => (ChangeKind::Moved, Some(at(&old[i])), Some(at(&new[j]))),
            Op::Removed(i) => (ChangeKind::Removed, Some(at(&old[i])), None),
            Op::Added(j) => (ChangeKind::Added, None, Some(at(&new[j]))),
        };
        out.push(
            kind,
            a.as_ref().map(|(t, p)| (t.as_str(), p)),
            b.as_ref().map(|(t, p)| (t.as_str(), p)),
        );
    }
}
