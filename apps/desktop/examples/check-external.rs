//! Isolated integration probe and four-file merge tool.
//! cargo run --release --locked -p gitflux --example check-external
use platform::{Tools, work_file};
use repo_session::{Cancel, Repository};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn git(root: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=QA",
            "-c",
            "user.email=qa@example.invalid",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.git/hooks",
        ])
        .args(args)
        .output()
        .unwrap()
        .status
        .success()
}
fn main() {
    let args = std::env::args_os().collect::<Vec<_>>();
    if args.len() > 1 {
        assert_eq!(args.len(), 6);
        assert_eq!(args[1], "--merge");
        for (path, content) in args[2..5].iter().zip(["base", "local", "remote"]) {
            assert_eq!(fs::read_to_string(path).unwrap(), content);
        }
        fs::write(&args[5], "checked merge result").unwrap();
        return;
    }
    let path = PathBuf::from(format!("target/external-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let p = std::env::current_dir().unwrap().join(path);
    let repo = Repository::create(&p, Path::new("git"), None).unwrap();
    let name = "资源 & 示例.txt";
    let record = |text: &str| {
        fs::write(p.join(name), text).unwrap();
        assert!(git(&p, &["add", "--", name]));
        assert!(git(&p, &["commit", "-m", text]));
    };
    record("base");
    assert!(git(&p, &["branch", "other"]));
    record("local");
    assert!(git(&p, &["switch", "other"]));
    record("remote");
    assert!(git(&p, &["switch", "main"]));
    assert!(!git(&p, &["merge", "other"]));
    let conflict = repo.status(&Cancel::default()).unwrap().unmerged.remove(0);
    let merged = work_file(repo.path(), name).unwrap();
    let input = repo.merge_inputs(&conflict).unwrap();
    let tools = Tools {
        merge: std::env::current_exe().unwrap(),
        merge_args: "--merge {base} {local} {remote} {merged}".into(),
        ..Default::default()
    };
    tools.validate().unwrap();
    let files = &input.files;
    tools
        .merge(&files[0], &files[1], &files[2], &merged)
        .unwrap();
    assert_eq!(fs::read_to_string(merged).unwrap(), "checked merge result");
    assert_eq!(
        repo.status(&Cancel::default()).unwrap().unmerged.as_slice(),
        std::slice::from_ref(&conflict)
    );
    let temporary = files[0].clone();
    drop(input);
    assert!(!temporary.exists());
    assert!(git(&p, &["add", "--", name]));
    assert_eq!(repo.status(&Cancel::default()).unwrap().conflicts, 0);
    assert!(repo.merge_inputs(&conflict).is_err());
    println!(
        "Verified base, local, remote, merged path, temporary cleanup and live conflict state"
    );
}
