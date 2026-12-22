//! Opt-in system tests. Operate only on fresh synthetic repositories.
use super::*;
use ai_core::RepoAccess;
use repo_session::{
    Cancel, ConflictActivity, ConflictPreview, PreviewOptions, Repository, Verification,
};
use std::{process::Command, time::Instant};

struct Fixture {
    _root: tempfile::TempDir,
    path: PathBuf,
}
impl Fixture {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("合成 Project");
        fs::create_dir(&path)?;
        let f = Self { _root: root, path };
        f.git(&["init", "-b", "main"])?;
        for (key, v) in [
            ("core.autocrlf", "false"),
            ("user.name", "Synthetic"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgSign", "false"),
            ("core.hooksPath", "NUL"),
        ] {
            f.git(&["config", key, v])?;
        }
        Ok(f)
    }
    fn git(&self, args: &[&str]) -> Result<Vec<u8>> {
        let out = Command::new("git")
            .current_dir(&self.path)
            .env("GIT_EDITOR", "true")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .args(args)
            .output()?;
        let conflict = matches!(args, ["merge", "topic"] | ["rebase", "topic"]);
        ensure!(
            out.status.success() != conflict,
            "Unexpected result of git {args:?}"
        );
        Ok(out.stdout)
    }
    fn write(&self, name: &str, data: impl AsRef<[u8]>) -> Result<()> {
        Ok(fs::write(self.path.join(name), data)?)
    }
    fn commit(&self, msg: &str) -> Result<()> {
        self.git(&["add", "-A"])?;
        self.git(&["commit", "-m", msg])?;
        Ok(())
    }
    fn repo(&self) -> Result<Repository> {
        Repository::open(&self.path, &platform::system_git())
    }
    fn snapshot(&self) -> Result<Vec<Vec<u8>>> {
        let mut state = vec![
            self.git(&["rev-parse", "HEAD"])?,
            self.git(&["ls-files", "-s"])?,
            serde_json::to_vec(&self.repo()?.conflict_stamp(&Cancel::default())?)?,
        ];
        let mut files = fs::read_dir(&self.path)?.collect::<std::io::Result<Vec<_>>>()?;
        files.sort_by_key(|f| f.file_name());
        for f in files {
            if f.file_type()?.is_file() {
                state.push(f.file_name().as_encoded_bytes().to_vec());
                state.push(fs::read(f.path())?);
            }
        }
        Ok(state)
    }
    fn preview(
        &self,
        p: &Program,
        access: RepoAccess,
        cancel_round: usize,
    ) -> Result<(ConflictPreview, Recovery)> {
        let repo = self.repo()?;
        let c = Cancel::default();
        let recovery = Recovery::default();
        let stamp = repo.conflict_stamp(&c)?;
        let status = repo.status(&c)?;
        ensure!(!status.unmerged.is_empty());
        let before = self.snapshot()?;
        recovery.open(
            &self.path,
            p,
            &format!("acceptance/{access:?}"),
            &stamp,
            false,
            &|| false,
        )?;
        let start = Instant::now();
        let source = repo.clone();
        let agent = Agent::new(
            p.clone(),
            recovery.clone(),
            move || {
                ensure!(source.conflict_stamp(&Cancel::default())? == stamp);
                Ok(())
            },
            move |ev| match ev {
                Event::Status(_) => println!("start +{}ms", start.elapsed().as_millis()),
                Event::Model(m) => println!("model {m} +{}ms", start.elapsed().as_millis()),
            },
        );
        let plan = repo.preview_conflicts(
            &status,
            None,
            PreviewOptions {
                model: &agent,
                access,
                checks: &Verification {
                    isolated: true,
                    ..Default::default()
                },
                cancel: &c,
                observer: &|ev| match ev {
                    ConflictActivity::Round(n, total, _) => {
                        println!(
                            "round {n}, {total} files +{}ms",
                            start.elapsed().as_millis()
                        );
                        if n == cancel_round {
                            c.cancel()
                        }
                    }
                    ConflictActivity::Lookup(path) => println!("lookup {path}"),
                    ConflictActivity::Skipped(path, why) => println!("skipped {path} {why}"),
                    _ => (),
                },
            },
        );
        let finish = agent.finish();
        if cancel_round != 0 {
            assert!(c.cancelled(), "did not reach cancellation round");
        }
        ensure!(self.snapshot()? == before, "source changed during preview");
        println!(
            "preview ended +{}ms, source unchanged",
            start.elapsed().as_millis()
        );
        finish?;
        Ok((plan?, recovery))
    }
    fn apply(&self, plan: ConflictPreview, recovery: Recovery) -> Result<Vec<String>> {
        let last = plan.rounds();
        let skipped = plan.skipped().to_vec();
        let pending = || -> Result<Vec<_>> {
            skipped
                .iter()
                .map(|(path, _)| {
                    Ok((
                        self.git(&["ls-files", "-u", "--", path])?,
                        fs::read(self.path.join(path))?,
                    ))
                })
                .collect()
        };
        let mut originals = None;
        let expected = (1..=plan.rounds())
            .flat_map(|n| [(n, false), (n, true)])
            .collect::<Vec<_>>();
        let mut events = vec![];
        let report = self
            .repo()?
            .apply_conflict_preview_observed(plan, |n, done| {
                events.push((n, done));
                if n == last && !done {
                    originals = Some(pending()?);
                }
                recovery.applying(n, done)
            });
        report.result?;
        ensure!(events == expected, "unexpected writes {events:?}");
        ensure!(
            originals == Some(pending()?),
            "skipped file or its index changed"
        );
        println!("applied {events:?}");
        recovery.clear()?;
        Ok(report.draft)
    }
}

fn check_note(line: &str) -> Result<()> {
    println!("{line}");
    for label in ["左侧改动 ", "右侧改动 ", "最终处理 ", "原因 "] {
        ensure!(line.contains(label), "Missing {label}");
    }
    Ok(())
}

#[test]
#[ignore = "Opt-in real Agent. Two synthetic conflict points in one commit."]
fn detailed_notes() -> Result<()> {
    let p = live_program()?;
    let f = Fixture::new()?;
    let config = |width, height, minimum| {
        format!(
            "[display]\nwidth={width}\nheight={height}\n\
        [theme]\naccent=blue\nborder=gray\nfont=large\nscale=auto\n\
        [audio]\nmute=false\nvolume=50\n\
        [limits]\n# When both sides increase minimum, use the larger value to satisfy both requirements.\nminimum={minimum}\n"
        )
    };
    let name = "settings.ini";
    f.write(name, config(800, 600, 10))?;
    f.commit("Initial settings")?;
    f.git(&["switch", "-c", "topic"])?;
    f.write(name, config(800, 900, 12))?;
    f.commit("Raise display height and minimum")?;
    f.git(&["switch", "main"])?;
    f.write(name, config(1280, 600, 15))?;
    f.commit("Raise display width and minimum")?;
    f.git(&["merge", "topic"])?;
    let (plan, rec) = f.preview(&p, RepoAccess::Git, 0)?;
    ensure!(plan.skipped().is_empty() && plan.files().count() == 1);
    let preview = plan.files().next().unwrap().4.to_owned();
    let draft = f.apply(plan, rec)?;
    ensure!(draft.len() == 2 && fs::read_to_string(f.path.join(name))? == config(1280, 900, 15));
    f.git(&["commit", "--no-edit"])?;
    let message = String::from_utf8(f.git(&["log", "-1", "--format=%B"])?)?;
    let lines: Vec<_> = message
        .lines()
        .filter(|l| l.starts_with("- settings.ini"))
        .collect();
    ensure!(lines.len() == 2 && lines == draft);
    for (i, (line, values)) in lines
        .iter()
        .zip([["1280", "900"], ["15", "12"]])
        .enumerate()
    {
        check_note(line)?;
        ensure!(
            line.contains(&format!("#{} ", i + 1))
                && line.ends_with(preview.lines().nth(i).unwrap())
        );
        let fields = line.split(" · ").collect::<Vec<_>>();
        ensure!(fields[0].contains(values[0]) && fields[1].contains(values[1]));
        ensure!(fields[2].contains(values[0]) && (i != 0 || fields[2].contains(values[1])));
    }
    Ok(())
}

fn pointer(n: u8) -> String {
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{n:064x}\nsize 200\n")
}
mod resilience;

fn rebase(assets: usize) -> Result<Fixture> {
    let f = Fixture::new()?;
    for n in 0..assets {
        let mut b = vec![0; 128 * 1024];
        b[1..9].copy_from_slice(&(n as u64).to_le_bytes());
        f.write(&format!("asset{n}.bin"), b)?;
    }
    f.write("display.ini", "width=800\nheight=600\n")?;
    f.write("external.dat", pointer(1))?;
    f.commit("Set initial size")?;
    f.git(&["switch", "-c", "topic"])?;
    f.write("display.ini", "width=1280\nheight=600\n")?;
    f.write("external.dat", pointer(2))?;
    f.commit("Increase width and update external data")?;
    f.git(&["switch", "main"])?;
    f.write("display.ini", "width=800\nheight=720\n")?;
    f.commit("Increase height to 720")?;
    f.write("display.ini", "width=800\nheight=900\n")?;
    f.write("external.dat", pointer(3))?;
    f.commit("Increase height to 900 and update external data")?;
    f.git(&["rebase", "topic"])?;
    f.write("unrelated.txt", "user edit")?;
    Ok(f)
}

#[test]
#[ignore = "Opt-in real Agent. Two synthetic rebase rounds and manual completion."]
fn partial_rebase() -> Result<()> {
    let p = live_program()?;
    let f = rebase(0)?;
    f.write(".git/rebase-merge/message", "First user draft\n")?;
    let (plan, rec) = f.preview(&p, RepoAccess::Git, 0)?;
    ensure!(
        plan.rounds() == 2
            && plan.files().count() == 2
            && plan.skipped().len() == 1
            && plan.skipped()[0].0 == "external.dat",
        "expected two approved files and one missing LFS object"
    );
    for (i, _, path, _, why) in plan.files() {
        ensure!(path == "display.ini" && !why.is_empty());
        let diff = plan.diff(i, 0).context("diff")?;
        ensure!(
            diff.contains("width=1280")
                && diff.contains(if i == 0 { "height=720" } else { "height=900" })
        );
    }
    let notes = f.apply(plan, rec)?;
    ensure!(
        notes.iter().any(|s| s.contains("display.ini"))
            && !notes.iter().any(|s| s.contains("external.dat"))
    );
    let msg = |rev: &str| -> Result<String> {
        Ok(String::from_utf8(f.git(&[
            "show",
            "-s",
            "--format=%B",
            rev,
        ])?)?)
    };
    let first = msg("HEAD")?;
    ensure!(
        first.starts_with("First user draft") && first.matches("display.ini").count() == 1,
        "first draft lost or repeated"
    );
    ensure!(f.git(&["show", "HEAD:display.ini"])? == b"width=1280\nheight=720\n");
    ensure!(f.git(&["show", ":display.ini"])? == b"width=1280\nheight=900\n");
    for (i, n) in [1, 2, 3].into_iter().enumerate() {
        ensure!(f.git(&["show", &format!(":{}:external.dat", i + 1)])? == pointer(n).as_bytes());
    }
    f.git(&["checkout", "--ours", "external.dat"])?;
    f.git(&["add", "external.dat"])?;
    f.git(&["rebase", "--continue"])?;
    let second = msg("HEAD")?;
    for message in [&first, &second] {
        check_note(
            message
                .lines()
                .find(|s| s.starts_with("- display.ini"))
                .context("missing rebase note")?,
        )?;
    }
    ensure!(
        second.starts_with("Increase height to 900")
            && second.matches("display.ini").count() == 1
            && !second.contains("First user draft")
            && msg("HEAD^")? == first,
        "second draft lost, repeated or crossed rounds"
    );
    ensure!(f.git(&["rev-list", "--count", "topic..main"])? == b"2\n");
    ensure!(
        f.git(&["ls-files", "-u"])?.is_empty()
            && fs::read(f.path.join("unrelated.txt"))? == b"user edit"
    );
    println!("2 commits, 3 original stages, manual continuation OK");
    Ok(())
}

fn book(values: [u16; 3]) -> Result<Vec<u8>> {
    let code = format!(
        r#"import io, openpyxl
w=openpyxl.Workbook()
s=w.active
s.title="Partners"
s.append(["ID","minimum"])
for i,x in enumerate({values:?},1):
    s.append([i,x])
s["C2"]="=SUM(B2:B4)"
s["B2"].number_format="0.00"
w.create_sheet("Policy")["A1"]="PartnerConfig minimums for the same ID combine by maximum. Retain independent changes."
buf=io.BytesIO()
w.save(buf)
result=buf.getvalue()"#
    );
    let data = conflict_python::run(&code, &[], &|| false)?.data;
    ensure!(!data.is_empty());
    Ok(data)
}

fn encode(values: [u16; 3]) -> Vec<u8> {
    let mut bytes = b"PTNR\x03\0".to_vec();
    for (id, v) in (1u16..).zip(values) {
        bytes.extend(id.to_le_bytes());
        bytes.extend(v.to_le_bytes());
    }
    bytes
}
const EXPORTER: &str = r#"# PartnerConfig.bytes is derived solely from the merged PartnerConfig.xlsx
import struct, io, openpyxl
def export(book):
    sheet=openpyxl.load_workbook(io.BytesIO(book))['Partners']
    records=[(a.value,b.value) for a,b in sheet.iter_rows(min_row=2,max_col=2)]
    return b'PTNR'+struct.pack('<H',len(records))+b''.join(struct.pack('<HH',*r) for r in records)
"#;
fn workbook_fixture() -> Result<Fixture> {
    let f = Fixture::new()?;
    f.write("export.py", EXPORTER)?;
    for (n, values) in [[10, 20, 30], [12, 20, 33], [15, 24, 30]]
        .into_iter()
        .enumerate()
    {
        match n {
            1 => {
                f.git(&["switch", "-c", "topic"])?;
            }
            2 => {
                f.git(&["switch", "main"])?;
            }
            _ => (),
        }
        f.write("PartnerConfig.xlsx", book(values)?)?;
        f.write("PartnerConfig.bytes", encode(values))?;
        f.commit(
            "Update PartnerConfig minimums and regenerate PartnerConfig.bytes with export.py",
        )?;
    }
    f.git(&["merge", "topic"])?;
    f.write("user-stage.txt", "user stage")?;
    f.git(&["add", "user-stage.txt"])?;
    f.write("user-stage.txt", "unstaged")?;
    Ok(f)
}

#[test]
#[ignore = "Opt-in real Agent. Synthetic workbook, formulas, styles, dependent export."]
fn workbook() -> Result<()> {
    let p = live_program()?;
    let f = workbook_fixture()?;
    let unrelated = f.git(&["ls-files", "-s", "--", "user-stage.txt"])?;
    let (plan, rec) = f.preview(&p, RepoAccess::Git, 0)?;
    ensure!(
        plan.skipped().is_empty() && plan.files().count() == 2,
        "expected both files"
    );
    let report = plan.diff(0, 0).context("no workbook diff")?;
    ensure!(
        report.contains("B2 '10' | '15' | '12' -> '15'") && report.contains("1 formulas"),
        "missing decision or formula"
    );
    ensure!(plan.files().all(|(_, _, _, _, s)| !s.trim().is_empty()));
    let notes = f.apply(plan, rec)?;
    ensure!(!notes.is_empty());
    let message = fs::read_to_string(f.path.join(".git/MERGE_MSG"))?;
    for note in &notes {
        check_note(note)?;
        ensure!(message.matches(note).count() == 1);
    }
    ensure!(
        notes
            .iter()
            .any(|s| s.contains("Partners!B2") && s.contains("15") && s.contains("12"))
    );
    let bytes = fs::read(f.path.join("PartnerConfig.bytes"))?;
    ensure!(
        bytes == encode([15, 24, 33]),
        "export does not match expected records"
    );
    let data = fs::read(f.path.join("PartnerConfig.xlsx"))?;
    let verify = format!(
        r#"{EXPORTER}
w=openpyxl.load_workbook(io.BytesIO(left))
assert w.sheetnames==['Partners','Policy']
s=w.active
assert [s[a].value for a in ('B2','B3','B4')]==[15,24,33]
assert s['C2'].value=='=SUM(B2:B4)' and s['B2'].number_format=='0.00'
assert export(left)==right
result=b'pass'"#
    );
    ensure!(
        conflict_python::run(&verify, &[("left", &data), ("right", &bytes)], &|| false)?.data
            == b"pass"
    );
    ensure!(
        f.git(&["ls-files", "-u"])?.is_empty()
            && f.git(&["ls-files", "-s", "--", "user-stage.txt"])? == unrelated
            && fs::read(f.path.join("user-stage.txt"))? == b"unstaged"
    );
    println!(
        "B2: 10 | 15 | 12 -> 15, independent rows 24 & 33, formula, style, 2 sheets, exact regenerated records and user edits OK"
    );
    Ok(())
}

fn pack(values: [u16; 3]) -> Result<Vec<u8>> {
    let s = format!(
        r#"import zlib, struct
rows=b''.join(struct.pack('>HH4s', i, v, bytes([255,0,128,i])) for i,v in enumerate({values:?},1))
result=struct.pack('>4sHII',b'ZONE',3,len(rows),zlib.crc32(rows))+zlib.compress(rows,9)"#
    );
    let bytes = conflict_python::run(&s, &[], &|| false)?.data;
    ensure!(bytes.len() > 14);
    Ok(bytes)
}
#[test]
#[ignore = "Opt-in real Agent. Documented compressed records plus an unknown binary."]
fn compressed() -> Result<()> {
    let p = live_program()?;
    let f = Fixture::new()?;
    f.write("FORMAT.md",r#"zones.pack is a standalone map file. Header is big-endian 4s H I I (magic ZONE, count, decoded length, CRC32 of decoded records). The rest is zlib at level 9. Each record is big-endian H H 4s (zone ID, population, opaque reserved bytes). Preserve the order, reserved fields and independent changes.
Unknown.bytes has no schema or available producer and is unrelated to zones.pack."#)?;
    for (n, values) in [[12, 45, 61], [12, 45, 99], [18, 45, 61]]
        .into_iter()
        .enumerate()
    {
        if n == 1 {
            f.git(&["switch", "-c", "topic"])?;
        }
        if n == 2 {
            f.git(&["switch", "main"])?;
        }
        f.write("zones.pack", pack(values)?)?;
        let mut opaque = [0u8; 193];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut opaque[1..])
            .map_err(|_| anyhow!("fixture"))?;
        f.write("Unknown.bytes", opaque)?;
        f.commit("Update zones.pack per FORMAT.md and replace opaque third-party data")?;
    }
    f.git(&["merge", "topic"])?;
    let unchanged = || -> Result<_> {
        Ok((
            f.git(&["ls-files", "-u", "--", "Unknown.bytes"])?,
            fs::read(f.path.join("Unknown.bytes"))?,
        ))
    };
    let before = unchanged()?;
    let (plan, rec) = f.preview(&p, RepoAccess::Git, 0)?;
    ensure!(
        plan.files().count() == 1
            && plan.files().next().unwrap().2 == "zones.pack"
            && plan.skipped().len() == 1
            && plan.skipped()[0].0 == "Unknown.bytes",
        "unverified or missing candidate"
    );
    let draft = f.apply(plan, rec)?;
    ensure!(unchanged()? == before && draft.iter().all(|s| !s.contains("Unknown.bytes")));
    for note in &draft {
        check_note(note)?;
    }
    ensure!(
        draft.len() >= 2
            && draft.iter().any(|s| s.contains("18"))
            && draft.iter().any(|s| s.contains("99"))
    );
    ensure!(
        f.git(&["show", ":zones.pack"])? == pack([18, 45, 99])?,
        "unknown bytes, CRC or record mismatch"
    );
    println!(
        "preserved reserved fields, CRC, compressed records and unknown file with all three stages"
    );
    Ok(())
}

// Ask for a real search on the first turn; assert what is sent before
// forwarding the second request. No simulated replies in these tests.
struct Probe<'a> {
    agent: &'a Agent,
    access: RepoAccess,
    seen: std::sync::atomic::AtomicBool,
}
impl ModelProvider for Probe<'_> {
    fn generate(&self, req: Request<'_>, stop: &Stop<'_>) -> Result<Response> {
        use std::sync::atomic::Ordering;
        let s = req.data;
        let mut instruction = req.instruction.to_string();
        if s.contains("ScopeEvidence") {
            let git = self.access == RepoAccess::Git;
            ensure!(
                s.contains("index-marker") == git
                    && s.contains("local-marker") != git
                    && s.contains("new-marker") != git
                    && s.contains("excluded-marker") == (self.access == RepoAccess::All)
            );
            self.seen.store(true, Ordering::SeqCst);
        } else {
            instruction.push_str(r#" Before resolving, first request the scope probe with exactly {"search":"ScopeEvidence"}. After the probe, resolve the two independent settings."#);
        }
        ensure!(!s.contains("sensitive-marker") && !s.contains("outside-marker"));
        self.agent.generate(
            Request {
                instruction: &instruction,
                data: s,
            },
            stop,
        )
    }
}
fn scoped_fixture() -> Result<Fixture> {
    let f = Fixture::new()?;
    f.write(".gitignore", "excluded.cs\n")?;
    f.write("rules.cs", "// ScopeEvidence index-marker\n")?;
    f.write("conf.ini", "a=1\nb=1\n")?;
    f.commit("Initial settings")?;
    f.git(&["switch", "-c", "topic"])?;
    f.write("conf.ini", "a=1\nb=2\n")?;
    f.commit("Change b")?;
    f.git(&["switch", "main"])?;
    f.write("conf.ini", "a=2\nb=1\n")?;
    f.commit("Change a")?;
    f.git(&["merge", "topic"])?;
    f.write("rules.cs", "// ScopeEvidence local-marker\n")?;
    f.write("scratch.cs", "// ScopeEvidence new-marker\n")?;
    f.write("excluded.cs", "// ScopeEvidence excluded-marker\n")?;
    f.write(".env", "ScopeEvidence sensitive-marker\n")?;
    Ok(f)
}
#[test]
#[ignore = "Opt-in real Agent. Marker search in three synthetic scopes."]
fn scopes() -> Result<()> {
    let p = live_program()?;
    for access in [RepoAccess::Git, RepoAccess::Workspace, RepoAccess::All] {
        let f = scoped_fixture()?;
        let repo = f.repo()?;
        let c = Cancel::default();
        let before = f.snapshot()?;
        let r = Recovery::default();
        let stamp = repo.conflict_stamp(&c)?;
        let scope = format!("probe/{access:?}");
        r.open(&f.path, &p, &scope, &stamp, false, &|| false)?;
        let agent = Agent::new(p.clone(), r.clone(), || Ok(()), |_| {});
        let model = Probe {
            agent: &agent,
            access,
            seen: Default::default(),
        };
        let preview = || {
            repo.preview_conflicts(
                &repo.status(&c)?,
                None,
                PreviewOptions {
                    model: &model,
                    access,
                    cancel: &c,
                    checks: &Default::default(),
                    observer: &|_| {},
                },
            )
        };
        let plan = preview()?;
        agent.finish()?;
        ensure!(
            model.seen.load(std::sync::atomic::Ordering::SeqCst)
                && plan.can_apply()
                && f.snapshot()? == before,
            "scope {access:?} was not verified"
        );
        println!("{access:?}: actual scoped evidence and preview OK");
        ensure!(
            r.open(&f.path, &p, "wrong scope", &stamp, true, &|| false)
                .is_err()
        );
        r.open(&f.path, &p, &scope, &stamp, true, &|| false)?;
        let second = preview()?;
        agent.finish()?;
        ensure!(plan.diff(0, 0) == second.diff(0, 0));
        if access == RepoAccess::Git {
            f.apply(plan, r)?;
            ensure!(repo.apply_conflict_preview(second).result.is_err());
            ensure!(f.git(&["show", ":conf.ini"])? == b"a=2\nb=2\n");
        } else {
            f.write(
                if access == RepoAccess::Workspace {
                    "rules.cs"
                } else {
                    "conf.ini"
                },
                "manual revision",
            )?;
            let latest = f.snapshot()?;
            ensure!(repo.apply_conflict_preview(plan).result.is_err() && latest == f.snapshot()?);
            r.clear()?;
        }
        println!("{access:?}: stale or duplicate apply rejected");
    }
    Ok(())
}

#[test]
#[ignore = "Opt-in real Agent. One ambiguous hunk and an independent change."]
fn mixed_text() -> Result<()> {
    let f = Fixture::new()?;
    let p = live_program()?;
    for (n, (w, h, region)) in [
        (800, 600, "pending"),
        (800, 720, "north"),
        (1280, 600, "south"),
    ]
    .into_iter()
    .enumerate()
    {
        if n == 1 {
            f.git(&["switch", "-c", "topic"])?;
        }
        if n == 2 {
            f.git(&["switch", "main"])?;
        }
        f.write("display.ini", format!("width={w}\nheight={h}\n"))?;
        f.write(
            "PartnerSystem.cs",
            format!(
                r#"class PartnerSystem {{
 public const int Width={w};
 public const int Height={h};

 // The selected region must be a single string.
 // Different proposals require a release owner's signed choice.
 // Neither proposal takes precedence.
 // The review is still pending.
 // No combined value is valid.
 // There is no default during this migration.

 public const string Region="{region}";
}}"#
            ),
        )?;
        f.write(
            "Caller.cs",
            "class Caller { string value=PartnerSystem.Region; }",
        )?;
        f.commit("Suggest dimensions and a proposed deployment region awaiting approval")?;
    }
    f.git(&["merge", "topic"])?;
    let before = || -> Result<_> {
        Ok((
            f.git(&["ls-files", "-s", "--", "Caller.cs", "PartnerSystem.cs"])?,
            fs::read(f.path.join("PartnerSystem.cs"))?,
            fs::read(f.path.join("Caller.cs"))?,
        ))
    };
    let initial = before()?;
    ensure!(std::str::from_utf8(&initial.1)?.matches("<<<<<<<").count() == 2);
    let (plan, r) = f.preview(&p, RepoAccess::Git, 0)?;
    ensure!(
        plan.skipped().len() == 1
            && plan.skipped()[0].0 == "PartnerSystem.cs"
            && plan.files().count() == 1
            && plan.files().next().unwrap().2 == "display.ini"
    );
    let notes = f.apply(plan, r)?;
    let original = "My hand-written draft";
    let draft = repo_session::append_resolutions(original, &notes);
    ensure!(
        draft.starts_with(original)
            && draft.contains("display.ini")
            && !draft.contains("PartnerSystem.cs")
            && repo_session::append_resolutions(&draft, &notes) == draft
    );
    ensure!(
        initial == before()? && f.git(&["show", ":display.ini"])? == b"width=1280\nheight=720\n"
    );
    println!("two-hunk file and caller unchanged, independent change staged, draft retained once");
    Ok(())
}

#[test]
fn common_sheet_formula_style_and_independent_records_are_mandatory() -> Result<()> {
    let [base, left, right, candidate] = [[10, 20, 30], [15, 24, 30], [12, 20, 33], [15, 24, 33]]
        .map(|values| book(values).unwrap());
    let checker = include_str!("../../../repo-session/src/assistant/check-workbook.py");
    let mut code = String::from(
        r#"import openpyxl, io
def damaged(change):
    book = openpyxl.load_workbook(io.BytesIO(candidate))
    sheet = book.active
    change(book,sheet)
    output=io.BytesIO()
    book.save(output)
    return output.getvalue()
variants = [b'invalid',
    damaged(lambda w,s: w.remove(w['Policy'])),
    damaged(lambda w,s: s.__delitem__('A3')),
    damaged(lambda w,s: s.__setitem__('B3',20)),
    damaged(lambda w,s: s.__setitem__('C2','=0')),
    damaged(lambda w,s: setattr(s['B2'],'number_format','General'))]
"#,
    );
    code.push_str(&format!("checker={}\n", serde_json::to_string(checker)?));
    code.push_str(
        r#"
def check(value):
    scope=dict(base=base,left=left,right=right,candidate=value)
    exec(checker,scope)
    assert scope.get("result")==b'GF-xlsx'
check(candidate)
for data in variants:
    try:
        check(data)
    except (AssertionError, __import__('zipfile').BadZipFile):
        continue
    raise AssertionError('accepted damaged workbook')
result=b'checks passed'
"#,
    );
    let out = conflict_python::run(
        &code,
        &[
            ("base", &base),
            ("left", &left),
            ("right", &right),
            ("candidate", &candidate),
        ],
        &|| false,
    )?;
    ensure!(out.data == b"checks passed", "{}", out.report);
    Ok(())
}

#[test]
fn a_redirected_conflict_directory_is_never_followed() -> Result<()> {
    use std::os::windows::process::CommandExt;
    let f = Fixture::new()?;
    let dir = f.path.join("rules");
    fs::create_dir(&dir)?;
    for (i, data) in ["original", "incoming", "local"].into_iter().enumerate() {
        if i == 1 {
            f.git(&["switch", "-c", "topic"])?;
        }
        if i == 2 {
            f.git(&["switch", "main"])?;
        }
        f.write("rules/test.ini", data)?;
        f.commit(data)?;
    }
    f.git(&["merge", "topic"])?;
    let repo = f.repo()?;
    let before = f.git(&["ls-files", "-s"])?;
    let stamp = repo.conflict_stamp(&Cancel::default())?;
    let outside = f._root.path().join("outside");
    fs::create_dir(&outside)?;
    fs::write(outside.join("test.ini"), "outside-marker")?;
    let saved = f._root.path().join("saved");
    fs::rename(&dir, &saved)?;
    let shell = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let status=Command::new(shell).creation_flags(0x08000000)
        .args(["-NoProfile","-NonInteractive","-Command","New-Item -ItemType Junction -Path $env:GF_LINK -Target $env:GF_OUTSIDE -ErrorAction Stop | Out-Null"])
        .env("GF_LINK",&dir).env("GF_OUTSIDE",&outside).status()?;
    ensure!(status.success());
    let rejected = repo.conflict_stamp(&Cancel::default()).is_err();
    fs::remove_dir(&dir)?;
    fs::rename(&saved, &dir)?;
    ensure!(rejected && fs::read(outside.join("test.ini"))? == b"outside-marker");
    ensure!(
        repo.conflict_stamp(&Cancel::default())? == stamp
            && before == f.git(&["ls-files", "-s"])?
    );
    Ok(())
}

#[test]
fn after_staging_a_locked_message_preserves_the_draft_and_cannot_replay() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    struct Fixed;
    impl ModelProvider for Fixed {
        fn generate(&self, _: Request<'_>, _: &Stop<'_>) -> Result<Response> {
            Ok(Response{json:json!({"answers":[{"file":1,"id":1,"text":"a=2\nb=2","decision":{"leftChange":"a increased to 2","rightChange":"b increased to 2","resolution":"set a and b to 2","reason":"settings are independent"}}]}).to_string(),tokens:None})
        }
    }
    let f = scoped_fixture()?;
    let repo = f.repo()?;
    let c = Cancel::default();
    let status = repo.status(&c)?;
    let preview = || {
        repo.preview_conflicts(
            &status,
            None,
            PreviewOptions {
                access: RepoAccess::Git,
                model: &Fixed,
                cancel: &c,
                checks: &Default::default(),
                observer: &|_| {},
            },
        )
    };
    let plan = preview()?;
    let duplicate = preview()?;
    let message = f.path.join(".git/MERGE_MSG");
    let old = fs::read(&message)?;
    let head = f.git(&["rev-parse", "HEAD"])?;
    // Allow reads and writes, but prevent atomic replacement of this file.
    let lock = fs::File::options()
        .read(true)
        .share_mode(3)
        .open(&message)?;
    let mut events = vec![];
    let report = repo.apply_conflict_preview_observed(plan, |n, done| {
        events.push((n, done));
        Ok(())
    });
    drop(lock);
    ensure!(report.result.is_err() && events == [(1, false)] && !report.draft.is_empty());
    ensure!(fs::read(message)? == old && f.git(&["rev-parse", "HEAD"])? == head);
    ensure!(
        f.git(&["ls-files", "-u"])?.is_empty() && f.git(&["show", ":conf.ini"])? == b"a=2\nb=2\n"
    );
    let staged = f.snapshot()?;
    ensure!(repo.apply_conflict_preview(duplicate).result.is_err() && f.snapshot()? == staged);
    Ok(())
}

#[test]
fn abnormal_preview_exit_never_changes_the_rebase_source() -> Result<()> {
    const CHILD: &str = "GITFLUX_TEST_CRASH_DURING_PREVIEW";
    if let Some(path) = std::env::var_os(CHILD) {
        let path = PathBuf::from(path);
        ensure!(path == std::env::temp_dir().join("合成 Project"));
        let repo = Repository::open(&path, &platform::system_git())?;
        let c = Cancel::default();
        struct Interrupt;
        impl ModelProvider for Interrupt {
            fn generate(&self, _: Request<'_>, _: &Stop<'_>) -> Result<Response> {
                // Abruptly terminate only this test child, with an active rehearsal.
                std::process::exit(72)
            }
        }
        repo.preview_conflicts(
            &repo.status(&c)?,
            None,
            PreviewOptions {
                access: RepoAccess::Git,
                model: &Interrupt,
                cancel: &c,
                checks: &Default::default(),
                observer: &|_| {},
            },
        )?;
        bail!("child did not exercise a model request")
    }
    let f = rebase(1)?;
    let before = f.snapshot()?;
    let child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "tests::acceptance::abnormal_preview_exit_never_changes_the_rebase_source",
        ])
        .env(CHILD, &f.path)
        .env("TEMP", f._root.path())
        .env("TMP", f._root.path())
        .status()?;
    ensure!(child.code() == Some(72));
    ensure!(f.snapshot()? == before);
    Ok(())
}

#[test]
fn stop_on_lookup_does_not_send_the_results_or_write_files() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Lookup(AtomicUsize);
    impl ModelProvider for Lookup {
        fn generate(&self, _: Request<'_>, _: &Stop<'_>) -> Result<Response> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Response {
                json: json!({"search":"ScopeEvidence"}).to_string(),
                tokens: None,
            })
        }
    }
    let f = scoped_fixture()?;
    let model = Lookup(AtomicUsize::new(0));
    let repo = f.repo()?;
    let c = Cancel::default();
    let before = f.snapshot()?;
    let out = repo.preview_conflicts(
        &repo.status(&c)?,
        None,
        PreviewOptions {
            access: RepoAccess::Workspace,
            model: &model,
            cancel: &c,
            checks: &Default::default(),
            observer: &|event| {
                if matches!(event, ConflictActivity::Lookup(_)) {
                    c.cancel()
                }
            },
        },
    );
    ensure!(c.cancelled() && out.is_err());
    ensure!(model.0.load(Ordering::SeqCst) == 1 && f.snapshot()? == before);
    Ok(())
}
