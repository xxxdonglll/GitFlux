//! Match decisions to the exact round and repository-relative path. Progress
//! messages and the reason for a skipped file must never become commit notes.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Report {
    files: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
pub(super) struct File {
    round: usize,
    path: String,
    #[serde(default)]
    points: Vec<serde_json::Value>,
    #[serde(default)]
    note: String,
}

#[derive(Default)]
pub(super) struct Notes(BTreeMap<usize, BTreeMap<String, Option<File>>>);

impl Notes {
    pub(super) fn parse(raw: &str) -> Self {
        // ACP can concatenate progress updates and the final answer.
        let body = raw
            .rsplit_once("GITFLUX_REPORT")
            .map_or(raw, |(_, tail)| tail)
            .trim();
        let body = body
            .strip_prefix("```json")
            .and_then(|s| s.strip_suffix("```"))
            .unwrap_or(body);
        let mut notes = Self::default();
        if let Ok(report) = serde_json::from_str::<Report>(body) {
            for value in report.files {
                if let Ok(file) = serde_json::from_value::<File>(value) {
                    notes
                        .0
                        .entry(file.round)
                        .or_default()
                        .entry(file.path.clone())
                        .and_modify(|v| *v = None)
                        .or_insert(Some(file));
                }
            }
        }
        notes
    }

    pub(super) fn get(&self, round: usize, path: &str) -> Option<&File> {
        self.0.get(&round)?.get(path)?.as_ref()
    }
}

impl File {
    pub(super) fn note(&self) -> Option<String> {
        let text = self.note.split_whitespace().collect::<Vec<_>>().join(" ");
        (!text.is_empty() && !ai::sensitive(&text) && !text.chars().any(char::is_control))
            .then(|| text.chars().take(800).collect())
    }

    pub(super) fn decisions(&self, old: &[u8]) -> Option<(String, Vec<String>)> {
        let blocks = std::str::from_utf8(old)
            .ok()
            .filter(|s| !s.contains('\0'))
            .map_or(0, |s| {
                s.trim_start_matches('\u{feff}')
                    .lines()
                    .filter(|line| line.starts_with("<<<<<<< "))
                    .count()
            });
        if self.points.len() < blocks.max(1) || !self.note.trim().is_empty() {
            return None;
        }
        let mut lines = vec![];
        let mut outcomes = vec![];
        let mut seen = BTreeSet::new();
        for (i, point) in self.points.iter().enumerate() {
            let decision = ai::Decision::deserialize(point).ok()?;
            let text = decision.render()?;
            outcomes.push(decision.outcome()?);
            if !seen.insert(text.clone()) {
                return None;
            }
            lines.push(format!("#{} {text}", i + 1));
        }
        Some((lines.join("\n"), outcomes))
    }
}
