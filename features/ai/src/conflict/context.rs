//! Full input when it fits. Otherwise cover each distinct snapshot in order.
use super::*;
use std::collections::HashMap;

pub(super) fn reread(f: &ConflictText<'_>, id: usize, q: &Query) -> Result<Related> {
    let version = q.version.as_deref().unwrap_or("current");
    let text = match version {
        "current" => f.current,
        "before" => f.stages[0],
        "left" => f.stages[1],
        "right" => f.stages[2],
        _ => anyhow::bail!(i18n::ui().invalid_ai_response),
    };
    let start = q.start.max(1);
    let at = if start == 1 {
        0
    } else {
        text.match_indices('\n')
            .nth(start - 2)
            .context(i18n::ui().line_outside_source)?
            .0
            + 1
    };
    let rest = &text[at..];
    let len = rest.floor_char_boundary(rest.len().min(8192));
    Ok(Related {
        file: id,
        path: format!("{} ({version})", f.path),
        start,
        text: rest[..len].into(),
        editable: false,
        more: len < rest.len(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    part: usize,
    note: String,
}

impl Solver<'_> {
    pub(super) fn context(
        &mut self,
        id: usize,
        f: &ConflictText<'_>,
        parts: &[Part<'_>],
    ) -> Result<String> {
        let cap = self.limit() * 2 / 3;
        ensure!(cap >= 4096, i18n::ui().insufficient_model_context);
        let conflicts = parts.iter().map(|p| &p.block).collect::<Vec<_>>();
        let [before, left, right] = f.stages;
        let versions = [
            ("current", f.current),
            ("before", before),
            ("left", left),
            ("right", right),
        ];
        if versions.iter().map(|(_, s)| s.len()).sum::<usize>() <= cap {
            let full = serde_json::to_string(&json!({"file":id,"path":f.path,"current":f.current,
                "before":before,"left":left,"right":right,"conflicts":conflicts}))?;
            if full.len() <= cap {
                return Ok(full);
            }
        }
        let mut notes = vec![];
        let mut serial = 0;
        for (i, (name, text)) in versions.iter().enumerate() {
            if let Some((base, _)) = versions[..i].iter().find(|(_, s)| s == text) {
                notes.push(json!({"version":name,"same_as":base}));
                continue;
            }
            let mut pos = 0;
            while pos < text.len() {
                check(self.stop)?;
                let mut end = text.floor_char_boundary((pos + cap).min(text.len()));
                serial += 1;
                let data = loop {
                    if end < text.len()
                        && let Some(k) = text[pos..end].rfind('\n')
                        && k > (end - pos) / 2
                    {
                        end = pos + k + 1
                    }
                    let from = text.ceil_char_boundary(pos.saturating_sub(256));
                    let data = serde_json::to_string(
                        &json!({"file":id,"path":f.path,"sides":f.sides,"version":name,
                        "part":serial,"start":pos,"end":end,"overlap":&text[from..pos],"text":&text[pos..end]}),
                    )?;
                    if data.len() <= self.limit() {
                        break data;
                    }
                    ensure!(end - pos > 8, i18n::fmt!(incomplete_file_read, f.path));
                    end = text.floor_char_boundary(pos + (end - pos) / 2);
                };
                (self.progress)(i18n::fmt!(bytes, name, end, text.len(), f.path));
                let n: Note = self
                    .ask(i18n::output_language().catalog().ai_output_read, &data)
                    .with_context(|| i18n::fmt!(incomplete_from_byte, name, pos, f.path))?;
                ensure!(
                    n.part == serial
                        && !n.note.trim().is_empty()
                        && n.note.len() <= 2048
                        && !sensitive(&n.note),
                    i18n::fmt!(segment_unconfirmed_stopped, name, serial, f.path)
                );
                notes.push(json!({"version":name,"start":pos,"end":end,"note":n.note}));
                pos = end;
            }
        }
        let around=parts.iter().map(|p|{
            let start=f.current.ceil_char_boundary(p.span.start.saturating_sub(512));
            let end=f.current.floor_char_boundary((p.span.end+512).min(f.current.len()));
            json!({"prefix":&f.current[start..p.span.start],"suffix":&f.current[p.span.end..end]})
        }).collect::<Vec<_>>();
        let data = serde_json::to_string(
            &json!({"file":id,"path":f.path,"notes":notes,"around":around,"conflicts":conflicts}),
        )?;
        ensure!(
            data.len() <= cap,
            i18n::fmt!(read_in_full_source_and_notes_exceed, f.path)
        );
        Ok(data)
    }
    pub(super) fn check_groups(&mut self, groups: &[Value]) -> Result<()> {
        (self.progress)(i18n::ui().checking_groups.into());
        let all = serde_json::to_string(groups)?;
        if all.len() <= self.limit() {
            return self.review(&all);
        }
        // Avoid quadratic review calls. Inspect each complete batch, then check
        // their interface and dependency notes together before permitting writes.
        let mut notes = Vec::with_capacity(groups.len());
        for (i, group) in groups.iter().enumerate() {
            let n: Note = self.ask(
                i18n::output_language().catalog().ai_output_group_review,
                &serde_json::to_string(&json!({"part":i+1,"group":group}))?,
            )?;
            ensure!(
                n.part == i + 1
                    && !n.note.trim().is_empty()
                    && n.note.len() <= 1024
                    && !sensitive(&n.note),
                i18n::fmt!(consistency_check_failed_for_group, i + 1)
            );
            notes.push(json!({"group":n.part,"note":n.note}));
        }
        self.review(&serde_json::to_string(&notes)?)
    }
}

// Keep references to the same type and its tests together before packing batches.
pub(super) fn order(files: &[ConflictText<'_>], items: &mut [(usize, Vec<Part<'_>>, String)]) {
    let stem = |s: &str| {
        s.rsplit('/')
            .next()
            .unwrap_or_default()
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let mut keys = HashMap::new();
    for (i, _, _) in items.iter() {
        let name = stem(files[*i].path);
        keys.entry(
            name.replace("tests", "")
                .replace("test", "")
                .trim_matches('_')
                .to_owned(),
        )
        .or_insert(*i);
    }
    items.sort_by_cached_key(|(i, _, _)| {
        let f = &files[*i];
        let name = stem(f.path).replace("tests", "").replace("test", "");
        let mut group = keys.get(name.trim_matches('_')).copied().unwrap_or(*i);
        for s in f
            .current
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|s| (3..=80).contains(&s.len()))
        {
            if let Some(other) = keys.get(&s.to_ascii_lowercase()) {
                group = group.min(*other)
            }
        }
        (group, *i)
    });
}
