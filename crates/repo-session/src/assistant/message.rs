//! Git reads a different message file for the current rebase step.
//! Preserve its comments and trailers and refuse to edit a later step.
use super::*;

fn is_heading(line: &str) -> bool {
    i18n::Language::ALL
        .iter()
        .any(|lang| lang.catalog().ai_output_heading == line)
}

/// Merge new entries ahead of the final trailer paragraph and Git's conflict list.
pub fn append_resolutions(original: &str, entries: &[String]) -> String {
    let mut added = Vec::new();
    let existing: BTreeSet<_> = original.lines().collect();
    for entry in entries {
        if !existing.contains(entry.as_str()) && !added.contains(entry) {
            added.push(entry.clone());
        }
    }
    if added.is_empty() {
        return original.to_owned();
    }
    let (body, comments) = split_comments(original);
    let trimmed = body.trim_end();
    let mut pos = trimmed.len();
    if let Some((_, last)) = trimmed.rsplit_once("\n\n")
        && last.lines().all(|l| {
            l.starts_with([' ', '\t'])
                || l.split_once(':').is_some_and(|(key, _)| {
                    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        })
    {
        pos -= last.len();
    }
    let (before, trailers) = trimmed.split_at(pos);
    let mut result = before.trim_end().to_owned();
    if !before.lines().any(is_heading) {
        if !result.is_empty() {
            result.push_str("\n\n");
        }
        result.push_str(i18n::output_language().catalog().ai_output_heading);
    }
    result.push('\n');
    result.push_str(&added.join("\n"));
    if !trailers.is_empty() {
        result.push_str("\n\n");
        result.push_str(trailers);
    }
    if !comments.is_empty() {
        result.push_str("\n\n");
        result.push_str(comments);
    }
    if original.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// The generated title/body may replace the previous draft, but the applied
/// conflict records are local metadata and were never sent to the generator.
pub fn preserve_resolutions(generated: &str, draft: &str) -> String {
    let entries: Vec<_> = draft
        .lines()
        .skip_while(|line| !is_heading(line))
        .skip(1)
        .take_while(|line| line.starts_with("- "))
        .map(str::to_owned)
        .collect();
    append_resolutions(generated, &entries)
}

fn split_comments(text: &str) -> (&str, &str) {
    let mut end = text.len();
    for line in text.split_inclusive('\n').rev() {
        if !line.starts_with('#') && !line.trim().is_empty() {
            break;
        }
        end -= line.len();
    }
    (text[..end].trim_end(), text[end..].trim_start())
}

#[derive(Clone, PartialEq, Eq)]
pub struct PendingMessage {
    operation: String,
    target: String,
    raw: Option<String>,
}

fn message_file(operation: &str) -> &'static str {
    if operation == "rebase" {
        "rebase-merge/message"
    } else {
        "MERGE_MSG"
    }
}

fn load(repo: &Repository, name: &str) -> Result<String> {
    let path = safe_path(repo.git.git_dir(), name)?;
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limits::MESSAGE_BYTES as u64,
        i18n::ui().invalid_git_operation_file
    );
    let text = fs::read_to_string(path)?;
    ensure!(
        !text.contains('\0'),
        i18n::ui().malformed_git_operation_file
    );
    Ok(text)
}

impl PendingMessage {
    pub(super) fn capture(repo: &Repository, status: &Status) -> Result<Option<Self>> {
        let Some(operation) = &status.operation else {
            return Ok(None);
        };
        let marker = match operation.as_str() {
            "merge" => "MERGE_HEAD",
            "rebase" => "REBASE_HEAD",
            "cherry-pick" => "CHERRY_PICK_HEAD",
            "revert" => "REVERT_HEAD",
            _ => bail!(i18n::ui().unsupported_git_operation),
        };
        let target = load(repo, marker)?;
        ensure!(!target.trim().is_empty() && target.lines().all(|s| matches!(s.len(),40|64) && s.bytes().all(|c| c.is_ascii_hexdigit())), i18n::ui().cannot_verify_git_target);
        let raw = load(repo, message_file(operation)).ok();
        Ok(Some(Self {
            operation: operation.clone(),
            target,
            raw,
        }))
    }
    pub fn text(&self) -> &str {
        split_comments(self.raw.as_deref().unwrap_or_default()).0
    }
    fn save(&self, repo: &Repository, status: &Status, text: &str) -> Result<()> {
        ensure!(
            self.raw.is_some()
                && !text.trim().is_empty()
                && text.len() <= limits::MESSAGE_BYTES
                && !text.contains('\0'),
            i18n::ui().cannot_safely_write_this_commit_message
        );
        let file = safe_path(repo.git.git_dir(), message_file(&self.operation))?;
        let mut temp = tempfile::NamedTempFile::new_in(
            file.parent().context(i18n::ui().ai_snapshot_changed)?,
        )?;
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
        ensure!(
            Self::capture(repo, status)?.as_ref() == Some(self),
            i18n::ui().ai_snapshot_changed
        );
        temp.persist(file)?;
        Ok(())
    }
    pub(super) fn append(
        &self,
        repo: &Repository,
        status: &Status,
        entries: &[String],
    ) -> Result<()> {
        let raw = self.raw.as_ref().context(i18n::ui().message_unsupported)?;
        self.save(repo, status, &append_resolutions(raw, entries))
    }
}

impl Repository {
    pub fn resolution_message(&self, status: &Status) -> Option<PendingMessage> {
        if status.conflicts > 0 {
            return None;
        }
        PendingMessage::capture(self, status)
            .ok()
            .flatten()
            .filter(|msg| msg.text().lines().any(is_heading))
    }

    pub fn continue_with_message(
        &self,
        expected: &Status,
        message: &PendingMessage,
        edited: &str,
    ) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let current = self.tracked()?;
        ensure!(
            expected.same_commit_target(&current)
                && self.resolution_message(&current).as_ref() == Some(message),
            i18n::ui().ai_snapshot_changed
        );
        let action = Action::Continue(message.operation.clone());
        self.verify_operation(&action)?;
        if edited != message.text() {
            let comments = split_comments(
                message
                    .raw
                    .as_deref()
                    .context(i18n::ui().ai_snapshot_changed)?,
            )
            .1;
            ensure!(!edited.trim().is_empty(), i18n::ui().enter_a_commit_message);
            message.save(
                self,
                &current,
                &format!("{}\n\n{}", edited.trim_end(), comments),
            )?;
        }
        let result = self.execute_with_pull(&action);
        self.clear_previews();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::append_resolutions;
    #[test]
    fn english_notes_survive_a_language_change() {
        let notes = vec!["- path — Merged both changes".into()];
        let message = i18n::with_output(i18n::Language::English, || {
            append_resolutions("Fix", &notes)
        });
        assert!(message.contains("Conflict resolution"));
        assert_eq!(append_resolutions(&message, &notes), message);
        assert!(super::preserve_resolutions("新标题", &message).contains(&notes[0]));
    }
    #[test]
    fn keep_existing_message_and_trailers_without_duplicate_entries() {
        let initial =
            "标题\n\n手写正文\n\nSigned-off-by: QA <qa@example.invalid>\n\n# Conflicts:\n#\tapp\n";
        let entries = vec!["- app　保留双方行为".into()];
        let combined = append_resolutions(initial, &entries);
        assert_eq!(
            combined,
            "标题\n\n手写正文\n\n冲突解决\n- app　保留双方行为\n\nSigned-off-by: QA <qa@example.invalid>\n\n# Conflicts:\n#\tapp\n"
        );
        assert_eq!(append_resolutions(&combined, &entries), combined);
        assert_eq!(
            super::preserve_resolutions("新的标题", &combined),
            "新的标题\n\n冲突解决\n- app　保留双方行为"
        );
        let more = append_resolutions(&combined, &["- lib　合入检查".into()]);
        assert_eq!(more.matches("冲突解决").count(), 1);
        assert!(more.contains("保留双方行为\n- lib　合入检查\n\nSigned-off-by"));
    }
}
