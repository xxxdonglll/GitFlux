use super::*;
use std::{thread, time::Duration};

pub(super) fn status(path: &Path, n: usize) -> Result<()> {
    let exe = platform::system_git();
    let repo = Repository::open(path, &exe)?;
    let git = git_cli::Git::open(path, &exe)?;
    let c = Cancel::default();
    println!("run,status_ms,reference_ms,changes,identical");
    for i in 1..=n {
        let start = Instant::now();
        let current = repo.status(&c)?;
        let mid = Instant::now();
        let reference = git_read::status(&git, &c)?;
        let end = Instant::now();
        ensure!(current == reference, "状态与 Git 全量结果不一致，第 {i} 轮");
        println!(
            "{i},{:.2},{:.2},{},true",
            (mid - start).as_secs_f64() * 1000.,
            (end - mid).as_secs_f64() * 1000.,
            current.changed_paths
        );
    }
    Ok(())
}

pub(super) fn cancel(path: &Path, n: usize) -> Result<()> {
    let repo = Repository::open(path, &platform::system_git())?;
    println!("run,cancel_ms");
    for i in 1..=n {
        let c = Cancel::default();
        let token = c.clone();
        let g = repo.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let q = Query {
                search: "GitFlux absent message 78bf80ab".into(),
                limit: 100,
                ..Default::default()
            };
            tx.send(()).unwrap();
            g.history(&q, &token)
        });
        rx.recv()?;
        thread::sleep(Duration::from_millis(40));
        ensure!(!worker.is_finished(), "查询已提前结束，请使用百万提交样本");
        let start = Instant::now();
        c.cancel();
        let result = worker.join().map_err(|_| anyhow::anyhow!("读取线程中断"))?;
        let ms = start.elapsed().as_secs_f64() * 1000.;
        ensure!(
            result.is_err_and(|e| e.to_string().contains("已取消")),
            "读取未按预期取消"
        );
        println!("{i},{ms:.3}");
    }
    Ok(())
}
pub(super) fn history(path: &Path, n: usize) -> Result<()> {
    let exe = platform::system_git();
    let repo = Repository::open(path, &exe)?;
    let git = git_cli::Git::open(path, &exe)?;
    let c = Cancel::default();
    println!("run,first_parent,history_ms,reference_ms,commits,identical");
    for i in 1..=n {
        let q = Query {
            limit: 100,
            first_parent: (i - 1) % 10 >= 5,
            ..Default::default()
        };
        let start = Instant::now();
        let current = repo.history(&q, &c)?;
        let mid = Instant::now();
        let reference = git_read::history(&git, &q, &c)?;
        let end = Instant::now();
        ensure!(current == reference, "历史与 Git 结果不一致，第 {i} 轮");
        println!(
            "{i},{},{:.2},{:.2},{},true",
            q.first_parent,
            (mid - start).as_secs_f64() * 1000.,
            (end - mid).as_secs_f64() * 1000.,
            current.commits.len()
        );
    }
    Ok(())
}
