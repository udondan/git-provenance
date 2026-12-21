//! `resume`: continues the agent session that made a commit.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::config::Config;
use crate::seal::{Keyring, Method};
use crate::{Ctx, Result, ensure, github, notes, payload};

/// The host label of the Codex cloud environment in the README. A stamp does
/// not say otherwise that Codex ran in the cloud.
const CODEX_CLOUD: &str = "codex-cloud";

/// How to continue a session.
struct Plan {
    program: &'static str,
    args: Vec<String>,
    /// The directory to start in, if it is not the current one.
    dir: Option<String>,
    /// What the user should know before.
    hints: Vec<String>,
    /// Why it can't be continued here.
    problem: Option<String>,
}

impl Plan {
    fn new(program: &'static str, args: &[&str]) -> Self {
        Plan {
            program,
            args: args.iter().map(ToString::to_string).collect(),
            dir: None,
            hints: Vec::new(),
            problem: None,
        }
    }

    /// The command line for a shell.
    fn command(&self) -> String {
        let cd = self
            .dir
            .as_ref()
            .map_or(String::new(), |dir| format!("cd {} && ", quote(dir)));
        format!("{cd}{} {}", self.program, self.args.join(" "))
    }
}

/// `text` as one word of a shell command.
fn quote(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+@".contains(c);
    if text.chars().all(plain) {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// `resume [rev|PR URL|owner/repo#N] [--print]`: starts the agent with the
/// session that made the newest stamped commit of a branch, by default the
/// current one, or of a pull request. `--print` only prints the command.
pub fn resume(ctx: &Ctx, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<()> {
    let print = args.iter().any(|a| a == "--print");
    let targets: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--print")
        .collect();
    ensure(
        targets.len() < 2 && targets.iter().all(|t| !t.starts_with('-')),
        "usage: resume [rev|PR URL|owner/repo#N] [--print]",
    )?;
    let config = Config::load(ctx)?;
    let target = targets.first().copied().unwrap_or("HEAD");
    let (method, stamp) = newest_session(ctx, &config, target)?;
    let mut plan = plan(ctx, &config, &stamp)?;
    if method == Method::None {
        plan.hints
            .push("the stamp is not encrypted: everyone who can push can forge it".into());
    }
    for hint in &plan.hints {
        writeln!(err, "{hint}")?;
    }
    let command = plan.command();
    if print || plan.problem.is_some() {
        writeln!(out, "{command}")?;
    }
    match plan.problem {
        Some(problem) if print => writeln!(err, "{problem}")?,
        Some(problem) => return Err(problem.into()),
        None if print => {}
        None => {
            writeln!(err, "{command}")?;
            let mut agent = Command::new(plan.program);
            agent
                .args(&plan.args)
                .current_dir(plan.dir.as_ref().map_or(ctx.cwd.as_path(), Path::new))
                .env_clear()
                .envs(&ctx.env);
            (ctx.replace)(&mut agent).map_err(|e| format!("{}: {e}", plan.program))?;
        }
    }
    Ok(())
}

/// The newest stamp of the target that names an agent session.
fn newest_session(ctx: &Ctx, config: &Config, target: &str) -> Result<(Method, Value)> {
    let keys = Keyring::load(ctx, config)?;
    let name = config.notes_ref();
    let notes = if let Some((repo, number)) = github::parse_pr(target) {
        github::pr_notes(ctx, &repo, &number, name)?
    } else {
        let commits = commits_of(ctx, target)?;
        notes::of_commits(ctx, name, &commits.lines().collect::<Vec<_>>())
    };
    let mut newest: Option<(Method, Value)> = None;
    let mut unreadable = None;
    let time = |stamp: &Value| stamp["ts"].as_u64();
    for line in notes.iter().filter_map(|(_, note)| note.as_ref()) {
        for line in line.lines().map(str::trim).filter(|l| !l.is_empty()) {
            match keys.open(line) {
                Ok((method, stamp)) => {
                    let known = SESSION_VARS
                        .iter()
                        .any(|var| session(&stamp, var).is_some());
                    let newer = newest
                        .as_ref()
                        .is_none_or(|(_, other)| time(&stamp) > time(other));
                    if known && newer {
                        newest = Some((method, stamp));
                    }
                }
                Err(e) => unreadable = Some(format!("cannot decode the stamp: {e}")),
            }
        }
    }
    Ok(newest
        .ok_or_else(|| unreadable.unwrap_or_else(|| format!("{target}: no agent session found")))?)
}

/// The commits of a branch that are not in the default branch, one per line;
/// otherwise the commit itself.
fn commits_of(ctx: &Ctx, target: &str) -> Result<String> {
    let commit = |rev: &str| {
        let rev = format!("{rev}^{{commit}}");
        ctx.git(&["rev-parse", "-q", "--verify", &rev])
    };
    // A branch that was never checked out here is known by its remote name.
    let on_remote = format!("origin/{target}");
    let (rev, tip) = commit(target)
        .map(|tip| (target, tip))
        .or_else(|| Some((on_remote.as_str(), commit(&on_remote)?)))
        .ok_or_else(|| format!("unknown revision {target}"))?;
    let is_branch = ctx
        .git(&["rev-parse", "--symbolic-full-name", rev])
        .is_some_and(|name| name.starts_with("refs/heads/") || name.starts_with("refs/remotes/"));
    let base = [
        "origin/HEAD",
        "origin/main",
        "origin/master",
        "main",
        "master",
    ]
    .iter()
    .find_map(|name| commit(name));
    // With a default branch of another name, the last commits have to do.
    let range = base.map_or("--max-count=100".into(), |base| format!("^{base}"));
    let commits = is_branch
        .then(|| ctx.git(&["rev-list", &range, &tip]))
        .flatten()
        .filter(|commits| !commits.is_empty());
    Ok(commits.unwrap_or(tip))
}

const CLAUDE_CLOUD_ID: &str = "CLAUDE_CODE_REMOTE_SESSION_ID";
const CLAUDE_ID: &str = "CLAUDE_CODE_SESSION_ID";
const CODEX_ID: &str = "CODEX_THREAD_ID";
const SESSION_VARS: [&str; 3] = [CLAUDE_CLOUD_ID, CLAUDE_ID, CODEX_ID];

/// The session ID in a variable of the stamp. It becomes an argument of the
/// agent, so anything that could be an option or a shell command is no ID.
fn session<'a>(stamp: &'a Value, var: &str) -> Option<&'a str> {
    stamp["env"][var].as_str().filter(|id| {
        id.starts_with(|c: char| c.is_ascii_alphanumeric())
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    })
}

fn plan(ctx: &Ctx, config: &Config, stamp: &Value) -> Result<Plan> {
    if let Some(id) = session(stamp, CLAUDE_CLOUD_ID) {
        return Ok(claude_cloud(ctx, stamp, id));
    }
    let claude = session(stamp, CLAUDE_ID);
    let codex = session(stamp, CODEX_ID).unwrap_or_default();
    // If Claude Code started Codex, the session is the one of Claude Code.
    let plan = match claude {
        Some(id) => Plan::new("claude", &["--resume", id]),
        None if stamp["host"] == CODEX_CLOUD => {
            return Ok(Plan::new("codex", &["resume", "--cloud", codex]));
        }
        None => Plan::new("codex", &["resume", codex]),
    };
    local(ctx, config, stamp, plan)
}

/// A cloud session of Claude Code: its path does not exist here, but it can
/// move into a clone of its repository.
fn claude_cloud(ctx: &Ctx, stamp: &Value, id: &str) -> Plan {
    let id = id
        .strip_prefix("cse_")
        .map_or(id.to_string(), |rest| format!("session_{rest}"));
    let mut plan = Plan::new("claude", &["--teleport", &id]);
    plan.hints
        .push(format!("in the browser: https://claude.ai/code/{id}"));
    let repo = stamp["remote"].as_str().and_then(github::parse_remote);
    let here = ctx
        .git(&["remote", "get-url", "origin"])
        .and_then(|url| github::parse_remote(&url));
    let same = |repo: &String| here.as_ref().is_some_and(|h| h.eq_ignore_ascii_case(repo));
    plan.problem = match repo {
        Some(repo) if !same(&repo) => Some(format!(
            "to continue the session in the terminal, run this in a clone of {repo}"
        )),
        _ => ctx
            .git(&["status", "--porcelain", "--untracked-files=no"])
            .filter(|changes| !changes.is_empty())
            .map(|_| "commit or stash the changes in this checkout first".into()),
    };
    plan
}

/// A session on a machine: it continues there, in the directory of the commit.
fn local(ctx: &Ctx, config: &Config, stamp: &Value, mut plan: Plan) -> Result<Plan> {
    // Shown in the terminal, so no control characters.
    let text = |key: &str| {
        let value = stamp[key].as_str()?;
        (!value.contains(char::is_control)).then(|| value.to_string())
    };
    let path = text("path").ok_or("the stamp has no path")?;
    let host = text("host").unwrap_or_default();
    let hostname = payload::hostname(ctx);
    let here = host == payload::host(config, hostname.as_deref())
        || (hostname.is_some() && hostname == text("hostname"));
    if !here {
        plan.problem = Some(format!("the session ran on {host}: run this there"));
        plan.dir = Some(path);
        return Ok(plan);
    }
    let exists = |dir: &String| Path::new(dir).is_dir();
    let main_repo = text("main_repo").filter(exists);
    let dir = if exists(&path) {
        path
    } else if let Some(main_repo) = main_repo {
        plan.hints
            .push(format!("{path} is gone, using {main_repo}"));
        main_repo
    } else {
        plan.problem = Some(format!("{path} does not exist any more"));
        plan.dir = Some(path);
        return Ok(plan);
    };
    let current = ctx.git(&["-C", &dir, "symbolic-ref", "--short", "-q", "HEAD"]);
    if let Some(branch) = text("branch").filter(|b| current.as_ref() != Some(b)) {
        plan.hints.push(format!(
            "the session worked on the branch {branch}, but {dir} has {} checked out",
            current.as_deref().unwrap_or("no branch")
        ));
    }
    plan.dir = Some(dir);
    Ok(plan)
}
