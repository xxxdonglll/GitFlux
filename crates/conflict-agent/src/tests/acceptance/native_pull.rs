//! Run exactly one selected provider on an entirely local synthetic pull.
//! Exercise the desktop workspace flow, including its real recovery journal.
use super::*;
use git_model::{Integration, SyncRequest};
use repo_session::{NativePreviewOptions, SyncOutcome, Transfer};
use std::sync::Arc;

const SETTINGS: &str = "display.ini";
const BINARY: &str = "sealed.bin";

fn preview(f: &Fixture, p: Program) -> Result<(ConflictPreview, Recovery)> {
    let c = Cancel::default();
    let repo = f.repo()?;
    let before = f.snapshot()?;
    let stamp = repo.native_stamp(RepoAccess::Git, &c)?;
    let recovery = Recovery::default();
    recovery.open(
        repo.path(),
        &p,
        "synthetic-native-pull",
        &stamp,
        false,
        &|| false,
    )?;
    let (workspace, resume) = recovery.workspace()?;
    let source = repo.clone();
    let agent = Agent::new(
        p,
        recovery.clone(),
        move || stamp.verify(&source.native_stamp(RepoAccess::Git, &Cancel::default())?),
        |ev| match ev {
            Event::Model(model) => println!("model {model}"),
            Event::Status(s) => println!("{s}"),
        },
    );
    let ui: Interaction = Arc::new(|event| match event {
        Notice::Activity(_) => Ok(Answer::Ack),
        Notice::Ask(q) => {
            ensure!(!q.secret && !q.text, "unexpected agent question");
            let choices = q
                .choices
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let name = if s.starts_with('{') {
                        "policy change"
                    } else {
                        s.as_str()
                    };
                    format!("{i}={name}")
                })
                .collect::<Vec<_>>();
            let detail = serde_json::from_str::<Value>(&q.detail).ok();
            if let Some(command) = detail
                .as_ref()
                .and_then(|v| v.get("command"))
                .and_then(Value::as_str)
            {
                println!("{} {choices:?}\n{command}", q.title);
            } else {
                println!("{} {choices:?}\n{}", q.title, q.detail);
            }
            let mut choice = String::new();
            std::io::stdin().read_line(&mut choice)?;
            Ok(Answer::Choice(
                choice
                    .trim()
                    .parse()
                    .context("approval requires an explicit option index")?,
            ))
        }
    });
    let start = Instant::now();
    let plan = repo.preview_native(
        &repo.status(&c)?,
        repo.active_pull().as_deref(),
        NativePreviewOptions {
            workspace: &workspace,
            resume,
            access: RepoAccess::Git,
            cancel: &c,
            observer: &|_| {},
            checks: &Verification::default(),
        },
        |dir| agent.solve_workspace(dir, ui, &|| start.elapsed().as_secs() > 420),
    );
    ensure!(
        f.snapshot()? == before,
        "source changed before confirmation"
    );
    let plan = plan?;
    println!(
        "{}s, source unchanged, {} proposals, skipped {:?}",
        start.elapsed().as_secs(),
        plan.files().count(),
        plan.skipped()
    );
    Ok((plan, recovery))
}

fn run(partial: bool) -> Result<()> {
    let p = live_program()?;
    let f = Fixture::new()?;
    let repo = f.repo()?;
    let settings = |w, h, min| {
        format!(
            "[display]\nwidth={w}\nheight={h}\n[theme]\naccent=blue\nfont=large\nborder=gray\nmode=auto\n[limits]\n# Take the higher minimum to meet both requirements.\nminimum={min}\n"
        )
    };
    let change = |w, h, min, byte, msg| -> Result<()> {
        f.write(SETTINGS, settings(w, h, min))?;
        if partial {
            f.write(BINARY, [0, byte, 0xff, byte, 0x96])?;
        }
        f.commit(msg)
    };
    f.write("local.txt", "original\n")?;
    change(800, 600, 10, 1, "Initial display settings")?;
    f.git(&["init", "--bare", "-b", "main", "../origin.git"])?;
    f.git(&["remote", "add", "origin", "../origin.git"])?;
    f.git(&["push", "-u", "origin", "main"])?;
    f.git(&["switch", "-c", "topic"])?;
    change(800, 900, 12, 2, "Raise height and minimum")?;
    f.git(&["push", "origin", "topic:main"])?;
    f.git(&["switch", "main"])?;
    change(1280, 600, 15, 3, "Raise width and minimum")?;
    f.write("local.txt", "staged\n")?;
    f.git(&["add", "local.txt"])?;
    f.write("local.txt", "unsaved\n")?;
    f.write("scratch.txt", "untracked\n")?;
    let start = f.snapshot()?;
    let op = repo.sync_plan(SyncRequest::Pull {
        branch: "main".into(),
        upstream: "origin/main".into(),
    })?;
    let SyncOutcome::Diverged(d) = repo.synchronize(&op, &Transfer::default())? else {
        bail!("no divergence")
    };
    ensure!(
        repo.integrate_with_draft(&d, Integration::Merge, "before pull")
            .is_err()
    );
    ensure!(repo.pull_pending());
    let conflict = f.snapshot()?;
    let stages = || f.git(&["ls-files", "-u", "--", BINARY]);
    let binary = stages()?;
    let (plan, rec) = preview(&f, p)?;
    ensure!(
        plan.can_apply() && plan.files().count() == 1 && plan.files().next().unwrap().2 == SETTINGS
    );
    if partial {
        ensure!(plan.skipped().len() == 1 && plan.skipped()[0].0 == BINARY)
    } else {
        ensure!(plan.skipped().is_empty())
    }
    let notes = plan
        .files()
        .next()
        .unwrap()
        .4
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    ensure!(notes.len() == 2);
    for (i, note) in notes.iter().enumerate() {
        check_note(note)?;
        ensure!(note.starts_with(&format!("#{} ", i + 1)));
    }
    ensure!(notes[0].contains("1280") && notes[0].contains("900"));
    ensure!(notes[1].contains("15") && notes[1].contains("12"));
    let report = repo
        .apply_conflict_preview_with_draft(plan, "before apply", |n, done| rec.applying(n, done));
    report.result?;
    rec.clear()?;
    ensure!(
        fs::read_to_string(f.path.join(SETTINGS))?.replace("\r\n", "\n") == settings(1280, 900, 15)
    );
    if partial {
        ensure!(!binary.is_empty() && stages()? == binary && repo.pull_pending());
        ensure!(fs::read(f.path.join(BINARY))? == [0, 3, 0xff, 3, 0x96]);
        ensure!(f.git(&["ls-files", "-u"])? == binary);
        f.git(&["add", BINARY])?;
        f.git(&["commit", "--no-edit"])?;
        repo.resume_pull()?;
    }
    ensure!(!repo.pull_pending() && f.git(&["ls-files", "-u"])?.is_empty());
    let msg = String::from_utf8(f.git(&["log", "-1", "--format=%B"])?)?;
    let lines = msg
        .lines()
        .filter(|line| line.starts_with("- display.ini"))
        .collect::<Vec<_>>();
    ensure!(
        lines.len() == notes.len()
            && lines
                .iter()
                .zip(&notes)
                .all(|(line, note)| line.ends_with(note))
    );
    if partial {
        ensure!(report.draft == lines);
    }
    ensure!(!msg.lines().any(|l| l.starts_with("- sealed.bin")));
    ensure!(
        f.git(&["show", ":local.txt"])? == b"staged\n"
            && fs::read(f.path.join("local.txt"))? == b"unsaved\n"
    );
    println!("applied, local staged and unstaged content intact");
    let r = f.repo()?;
    let g = r
        .recovery_groups()?
        .into_iter()
        .find(|g| !g.backup)
        .context("missing group")?;
    ensure!(g.points.len() == 2);
    let restore = r.plan_recovery(&g.id, 1, "after merge")?;
    ensure!(restore.reason.is_none(), "{:?}", restore.reason);
    ensure!(r.restore_recovery(&restore, "after merge")? == "before apply");
    ensure!(
        f.snapshot()? == conflict && f.repo()?.pull_pending(),
        "conflict not restored"
    );
    println!("restored pre-apply conflict and draft");
    let r = f.repo()?;
    let restore = r.plan_recovery(&g.id, 0, "before apply")?;
    ensure!(restore.reason.is_none(), "{:?}", restore.reason);
    ensure!(r.restore_recovery(&restore, "before apply")? == "before pull");
    ensure!(
        f.snapshot()? == start && !f.repo()?.pull_pending(),
        "original state not restored"
    );
    println!("restored pre-pull HEAD, index, working files and draft");
    Ok(())
}

#[test]
#[ignore = "Opt-in real Agent. Synthetic pull and recovery."]
fn full() -> Result<()> {
    run(false)
}

#[test]
#[ignore = "Opt-in real Agent. Synthetic partial application and recovery."]
fn partial() -> Result<()> {
    run(true)
}

#[test]
#[ignore = "Opt-in real Agent. Two pull rebase rounds and manual binary handoff."]
fn rebase_partial() -> Result<()> {
    let p = live_program()?;
    let f = Fixture::new()?;
    let repo = f.repo()?;
    let config = |h| format!("width=800\nheight={h}\n");
    let binary = |v| [0, v, 0xff, v, 0x96];
    f.write(SETTINGS, config(600))?;
    f.write(BINARY, binary(1))?;
    f.commit("Initial size")?;
    f.git(&["init", "--bare", "-b", "main", "../origin.git"])?;
    f.git(&["remote", "add", "origin", "../origin.git"])?;
    f.git(&["push", "-u", "origin", "main"])?;
    f.git(&["switch", "-c", "topic"])?;
    f.write(SETTINGS, "width=1280\nheight=600\n")?;
    f.write(BINARY, binary(2))?;
    f.commit("Widen display and change opaque asset")?;
    f.git(&["push", "origin", "topic:main"])?;
    f.git(&["switch", "main"])?;
    f.write(SETTINGS, config(720))?;
    f.commit("Raise height to 720")?;
    f.write(SETTINGS, config(900))?;
    f.write(BINARY, binary(3))?;
    f.commit("Raise height to 900 and change opaque asset")?;
    let before = f.snapshot()?;
    let op = repo.sync_plan(SyncRequest::Pull {
        branch: "main".into(),
        upstream: "origin/main".into(),
    })?;
    let SyncOutcome::Diverged(d) = repo.synchronize(&op, &Transfer::default())? else {
        bail!("no divergence")
    };
    let d = repo.preview_pull_rebase(d, &Cancel::default())?;
    ensure!(
        repo.integrate_with_draft(&d, Integration::Rebase, "before rebase")
            .is_err()
    );
    ensure!(repo.pull_pending());
    let first = f.snapshot()?;
    let (plan, rec) = preview(&f, p)?;
    ensure!(
        plan.rounds() == 2
            && plan.files().count() == 2
            && plan.skipped().len() == 1
            && plan.skipped()[0].0 == BINARY
    );
    let mut notes = vec![];
    for (i, _, path, _, text) in plan.files() {
        ensure!(path == SETTINGS && i == notes.len());
        check_note(text)?;
        ensure!(text.contains(["720", "900"][i]));
        notes.push(text.to_owned());
    }
    repo.apply_conflict_preview_with_draft(plan, "before apply", |n, done| rec.applying(n, done))
        .result?;
    rec.clear()?;
    ensure!(f.git(&["show", "HEAD:display.ini"])? == b"width=1280\nheight=720\n");
    ensure!(f.git(&["show", ":display.ini"])? == b"width=1280\nheight=900\n");
    for n in 1..=3 {
        ensure!(f.git(&["show", &format!(":{n}:{BINARY}")])? == binary(n));
    }
    f.git(&["add", BINARY])?;
    f.git(&["rebase", "--continue"])?;
    repo.resume_pull()?;
    for (i, rev) in ["HEAD^", "HEAD"].iter().enumerate() {
        let msg = String::from_utf8(f.git(&["show", "-s", "--format=%B", rev])?)?;
        ensure!(msg.contains(&notes[i]) && !msg.contains(&notes[1 - i]));
    }
    ensure!(!repo.pull_pending());
    let group = f.repo()?.recovery_groups()?.remove(0);
    for (i, draft, expected) in [(1, "before apply", first), (0, "before rebase", before)] {
        let r = f.repo()?;
        let plan = r.plan_recovery(&group.id, i, "")?;
        ensure!(plan.reason.is_none(), "{:?}", plan.reason);
        ensure!(r.restore_recovery(&plan, "")? == draft);
        ensure!(f.snapshot()? == expected, "rebase restore {i} differs");
    }
    println!("2 rebase rounds, 3 binary stages, both drafts and recovery points OK");
    Ok(())
}
