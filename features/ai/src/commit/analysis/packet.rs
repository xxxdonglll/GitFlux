use super::*;

/// Only packet.data and a fixed instruction cross the provider boundary.
/// All IDs address immutable screened material, never paths supplied by AI.
pub(super) struct Packet {
    pub instruction: &'static str,
    pub phase: AnalysisPhase,
    pub data: String,
    pub parts: Vec<(usize, usize)>,
    pub listed: Vec<usize>,
    pub cost: usize,
    pub reduce: usize,
    pub final_draft: bool,
}
impl Packet {
    fn new(phase: AnalysisPhase) -> Self {
        let t = i18n::output_language().catalog();
        Self {
            phase,
            instruction: match phase {
                AnalysisPhase::Filling | AnalysisPhase::Summarizing => t.ai_output_evidence,
                _ => t.ai_output_lookup,
            },
            data: String::new(),
            parts: vec![],
            listed: vec![],
            cost: 0,
            reduce: 0,
            final_draft: false,
        }
    }
    fn draft(mut self) -> Self {
        self.instruction = i18n::output_language().catalog().ai_output_draft;
        self.final_draft = true;
        self
    }
}

impl Analysis {
    fn budget(&self) -> usize {
        self.prepared
            .capacity
            .unwrap_or(usize::MAX)
            .saturating_sub(self.used)
    }
    fn summary(&self) -> Result<Packet> {
        ensure!(!self.facts.is_empty(), i18n::ui().ai_incomplete);
        ensure!(
            self.remaining == 0 || self.prepared.capacity.is_some(),
            i18n::ui().ai_incomplete
        );
        let mut p = Packet::new(AnalysisPhase::Summarizing);
        for note in &self.facts {
            if p.data.len() + note.len() + 5 > CHUNK {
                break;
            }
            p.data.push_str("\n---\n");
            p.data.push_str(note);
            p.reduce += 1;
        }
        if p.reduce == self.facts.len() {
            return Ok(p.draft());
        }
        ensure!(p.reduce >= 2, i18n::ui().ai_incomplete);
        Ok(p)
    }
    fn context(&self, p: &mut Packet) {
        // Keep recent verified evidence available while following cross-file links.
        for note in self.facts.iter().rev().take(4) {
            if p.data.len() + note.len() + 18 > CHUNK {
                break;
            }
            p.data.push_str("\n[prior notes]\n");
            p.data.push_str(note);
        }
    }
    fn catalog(&self, page: usize, search: Option<&str>, stop: &Stop<'_>) -> Result<Packet> {
        let mut p = Packet::new(AnalysisPhase::Catalog);
        let limit = self
            .prepared
            .capacity
            .map_or(32_000, |c| (c / 3).min(32_000));
        let mut index = 0;
        let mut bytes = 0;
        let mut more = false;
        for (i, f) in self.prepared.files.iter().enumerate() {
            check(stop)?;
            if f.parts.is_empty() {
                continue;
            }
            let hit = if let Some(needle) = search {
                let pos = f
                    .parts
                    .clone()
                    .position(|j| self.prepared.pieces[j].contains(needle));
                if pos.is_none() && !f.info.contains(needle) {
                    continue;
                }
                pos.map_or(String::new(), |n| format!(" match_part={}", n + 1))
            } else {
                String::new()
            };
            let line = format!(
                "id={} parts={} covered={}{} {}\n",
                i + 1,
                f.parts.len(),
                self.covered[i],
                hit,
                f.info
            );
            if bytes > 0 && bytes + line.len() > limit {
                bytes = 0;
                index += 1;
            }
            if index > page {
                more = true;
                break;
            }
            bytes += line.len();
            if index != page {
                continue;
            }
            let charge = if self.listed[i] { 0 } else { line.len() };
            // Leave room to read real changes even after many catalog queries.
            let reserve = if self.remaining == self.seen.len() {
                self.prepared.capacity.map_or(0, |v| v / 2)
            } else {
                0
            };
            if p.cost + charge > self.budget().saturating_sub(reserve)
                || p.data.len() + line.len() > CHUNK - 512
            {
                break;
            }
            p.data.push_str(&line);
            p.listed.push(i);
            p.cost += charge;
        }
        if search.is_none() && p.listed.is_empty() {
            return self.fallback(stop);
        }
        p.data.insert_str(
            0,
            &format!(
                "[catalog page={} more={} search={}]\n",
                page + 1,
                more,
                search.is_some()
            ),
        );
        self.context(&mut p);
        Ok(p)
    }

    fn fallback(&self, stop: &Stop<'_>) -> Result<Packet> {
        if matches!(self.finish_reading(), Next::Fill) {
            self.read(None, 0, stop)
        } else {
            self.summary()
        }
    }

    fn read(&self, ids: Option<&[usize]>, start: usize, stop: &Stop<'_>) -> Result<Packet> {
        let full = self.prepared.capacity.is_none();
        let mut p = Packet::new(if full && ids.is_none() {
            AnalysisPhase::Filling
        } else {
            AnalysisPhase::Reading
        });
        let mut append = |i: usize| -> Result<bool> {
            let f = &self.prepared.files[i];
            let from = self.first_unread[i].max(f.parts.start + start);
            for j in from..f.parts.end {
                check(stop)?;
                if self.seen[j] {
                    continue;
                }
                let text = &self.prepared.pieces[j];
                if text.len() + p.cost > self.budget() {
                    continue;
                }
                let header = format!(
                    "\n[file id={} part={}/{}]\n",
                    i + 1,
                    j - f.parts.start + 1,
                    f.parts.len()
                );
                if p.data.len() + header.len() + text.len() > CHUNK {
                    return Ok(false);
                }
                p.data.push_str(&header);
                p.data.push_str(text);
                p.parts.push((i, j));
                p.cost += text.len();
                if !self.listed[i] && p.listed.last() != Some(&i) {
                    p.listed.push(i);
                }
            }
            Ok(true)
        };
        if let Some(ids) = ids {
            for &i in ids {
                if !append(i)? {
                    break;
                }
            }
        } else {
            for i in self.first_file..self.prepared.files.len() {
                if !append(i)? {
                    break;
                }
            }
        }
        if p.parts.is_empty() {
            if ids.is_some() {
                return self.fallback(stop);
            }
            if full {
                let missing = self
                    .prepared
                    .files
                    .iter()
                    .position(|f| f.parts.clone().any(|j| !self.seen[j]))
                    .context(i18n::ui().ai_incomplete)?;
                bail!(
                    "{} · {}",
                    self.actual[missing].path,
                    i18n::ui().ai_incomplete
                )
            }
            return self.summary();
        }
        self.context(&mut p);
        // Return enough catalog context to request other files after reading.
        if ids.is_some() {
            for (i, f) in self.prepared.files.iter().enumerate() {
                if !self.listed[i]
                    || self.covered[i] == f.parts.len()
                    || p.parts.iter().any(|&(file, _)| file == i)
                {
                    continue;
                }
                let line = format!(
                    "\n[id={} parts={} covered={}] {}",
                    i + 1,
                    f.parts.len(),
                    self.covered[i],
                    f.info
                );
                if p.data.len() + line.len() > CHUNK {
                    break;
                }
                p.data.push_str(&line)
            }
        }
        Ok(p)
    }
    pub(super) fn packet(&self, stop: &Stop<'_>) -> Result<Packet> {
        if self.prepared.capacity.is_some()
            && (self.rounds >= limits::SUMMARY_GROUPS || self.budget() == 0)
        {
            return self.summary();
        }
        if self.prepared.capacity.is_some()
            && self.remaining == self.seen.len()
            && self.rounds + 1 == limits::SUMMARY_GROUPS
        {
            return self.read(None, 0, stop);
        }
        match &self.next {
            Next::Direct => {
                let mut p = Packet::new(AnalysisPhase::Reading);
                for (i, f) in self.prepared.files.iter().enumerate() {
                    for j in f.parts.clone() {
                        p.data.push_str(&self.prepared.pieces[j]);
                        p.parts.push((i, j));
                    }
                }
                p.cost = p.data.len();
                Ok(p.draft())
            }
            Next::Catalog(page) => self.catalog(*page, None, stop),
            Next::Search(s) => self.catalog(0, Some(s), stop),
            Next::Read(ids, start) => self.read(Some(ids), *start, stop),
            Next::Fill => self.read(None, 0, stop),
            Next::Summary => self.summary(),
        }
    }
}
