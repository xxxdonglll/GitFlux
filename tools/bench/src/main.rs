//! Deterministic offline fixtures. Refuse to overwrite any existing path.
use anyhow::{Context, Result, bail, ensure};
use git_model::Query;
use repo_session::{Cancel, Repository};
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

fn run(path: &Path, args: &[&str]) -> Result<()> {
    ensure!(
        Command::new("git")
            .current_dir(path)
            .args(args)
            .status()?
            .success(),
        "Git command failed {args:?}"
    );
    Ok(())
}

fn fixture(path: &Path, mode: &str) -> Result<()> {
    let (commits, files, untracked) = match mode {
        "sample" => (96, 10, 2),
        "daily" => (10000, 10000, 0),
        "large" => (2, 200000, 10000),
        "million" => (1_000_000, 4, 0),
        _ => bail!("sample | daily | large | million | measure"),
    };
    ensure!(!path.exists(), "目录必须不存在");
    fs::create_dir_all(path)?;
    run(path, &["init", "-b", "main"])?;
    for (k, v) in [
        ("user.name", "GitFlux Test"),
        ("user.email", "tester@example.invalid"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "disabled-test-hooks"),
        ("gc.auto", "0"),
    ] {
        run(path, &["config", k, v])?
    }
    let mut cmd = Command::new("git")
        .current_dir(path)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()?;
    {
        let mut w = BufWriter::new(cmd.stdin.take().unwrap());
        let topics = [
            "调整资源列表的筛选规则",
            "修复窗口缩放时图标错位",
            "统一主题颜色与间距",
            "增加路径解析的边界测试",
            "支持多工作区切换",
            "更新开发文档",
            "缓存常用的资源索引",
            "改进错误提示与日志",
            "合并分支 feature/search",
            "精简设置面板",
            "添加历史记录快捷键",
            "更新搜索结果的排序",
        ];
        let authors = ["Lin Chen", "Zhang Wei", "苏明", "Xia Li"];
        let start = 1797480000i64 - commits * 60;
        let mut main = 0;
        let mut side = 0;
        for n in 1..=commits {
            let branch = matches!(n % 12, 3 | 5 | 7);
            let prev = if branch && n % 12 != 3 { side } else { main };
            let name = if branch { "feature/search" } else { "main" };
            let message = format!("{}  #{n}", topics[(n % 12) as usize]);
            let author = authors[(n % 4) as usize];
            writeln!(
                w,
                "commit refs/heads/{name}\nmark :{n}\ncommitter {author} <dev{}@example.invalid> {} +0800\ndata {}\n{message}",
                n % 4,
                start + n * 60,
                message.len()
            )?;
            if prev > 0 {
                writeln!(w, "from :{prev}")?
            }
            if n % 12 == 8 {
                writeln!(w, "merge :{side}")?;
            }
            if branch {
                side = n
            } else {
                main = n
            }
            if n == 1 {
                for i in 1..files {
                    let txt = format!("resource {i}\n");
                    writeln!(
                        w,
                        "M 100644 inline assets/{:04}/item_{i:06}.txt\ndata {}\n{txt}",
                        i / 500,
                        txt.len()
                    )?;
                }
            }
            if mode != "million" || n == 1 {
                let txt = format!(
                    "// 项目设置\npub const BUILD: u32 = {n};\n\npub fn label() -> &'static str {{\n    \"GitFlux\"\n}}\n\n// search options\npub const LIMIT: usize = {};\n\npub fn can_search(n: usize) -> bool {{\n    n < LIMIT\n}}\n\npub const CACHE: bool = true;\n",
                    n + 10
                );
                writeln!(
                    w,
                    "M 100644 inline src/config.rs\ndata {}\n{txt}",
                    txt.len()
                )?;
            }
            writeln!(w)?;
        }
        writeln!(w, "reset refs/tags/v0.1.0\nfrom :1\n\ndone")?;
        w.flush()?;
    }
    ensure!(cmd.wait()?.success(), "导入失败");
    run(path, &["reset", "--hard", "HEAD"])?;
    if mode == "daily" {
        let path = path.join("src/config.rs");
        let mut contents = fs::read_to_string(&path)?;
        contents.push_str(&format!("// {}\n", "x".repeat(93)).repeat(1000));
        fs::write(path, contents)?;
    }
    if mode == "large" {
        for i in 1..=100 {
            fs::write(
                path.join(format!("assets/0000/item_{i:06}.txt")),
                format!("resource {i}\nmodified\n"),
            )?;
        }
    }
    if mode == "sample" {
        let file = path.join("src/config.rs");
        let content = fs::read_to_string(&file)?
            .replace("u32 = 96", "u32 = 97")
            .replace("bool = true", "bool = false");
        fs::write(file, content)?;
        fs::write(
            path.join("assets/0000/item_000001.txt"),
            "resource 1\nupdated\n",
        )?;
        run(path, &["add", "assets/0000/item_000001.txt"])?;
    }
    if untracked > 0 {
        fs::create_dir_all(path.join("new"))?;
        for i in 0..untracked {
            fs::write(
                path.join(format!("new/resource_{i:05}.txt")),
                format!("new asset {i}"),
            )?
        }
    }
    Ok(())
}
fn measure(dir: &Path, n: usize) -> Result<()> {
    let open = Instant::now();
    let repo = Repository::open(dir, &platform::system_git())?;
    let open_ms = open.elapsed().as_secs_f64() * 1000.;
    let c = Cancel::default();
    println!("run,history_graph_100_ms,status_ms,diff_ms,changes,open_ms");
    for i in 1..=n {
        let a = Instant::now();
        let p = repo.history(
            &Query {
                limit: 100,
                ..Default::default()
            },
            &c,
        )?;
        let mut graph = git_history::Graph::default();
        for commit in &p.commits {
            std::hint::black_box(graph.advance(commit));
        }
        let b = Instant::now();
        let s = repo.status(&c)?;
        let e = Instant::now();
        let diff = if let Some(f) = s.unstaged.first() {
            std::hint::black_box(repo.diff(f, "", &c)?);
            format!("{:.2}", e.elapsed().as_secs_f64() * 1000.)
        } else {
            String::new()
        };
        println!(
            "{i},{:.2},{:.2},{diff},{},{open_ms:.2}",
            (b - a).as_secs_f64() * 1000.,
            (e - b).as_secs_f64() * 1000.,
            s.staged.len() + s.unstaged.len()
        );
    }
    Ok(())
}
fn revisit(dir: &Path, n: usize) -> Result<()> {
    let repo = Repository::open(dir, &platform::system_git())?;
    let c = Cancel::default();
    let page = repo.history(
        &Query {
            limit: 4,
            ..Default::default()
        },
        &c,
    )?;
    ensure!(page.commits.len() == 4, "需要四条含有文件变化的提交");
    println!("run,cold_ms,warm_ms,patch_bytes");
    for i in 1..=n {
        repo.clear_previews();
        let read = || -> Result<_> {
            let mut result = Vec::new();
            for commit in &page.commits {
                let d = repo.details(&commit.id, &c)?;
                let f = d.files.first().context("提交没有文件变化")?;
                let patch = repo.diff(f, &commit.id, &c)?;
                result.push((d, patch));
            }
            Ok(result)
        };
        let a = Instant::now();
        let cold = read()?;
        let b = Instant::now();
        let warm = read()?;
        let end = Instant::now();
        ensure!(
            cold.iter()
                .zip(&warm)
                .all(|((x, p), (y, q))| x.message == y.message
                    && x.files == y.files
                    && !p.is_empty()
                    && p == q),
            "预览有差异"
        );
        println!(
            "{i},{:.4},{:.4},{}",
            (b - a).as_secs_f64() * 1000.,
            (end - b).as_secs_f64() * 1000.,
            warm.iter().map(|(_, p)| p.len()).sum::<usize>()
        );
    }
    Ok(())
}

fn browse(dir: &Path, n: usize) -> Result<()> {
    let repo = Repository::open(dir, &platform::system_git())?;
    let s = repo.status(&Cancel::default())?;
    let view = workspace::FileView {
        layout: workspace::FileLayout::Tree,
        order: workspace::Order::Name,
        needle: "resource_".into(),
        ..Default::default()
    };
    println!("run,flat_ms,tree_ms,visible,select_all_ms,pinned_filter_ms,batch_ms");
    for i in 1..=n {
        let a = Instant::now();
        let flat = workspace::FileView::default().build(&s);
        let b = Instant::now();
        let tree = view.build(&s);
        let end = Instant::now();
        let mut checked = workspace::CheckedFiles::default();
        checked.select_all(&s, &flat);
        let selected = Instant::now();
        let filtered = workspace::FileView {
            needle: "resource_".into(),
            ..Default::default()
        }
        .build_with_checks(&s, &checked);
        let pinned = Instant::now();
        let batch = checked.batch(&s);
        let done = Instant::now();
        ensure!(
            filtered.visible.files == s.unstaged.len()
                && filtered.matched.files == 10000
                && batch == s.unstaged
                && flat.visible.files == s.unstaged.len()
                && tree.visible.files == 10000
                && tree
                    .visible()
                    .map(|entry| entry.primary(&s))
                    .enumerate()
                    .all(|(j, f)| f.path == format!("new/resource_{j:05}.txt")),
            "文件列表与 large 样本不一致"
        );
        println!(
            "{i},{:.4},{:.4},{},{:.4},{:.4},{:.4}",
            (b - a).as_secs_f64() * 1000.,
            (end - b).as_secs_f64() * 1000.,
            tree.visible.files,
            (selected - end).as_secs_f64() * 1000.,
            (pinned - selected).as_secs_f64() * 1000.,
            (done - pinned).as_secs_f64() * 1000.
        );
    }
    Ok(())
}

mod verify;
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let mode = args.get(1).context("请输入模式和目标路径")?;
    let path = std::path::absolute(args.get(2).context("缺少目录")?)?;
    let rounds = args.get(3).map(|x| x.parse()).transpose()?.unwrap_or(30);
    match mode.as_str() {
        "measure" => measure(&path, rounds),
        "check-status" => verify::status(&path, rounds),
        "check-history" => verify::history(&path, rounds),
        "cancel" => verify::cancel(&path, rounds),
        "revisit" => revisit(&path, rounds),
        "browse" => browse(&path, rounds),
        _ => fixture(&path, mode),
    }
}
