//! A job owns a screened snapshot. The model can only ask for IDs in that
//! snapshot. State advances after a valid response, so a failed step can resume.
use super::*;
use crate::{Draft, render_draft};
use ai_core::{Request, Response, TemporaryFailure};
use anyhow::{Context, bail};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
mod packet;
#[cfg(test)]
mod tests;
use packet::Packet;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum AnalysisPhase {
    #[default]
    Preparing,
    Catalog,
    Reading,
    Filling,
    Summarizing,
    Retry(Duration),
}
#[derive(Default)]
pub struct AnalysisProgress {
    pub phase: AnalysisPhase,
    pub current: String,
    pub complete: usize,
    pub total: usize,
    pub requests: usize,
    pub tokens: Option<u64>,
    /// Initial list followed by sparse updates, never the actual code.
    pub changes: Vec<(usize, Detail)>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Review {
    notes: String,
    read: Vec<usize>,
    part: Option<usize>,
    search: Option<String>,
    page: Option<usize>,
    done: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Background {
    repository: String,
}
type Lookup<'a> = &'a mut dyn FnMut(&str) -> Result<String>;

enum Next {
    Direct,
    Catalog(usize),
    Read(Vec<usize>, usize),
    Search(String),
    Fill,
    Summary,
}

pub struct Analysis {
    prepared: Prepared,
    next: Next,
    actual: Vec<Detail>,
    seen: Vec<bool>,
    listed: Vec<bool>,
    covered: Vec<usize>,
    // Monotonic cursors keep forced coverage linear for large commits.
    first_unread: Vec<usize>,
    first_file: usize,
    changes: Vec<usize>,
    facts: VecDeque<String>,
    remaining: usize,
    total: usize,
    complete: usize,
    used: usize,
    requests: usize,
    rounds: usize,
    tokens: Option<u64>,
    idle: usize,
    retry_at: Option<Instant>,
}

impl Analysis {
    pub fn new(prepared: Prepared) -> Result<Self> {
        let n = prepared.pieces.len();
        ensure!(
            n != 0,
            i18n::fmt!(
                no_safe_diff,
                prepared.report.len(),
                prepared
                    .report
                    .iter()
                    .take(3)
                    .map(|d| format!("{} · {}", d.path, d.reason))
                    .collect::<Vec<_>>()
                    .join("、")
            )
        );
        let mut actual = prepared.report.clone();
        let total = actual
            .iter()
            .filter(|d| d.coverage == Coverage::Full)
            .count();
        for d in &mut actual {
            if d.coverage != Coverage::Skipped {
                d.coverage = Coverage::Pending;
                d.reason = i18n::ui().ai_pending_file.into();
            }
        }
        let files = actual.len();
        let mut eligible = prepared
            .files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| (!f.parts.is_empty()).then_some(i));
        let next = if prepared.pieces.iter().map(String::len).sum::<usize>()
            <= CHUNK.min(prepared.capacity.unwrap_or(usize::MAX))
        {
            Next::Direct
        } else if let (Some(file), None) = (eligible.next(), eligible.next()) {
            Next::Read(vec![file], 0)
        } else {
            Next::Catalog(0)
        };
        let first_unread = prepared.files.iter().map(|f| f.parts.start).collect();
        Ok(Self {
            first_unread,
            first_file: 0,
            prepared,
            next,
            actual,
            seen: vec![false; n],
            listed: vec![false; files],
            covered: vec![0; files],
            changes: vec![],
            facts: VecDeque::new(),
            remaining: n,
            total,
            complete: 0,
            used: 0,
            requests: 0,
            rounds: 0,
            tokens: None,
            idle: 0,
            retry_at: None,
        })
    }
    pub fn context_policy(&self) -> Arc<ContextPolicy> {
        Arc::clone(&self.prepared.context)
    }
    pub fn verify(&self, fresh: &Prepared) -> Result<()> {
        ensure!(
            self.prepared.capacity == fresh.capacity
                && self.prepared.pieces == fresh.pieces
                && self.prepared.report == fresh.report,
            i18n::ui().ai_resume_changed
        );
        Ok(())
    }
    fn progress(
        &mut self,
        phase: AnalysisPhase,
        current: &str,
        notify: &mut impl FnMut(AnalysisProgress),
    ) {
        notify(AnalysisProgress {
            phase,
            current: current.into(),
            complete: self.complete,
            total: self.total,
            requests: self.requests,
            tokens: self.tokens,
            changes: self
                .changes
                .drain(..)
                .map(|i| (i, self.actual[i].clone()))
                .collect(),
        });
    }
    fn ask(
        &mut self,
        packet: &Packet,
        model: &dyn ModelProvider,
        instruction: &str,
        stop: &Stop<'_>,
        notify: &mut impl FnMut(AnalysisProgress),
    ) -> Result<Response> {
        let current = packet
            .parts
            .first()
            .map(|&(i, part)| {
                let range = &self.prepared.files[i].parts;
                let name = &self.actual[i].path;
                if range.len() > 1 {
                    format!(
                        "{name} · {}",
                        i18n::fmt!(ai_current_part, part - range.start + 1, range.len())
                    )
                } else {
                    name.clone()
                }
            })
            .unwrap_or_default();
        for attempt in 0..=1 {
            if let Some(until) = self.retry_at {
                self.progress(
                    AnalysisPhase::Retry(until.saturating_duration_since(Instant::now())),
                    &current,
                    notify,
                );
                while Instant::now() < until {
                    check(stop)?;
                    std::thread::sleep(
                        until
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(80)),
                    );
                }
                self.retry_at = None;
            }
            check(stop)?;
            self.requests += 1;
            self.progress(packet.phase, &current, notify);
            let result = model.generate(
                Request {
                    instruction,
                    data: &packet.data,
                },
                stop,
            );
            check(stop)?;
            match result {
                Ok(v) => {
                    if let Some(tokens) = v.tokens {
                        self.tokens = Some(self.tokens.unwrap_or_default().saturating_add(tokens))
                    }
                    return Ok(v);
                }
                Err(e) => {
                    let Some(temp) = e.downcast_ref::<TemporaryFailure>() else {
                        return Err(e);
                    };
                    self.retry_at = Instant::now().checked_add(temp.delay);
                    ensure!(self.retry_at.is_some(), "{e}");
                    if attempt == 1 {
                        return Err(e);
                    }
                }
            }
        }
        unreachable!()
    }

    fn accept(&mut self, packet: &Packet) {
        self.used += packet.cost;
        self.rounds += 1;
        self.idle = if packet.parts.is_empty() && packet.listed.iter().all(|&i| self.listed[i]) {
            self.idle + 1
        } else {
            0
        };
        for &i in &packet.listed {
            if !self.listed[i] {
                self.listed[i] = true;
                if self.covered[i] == 0 {
                    self.actual[i].coverage = Coverage::Listed;
                    self.actual[i].reason = i18n::ui().ai_manifest_only.into();
                    self.changes.push(i);
                }
            }
        }
        for &(i, p) in &packet.parts {
            if std::mem::replace(&mut self.seen[p], true) {
                continue;
            }
            self.remaining -= 1;
            self.covered[i] += 1;
            let range = &self.prepared.files[i].parts;
            let total = range.len();
            while self.first_unread[i] < range.end && self.seen[self.first_unread[i]] {
                self.first_unread[i] += 1;
            }
            let d = &mut self.actual[i];
            if self.covered[i] == total {
                *d = self.prepared.report[i].clone();
                self.complete += usize::from(d.coverage == Coverage::Full);
            } else {
                d.coverage = Coverage::Partial;
                d.reason = i18n::fmt!(ai_fragments, self.covered[i], total);
            }
            self.changes.push(i);
        }
        while self.first_file < self.covered.len()
            && self.covered[self.first_file] == self.prepared.files[self.first_file].parts.len()
        {
            self.first_file += 1;
        }
    }

    fn finish_reading(&self) -> Next {
        if self.remaining > 0
            && (self.prepared.capacity.is_none() || self.remaining == self.seen.len())
        {
            Next::Fill
        } else {
            Next::Summary
        }
    }

    fn follow(&self, q: Review) -> Result<Next> {
        let bad = i18n::ui().invalid_ai_response;
        let actions = [
            !q.read.is_empty(),
            q.page.is_some(),
            q.search.is_some(),
            q.done,
        ];
        ensure!(
            actions.into_iter().filter(|v| *v).count() <= 1
                && (q.part.is_none() || !q.read.is_empty()),
            bad
        );
        if self.remaining == 0 || self.idle >= 2 {
            return Ok(self.finish_reading());
        }
        if let Some(s) = q.search {
            ensure!(
                (2..=120).contains(&s.trim().len()) && !s.chars().any(char::is_control),
                bad
            );
            return Ok(Next::Search(s));
        }
        if let Some(page) = q.page {
            return Ok(Next::Catalog(page.checked_sub(1).context(bad)?));
        }
        if !q.read.is_empty() {
            ensure!(q.read.len() <= 128, bad);
            let mut ids = vec![];
            let part = q.part.unwrap_or(1).checked_sub(1).context(bad)?;
            for id in q.read {
                let i = id.checked_sub(1).context(bad)?;
                let f = self.prepared.files.get(i).context(bad)?;
                ensure!(self.listed[i] && part < f.parts.len(), bad);
                if !ids.contains(&i) {
                    ids.push(i)
                }
            }
            return Ok(Next::Read(ids, part));
        }
        Ok(self.finish_reading())
    }
    pub fn run(
        &mut self,
        model: &dyn ModelProvider,
        stop: &Stop<'_>,
        notify: &mut impl FnMut(AnalysisProgress),
    ) -> Result<Summary> {
        self.run_with_context(model, stop, notify, None)
    }
    pub fn run_with_context(
        &mut self,
        model: &dyn ModelProvider,
        stop: &Stop<'_>,
        notify: &mut impl FnMut(AnalysisProgress),
        mut lookup: Option<Lookup<'_>>,
    ) -> Result<Summary> {
        ensure!(!self.actual.is_empty(), i18n::ui().ai_incomplete);
        self.changes = (0..self.actual.len()).collect();
        loop {
            check(stop)?;
            let mut packet = self.packet(stop)?;
            ensure!(packet.data.len() <= CHUNK, i18n::ui().ai_incomplete);
            let t = i18n::output_language().catalog();
            let balanced = self.prepared.capacity.is_some();
            let mut seen = std::collections::BTreeSet::new();
            let mut allow = lookup.is_some();
            let response = loop {
                let mut instruction = packet.instruction.to_owned();
                if lookup.is_some() {
                    instruction.push('\n');
                    instruction.push_str(t.ai_output_grounding);
                }
                if lookup.is_some() && balanced {
                    instruction.push_str(t.ai_output_short);
                }
                if allow {
                    instruction.push_str(t.ai_output_repository);
                }
                let response = self
                    .ask(&packet, model, &instruction, stop, notify)
                    .with_context(|| {
                        if let Some(&(i, _)) = packet.parts.first() {
                            format!("{} · {}", i18n::ui().ai_incomplete, self.actual[i].path)
                        } else {
                            i18n::ui().ai_incomplete.to_string()
                        }
                    })?;
                let Ok(Background { repository: key }) = serde_json::from_str(&response.json)
                else {
                    break response;
                };
                ensure!(
                    allow
                        && (2..=200).contains(&key.trim().len())
                        && !key.chars().any(char::is_control),
                    i18n::ui().invalid_ai_response
                );
                if !seen.insert(key.clone()) {
                    allow = false;
                    continue;
                }
                self.progress(
                    AnalysisPhase::Reading,
                    &format!("{} · {key}", i18n::ui().ai_context_read),
                    notify,
                );
                let text = lookup.as_mut().context(i18n::ui().invalid_ai_response)?(&key)?;
                check(stop)?;
                let extra = format!("\n[{} · {}]\n{}\n", t.ai_output_background, key, text);
                packet.data.push_str(&extra);
                // A background lookup cannot count as staged coverage. Keep
                // the staged packet intact for both the response and a retry.
                allow = if balanced {
                    false
                } else {
                    packet.data.len() < CHUNK + 24_000
                };
            };
            let bad = i18n::ui().invalid_ai_response;
            if packet.final_draft {
                let message = render_draft(
                    serde_json::from_str(&response.json).map_err(|_| anyhow::anyhow!(bad))?,
                )?;
                self.accept(&packet);
                ensure!(
                    self.prepared.capacity.is_some() || self.remaining == 0,
                    i18n::ui().ai_incomplete
                );
                for d in &mut self.actual {
                    if d.coverage == Coverage::Pending {
                        d.coverage = Coverage::Skipped;
                        d.reason = i18n::ui().ai_unread.into()
                    }
                }
                self.progress(packet.phase, "", notify);
                return Ok(Summary {
                    message,
                    report: std::mem::take(&mut self.actual),
                    requests: self.requests,
                    tokens: self.tokens,
                });
            }
            let mut premature_draft = false;
            let mut review = match serde_json::from_str::<Review>(&response.json) {
                Ok(v) => v,
                // A model may attempt to finish early. Keep its evidence only.
                Err(_) => {
                    premature_draft = true;
                    let draft: Draft =
                        serde_json::from_str(&response.json).map_err(|_| anyhow::anyhow!(bad))?;
                    Review {
                        notes: render_draft(draft)?,
                        done: true,
                        ..Default::default()
                    }
                }
            };
            let notes = std::mem::take(&mut review.notes);
            ensure!(
                notes.len() <= limits::BODY + 640 && !notes.contains('\0'),
                bad
            );
            if packet.reduce > 0 || !packet.parts.is_empty() {
                ensure!(!notes.trim().is_empty(), bad)
            }
            self.accept(&packet);
            if packet.reduce > 0 {
                self.facts.drain(..packet.reduce);
            }
            if !notes.trim().is_empty() && (packet.reduce > 0 || !packet.parts.is_empty()) {
                self.facts.push_back(notes);
            }
            self.next = match packet.phase {
                AnalysisPhase::Summarizing => Next::Summary,
                AnalysisPhase::Filling if self.remaining > 0 => Next::Fill,
                AnalysisPhase::Filling => Next::Summary,
                _ if premature_draft && self.remaining > 0 => Next::Fill,
                _ => self.follow(review)?,
            };
        }
    }
}
