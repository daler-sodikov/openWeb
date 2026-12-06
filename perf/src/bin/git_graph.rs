//! `git_graph`: how fast the commit graph's first page and later pages are on a
//! generated repository of 100 000 commits (P3R-T06: first page under 200 ms).
//!
//! The repository is made with `git fast-import` in a temporary directory:
//! a main line, with a side branch of three commits started and merged back
//! every 25 commits, authored by three people in turn. It measures the real
//! code paths of the History window (`Repo::graph_log` and `assign_lanes`)
//! without the app, first with no commit-graph file (`--topo-order` would walk
//! the whole history, so the date order is used) and then with one (`git
//! commit-graph write`, after which topological order is cheap).
//!
//! Usage: `cargo run -p ferrule-perf --release --bin git_graph -- [--commits
//! 100000] [--page 200]`. Exits with an error if the first page takes longer
//! than 200 ms in either setup.

use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use ferrule_git::{Git, GraphLogQuery, GraphRev, Lanes, Repo, assign_lanes};

/// The budget of the first page.
const FIRST_PAGE_BUDGET: Duration = Duration::from_millis(200);

/// The `fast-import` stream of the generated history.
fn stream(commits: usize) -> String {
    let authors = ["Ada", "Bob", "Cy"];
    let mut out = String::with_capacity(commits * 140);
    let mut mark = 0usize;
    let mut time = 1_700_000_000u64;
    let mut commit = |out: &mut String, branch: &str, parents: &[String], msg: &str, who: &str| {
        mark += 1;
        time += 60;
        out.push_str(&format!(
            "commit refs/heads/{branch}\nmark :{mark}\ncommitter {who} <{}@example.com> {time} +0000\ndata {}\n{msg}\n",
            who.to_lowercase(),
            msg.len()
        ));
        if let Some(first) = parents.first() {
            out.push_str(&format!("from {first}\n"));
            for other in &parents[1..] {
                out.push_str(&format!("merge {other}\n"));
            }
        }
        out.push_str(&format!("M 644 inline f{}.txt\ndata 2\nx\n\n", mark % 50));
        format!(":{mark}")
    };
    let mut tip = commit(&mut out, "main", &[], "root", "Ada");
    let mut side: Option<String> = None;
    for i in 1..commits {
        let who = authors[i % authors.len()];
        match (i % 25, side.clone()) {
            (0, _) => {
                side = Some(tip.clone());
                tip = commit(
                    &mut out,
                    "main",
                    &[tip.clone()],
                    &format!("commit {i}"),
                    who,
                );
            }
            (5 | 10 | 15, Some(from)) => {
                side = Some(commit(&mut out, "side", &[from], &format!("side {i}"), who));
            }
            (20, Some(from)) => {
                tip = commit(
                    &mut out,
                    "main",
                    &[tip.clone(), from],
                    &format!("merge {i}"),
                    who,
                );
                side = None;
            }
            _ => {
                tip = commit(
                    &mut out,
                    "main",
                    &[tip.clone()],
                    &format!("commit {i}"),
                    who,
                );
            }
        }
    }
    out
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .with_context(|| format!("running git {args:?}"))?;
    if !status.success() {
        bail!("git {args:?} failed");
    }
    Ok(())
}

fn generate(dir: &Path, commits: usize) -> anyhow::Result<()> {
    git(dir, &["init", "-q", "-b", "main"])?;
    let mut child = Command::new("git")
        .current_dir(dir)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .context("starting git fast-import")?;
    let data = stream(commits);
    let mut stdin = child.stdin.take().context("no stdin")?;
    let writer = std::thread::spawn(move || stdin.write_all(data.as_bytes()));
    let status = child.wait()?;
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("writer thread panicked"))??;
    if !status.success() {
        bail!("git fast-import failed");
    }
    git(dir, &["reset", "-q", "--hard", "main"])?;
    Ok(())
}

/// One measured page: git's time, the lane assignment's, the rows, the
/// widest row.
struct Sample {
    git: Duration,
    lanes: Duration,
    rows: usize,
    width: u32,
}

fn page(repo: &Repo, skip: usize, limit: usize, topo: bool) -> anyhow::Result<Sample> {
    let started = Instant::now();
    let commits = repo
        .graph_log(&GraphLogQuery {
            rev: GraphRev::Current,
            author: None,
            skip,
            limit,
            topo,
        })
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let git = started.elapsed();
    let started = Instant::now();
    let mut lanes = Lanes::new();
    let mut width = 0;
    for c in &commits {
        width = width.max(assign_lanes(&mut lanes, &c.id, &c.parents).width);
    }
    Ok(Sample {
        git,
        lanes: started.elapsed(),
        rows: commits.len(),
        width,
    })
}

fn arg(name: &str, default: usize) -> anyhow::Result<usize> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == name {
            return args
                .next()
                .and_then(|v| v.parse().ok())
                .with_context(|| format!("{name} needs a number"));
        }
    }
    Ok(default)
}

fn ms(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1000.0)
}

fn main() -> anyhow::Result<()> {
    let commits = arg("--commits", 100_000)?;
    let size = arg("--page", 200)?;
    let dir = tempfile::tempdir()?;
    let started = Instant::now();
    generate(dir.path(), commits)?;
    let repo = Git::new("git")
        .discover(dir.path())
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .context("no repository")?;
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "Generated {commits} commits in {:.1} s.\n",
        started.elapsed().as_secs_f64()
    )?;
    writeln!(
        out,
        "| Setup | Page at commit | Git (ms) | Lanes (ms) | Rows | Widest row |\n| --- | --- | --- | --- | --- | --- |"
    )?;
    let mut worst_first = Duration::ZERO;
    for with_graph_file in [false, true] {
        if with_graph_file {
            git(dir.path(), &["commit-graph", "write", "--reachable"])?;
        }
        let topo = repo.has_commit_graph();
        let label = if with_graph_file {
            "commit-graph file, topological order"
        } else {
            "no commit-graph file, date order"
        };
        for (n, skip) in [0, commits / 4, commits / 2, commits.saturating_sub(size)]
            .into_iter()
            .enumerate()
        {
            let s = page(&repo, skip, size, topo)?;
            if n == 0 {
                worst_first = worst_first.max(s.git + s.lanes);
            }
            writeln!(
                out,
                "| {label} | {skip} | {} | {} | {} | {} |",
                ms(s.git),
                ms(s.lanes),
                s.rows,
                s.width
            )?;
        }
    }
    writeln!(
        out,
        "\nFirst page (git + lanes), worst of the two setups: {} ms (budget {} ms).",
        ms(worst_first),
        FIRST_PAGE_BUDGET.as_millis()
    )?;
    if worst_first > FIRST_PAGE_BUDGET {
        bail!(
            "the first page takes longer than {} ms",
            FIRST_PAGE_BUDGET.as_millis()
        );
    }
    Ok(())
}
