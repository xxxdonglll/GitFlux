use super::*;
use regex::Regex;
use std::collections::BTreeMap;

fn guid(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("guid: "))
        .filter(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn references(text: &str) -> Result<BTreeSet<String>> {
    let object = Regex::new(r"(?m)^--- !u!\d+ &(-?\d+)")?;
    let link = Regex::new(r"\{fileID:\s*(-?\d+)([^}]*)\}")?;
    let external = Regex::new(r"guid:\s*([0-9a-fA-F]{32})\b")?;
    let mut ids = BTreeSet::new();
    let mut parents = BTreeMap::new();
    let mut children = BTreeSet::new();
    let mut guids = BTreeSet::new();
    let mut owner = 0;
    let mut in_children = false;
    for line in text.lines() {
        if let Some(m) = object.captures(line) {
            owner = m[1].parse::<i64>()?;
            ensure!(
                owner != 0 && ids.insert(owner),
                i18n::fmt!(duplicate_unity_object_id, owner)
            );
        }
        let field = line.trim_start();
        if !field.starts_with('-') {
            in_children = field.starts_with("m_Children:")
        }
        for m in link.captures_iter(line) {
            let target = m[1].parse::<i64>()?;
            if let Some(g) = external.captures(&m[2]) {
                guids.insert(g[1].to_owned());
                continue;
            }
            ensure!(!m[2].contains("guid:"), i18n::ui().invalid_unity_reference);
            if in_children {
                ensure!(
                    children.insert((owner, target)),
                    i18n::fmt!(duplicate_child, target)
                )
            }
            if field.starts_with("m_Father:") {
                parents.insert(owner, target);
            }
        }
    }
    ensure!(!ids.is_empty(), i18n::ui().unknown_unity_scene_object);
    for m in link.captures_iter(text) {
        let id = m[1].parse::<i64>()?;
        ensure!(
            id == 0 || m[2].contains("guid:") || ids.contains(&id),
            i18n::fmt!(cannot_parse_unity_file_id, id)
        );
    }
    for (&id, &parent) in &parents {
        ensure!(
            parent == 0 || children.contains(&(parent, id)),
            i18n::fmt!(parent_child_mismatch, id)
        );
        let mut walk = id;
        let mut seen = BTreeSet::new();
        while let Some(&next) = parents.get(&walk) {
            ensure!(seen.insert(walk), i18n::fmt!(parent_child_cycle, walk));
            walk = next;
        }
    }
    ensure!(
        children.iter().all(|(p, v)| parents.get(v) == Some(p)),
        i18n::ui().missing_parent_reference_for_child
    );
    Ok(guids)
}

pub(super) fn check(
    repo: &Repository,
    input: &Input,
    w: &WriteFile,
    tool: Option<&Path>,
    isolated: bool,
    c: &Cancel,
) -> Result<()> {
    let name = &w.name;
    let merged = std::str::from_utf8(&w.new)?;
    if name.to_ascii_lowercase().ends_with(".meta") {
        let id = guid(merged).context(i18n::ui().invalid_asset_id)?;
        ensure!(
            input
                .objects
                .iter()
                .all(|v| std::str::from_utf8(v).ok().and_then(guid) == Some(id)),
            i18n::fmt!(asset_id_conflict_check, name)
        );
        let asset = safe_path(repo.path(), &name[..name.len() - 5])?;
        ensure!(asset.exists(), i18n::ui().mismatched_asset_and_meta);
        return Ok(());
    }
    let exe = tool
        .filter(|v| {
            v.file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case("UnityYAMLMerge"))
        })
        .context(i18n::ui().unity_merge_required)?;
    let dir = tempfile::tempdir()?;
    for (label, src) in ["base", "local", "remote"].iter().zip(&input.objects) {
        fs::write(dir.path().join(label), src)?;
    }
    run_tool(
        repo,
        exe,
        dir.path(),
        &["merge", "-p", "base", "remote", "local", "merged"],
        isolated,
        c,
    )?;
    let actual = fs::read_to_string(dir.path().join("merged"))?;
    ensure!(
        actual.replace("\r\n", "\n") == merged.replace("\r\n", "\n"),
        i18n::fmt!(ai_and_unity_results_disagree_review, name)
    );
    for id in references(merged)? {
        let paths = repo.git.query(
            &[
                "grep",
                "--cached",
                "-l",
                "-z",
                "-F",
                "-e",
                &format!("guid: {id}"),
                "--",
                "*.meta",
            ],
            c,
            1024 * 1024,
        )?;
        let hits = std::str::from_utf8(&paths)?
            .split_terminator('\0')
            .filter(|p| {
                p.ends_with(".meta")
                    && safe_path(repo.path(), p)
                        .ok()
                        .and_then(|path| fs::read_to_string(path).ok())
                        .is_some_and(|s| guid(&s) == Some(&id))
            })
            .count();
        ensure!(hits == 1, i18n::fmt!(cannot_uniquely_resolve_reference, id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_inconsistent_children_block_the_scene() {
        let s = "--- !u!4 &1\n  m_Children:\n  - {fileID: 2}\n--- !u!4 &2\n  m_Father: {fileID: 1}";
        assert!(references(s).is_ok());
        assert!(references(&s.replace("&2", "&3")).is_err());
        assert!(references(&s.replace("fileID: 1", "fileID: 0")).is_err());
    }
}
