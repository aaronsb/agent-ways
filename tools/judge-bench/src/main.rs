// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! judge-bench: replays recorded relevance-judge requests through several
//! arms (engine × model × request shape) and reports latency, parse rate,
//! tokens and cost per arm (#1420, latency phase).
//!
//! The live gate keeps no copy of the text it sent. `select` rebuilds each
//! sampled request from its decision record and the session transcript,
//! with the gate's own builder (`ways_agent_core::judge`). `run` sends every
//! request through every arm: the key-engine arms from here, the
//! claude-code arms through the bench mod under `claude -p`. `report`
//! reads the per-arm results back.
//!
//! Raw results hold transcript text and stay under `~/.cache/judge-bench`.
//! Every command that writes them refuses a directory inside a git work
//! tree ([`outside_repo`]).

mod arms;
mod corpus;
mod count;
mod effect;
mod labels;
mod lanes;
mod rebuild;
mod report;
mod request;
mod results;
mod score;
mod select;
mod shape;
mod summarize;
mod time;
mod triggers;
mod variants;

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "judge-bench", about = "Measure relevance-judge arms on recorded requests (#1420)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// One cheap call per key-engine model, to check the key and the model ids
    Ping,
    /// Sample recorded judge requests and rebuild their text into DIR/requests.jsonl
    Select {
        /// The run directory
        #[arg(long)]
        out: PathBuf,
        /// Rebuild these scans instead of sampling: a file of scan ids, one per line
        #[arg(long)]
        ids: Option<PathBuf>,
    },
    /// Send every request in DIR through every arm
    Run {
        /// The run directory, holding requests.jsonl
        #[arg(long)]
        dir: PathBuf,
        /// The bench mod's folder
        #[arg(long)]
        r#mod: PathBuf,
        /// Requests per chunk; the engines alternate by chunk
        #[arg(long, default_value_t = 20)]
        chunk: usize,
        /// Pause between calls, in milliseconds
        #[arg(long, default_value_t = 300)]
        gap_ms: u64,
        /// Only these arms (comma-separated); default all
        #[arg(long)]
        arms: Option<String>,
        /// The trial these calls are; trial 1 is the first run
        #[arg(long, default_value_t = 1)]
        trial: u32,
    },
    /// Write DIR's labelling set: labels.md, labels.answers.txt, the key and the strata
    Labels {
        /// The run directory
        #[arg(long)]
        dir: PathBuf,
    },
    /// Score the arms against the operator's labels (`<item> y|n|?` per line)
    Score {
        /// The run directory
        #[arg(long)]
        dir: PathBuf,
        /// The labels file
        #[arg(long)]
        labels: PathBuf,
        /// Score the dev half, the test half, or all items
        #[arg(long, default_value = "dev")]
        split: String,
        /// Also show each trial's precision and recall
        #[arg(long)]
        trials: bool,
        /// Also list this arm's misses and misfires by way and lane
        #[arg(long)]
        misses: Option<String>,
    },
    /// Print each candidate's P(yes) under the given arms, beside the live one
    Verdicts {
        /// The run directory
        #[arg(long)]
        dir: PathBuf,
        /// Comma-separated arms
        #[arg(long)]
        arms: String,
    },
    /// Print the request body a key arm sends for one request
    Show {
        /// The run directory
        #[arg(long)]
        dir: PathBuf,
        /// The key arm
        #[arg(long)]
        arm: String,
        /// The scan id
        #[arg(long)]
        id: String,
    },
    /// Write variant I5's way summaries and fill them into each directory's requests
    Summarize {
        /// Run directories; summaries.jsonl goes in the first
        #[arg(long, value_delimiter = ',', required = true)]
        dirs: Vec<PathBuf>,
    },
    /// Per arm and trial: thinking, fenced and non-JSON replies, warm latency, output tokens
    Shape {
        /// The run directory
        #[arg(long)]
        dir: PathBuf,
        /// Comma-separated arms
        #[arg(long)]
        arms: String,
    },
    /// Summarize DIR's per-arm results
    Report {
        /// The run directory
        #[arg(long)]
        dir: PathBuf,
    },
}

/// Refuses `dir` when it, or its nearest existing ancestor, is inside a git
/// work tree: the run directory holds transcript text, which must not be
/// committed. Where git is not installed, nothing can be checked.
fn outside_repo(dir: &Path) -> Result<()> {
    let at = dir.ancestors().find(|p| p.is_dir()).unwrap_or(Path::new("."));
    let inside = std::process::Command::new("git")
        .arg("-C")
        .arg(at)
        .args(["rev-parse", "--is-inside-work-tree"])
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "true");
    if inside {
        bail!("{} is inside a git work tree; the run directory holds transcript text, so keep it outside any repository (under ~/.cache/judge-bench/)", dir.display());
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Select { out: dir, .. } | Command::Run { dir, .. } | Command::Labels { dir } => outside_repo(dir)?,
        Command::Summarize { dirs } => dirs.iter().try_for_each(|d| outside_repo(d))?,
        _ => {}
    }
    match cli.command {
        Command::Ping => arms::ping(),
        Command::Select { out, ids } => select::run(&out, ids.as_deref()),
        Command::Run { dir, r#mod, chunk, gap_ms, arms, trial } => arms::run(&dir, &r#mod, chunk, gap_ms, arms.as_deref(), trial),
        Command::Report { dir } => report::run(&dir),
        Command::Summarize { dirs } => summarize::run(&dirs),
        Command::Show { dir, arm, id } => {
            let requests = results::requests(&dir)?;
            let r = requests.get(&id).ok_or_else(|| anyhow::anyhow!("no request {id}"))?;
            anyhow::ensure!(arms::KEY_ARMS.contains(&arm.as_str()), "{arm} is not a key arm");
            let body = arms::key_body(&arm, r);
            println!("{}\n---\n{}", body["system"].as_str().unwrap_or(""), body["messages"][0]["content"].as_str().unwrap_or(""));
            Ok(())
        }
        Command::Labels { dir } => labels::build(&dir),
        Command::Score { dir, labels: file, split, misses, trials } => labels::score(&dir, &file, &split, misses.as_deref(), trials),
        Command::Verdicts { dir, arms } => report::verdicts(&dir, &arms),
        Command::Shape { dir, arms } => shape::run(&dir, &arms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_in_a_work_tree_is_refused() {
        let repo = std::env::temp_dir().join(format!("judge-bench-repo-{}", std::process::id()));
        std::fs::create_dir_all(&repo).unwrap();
        let git = std::process::Command::new("git").arg("-C").arg(&repo).args(["init", "-q"]).status();
        if !git.is_ok_and(|s| s.success()) {
            eprintln!("git is not installed; nothing to check");
            return;
        }
        assert!(outside_repo(&repo).is_err());
        // A run directory not yet made is checked at its nearest ancestor.
        assert!(outside_repo(&repo.join("runs/new")).unwrap_err().to_string().contains("work tree"));
        std::fs::remove_dir_all(&repo).unwrap();
    }
}
