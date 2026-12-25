//! What a conversion could not carry over.

use std::collections::BTreeMap;

/// Losses counted by a stable code such as `shape.polygon`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LossReport {
    losses: BTreeMap<&'static str, (usize, &'static str)>,
}

impl LossReport {
    pub(crate) fn add(&mut self, code: &'static str, what: &'static str) {
        self.losses.entry(code).or_insert((0, what)).0 += 1;
    }

    pub fn is_empty(&self) -> bool {
        self.losses.is_empty()
    }

    /// Number of times `code` was recorded.
    pub fn count(&self, code: &str) -> usize {
        self.losses.get(code).map_or(0, |entry| entry.0)
    }

    /// Every recorded code with its count.
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        self.losses.iter().map(|(code, entry)| (*code, entry.0))
    }

    /// `{"schemaVersion":1,"losses":[{"code","count","what"}]}`
    pub fn to_json(&self) -> String {
        let losses: Vec<serde_json::Value> = self
            .losses
            .iter()
            .map(|(code, (count, what))| {
                serde_json::json!({ "code": code, "count": count, "what": what })
            })
            .collect();
        serde_json::json!({ "schemaVersion": 1, "losses": losses }).to_string()
    }
}

/// Bytes of an export with its loss report.
#[derive(Debug, Clone)]
pub struct DocxExport {
    pub bytes: Vec<u8>,
    pub report: LossReport,
}
