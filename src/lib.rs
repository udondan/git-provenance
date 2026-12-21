//! Hidden, encrypted provenance stamps for git commits.
//!
//! A stamp records where a commit was made: machine, path, worktree, branch,
//! the AI agent session or automation, and the parent processes. It is
//! encrypted and stored as a git note, which GitHub does not display. Who can
//! read it depends on the encryption, see `keygen` in the README.

mod alphabet;
mod commands;
mod completion;
mod config;
mod content;
mod github;
mod keygen;
mod notes;
mod obf;
mod pack;
mod payload;
mod resume;
mod seal;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub type Error = Box<dyn std::error::Error>;
pub type Result<T> = std::result::Result<T, Error>;

/// Everything a command reads from its surroundings, so tests can set it.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// Directory of `config.json` and `identity.txt`.
    pub home: PathBuf,
    /// Working directory of the git commands.
    pub cwd: PathBuf,
    /// Environment variables, of this program and of the programs it runs.
    pub env: BTreeMap<String, String>,
    /// The GitHub CLI.
    pub gh: String,
    /// Base URL of the GitHub API.
    pub api: String,
    /// Runs a program in place of this one; returns only if that fails.
    pub replace: fn(&mut Command) -> std::io::Result<()>,
}

impl Ctx {
    /// The context of the running process.
    pub fn from_process() -> Self {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let home = env.get("GIT_PROVENANCE_HOME").map_or_else(
            || {
                PathBuf::from(env.get("HOME").map_or(".", String::as_str))
                    .join(".config/git-provenance")
            },
            PathBuf::from,
        );
        Ctx {
            home,
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            env,
            gh: "gh".into(),
            api: "https://api.github.com".into(),
            replace: |program| Err(program.exec()),
        }
    }

    pub(crate) fn var(&self, key: &str) -> Option<&str> {
        self.env.get(key).map(String::as_str)
    }

    /// Runs a program in the working directory with `input` on stdin: its
    /// trimmed stdout on success, else its trimmed stderr.
    pub(crate) fn exec(
        &self,
        program: &str,
        args: &[&str],
        input: &[u8],
    ) -> std::result::Result<String, String> {
        let out = Command::new(program)
            .args(args)
            .current_dir(&self.cwd)
            .env_clear()
            .envs(&self.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                // A program that does not read its input closes the pipe early.
                let _ = child.stdin.take().map(|mut stdin| stdin.write_all(input));
                child.wait_with_output()
            })
            .map_err(|e| format!("{program}: {e}"))?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
        if out.status.success() {
            Ok(text(&out.stdout))
        } else {
            Err(text(&out.stderr))
        }
    }

    /// Runs a program in the working directory; its trimmed stdout on success.
    pub(crate) fn run(&self, program: &str, args: &[&str]) -> Option<String> {
        self.exec(program, args, &[]).ok()
    }

    pub(crate) fn git(&self, args: &[&str]) -> Option<String> {
        self.run("git", args)
    }
}

/// Fails with `message` unless `condition` holds.
pub(crate) fn ensure(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

pub const USAGE: &str = "git-provenance <command>

  keygen [host-label]               create key and config (once, on the reading machine)
    --encryption <method>           symmetric (default), pq, x25519 or none
    --obfuscation <level>           light (default), full or none
    --profile <name>                add another key, for repositories with this provenance.profile
    --rotate                        replace the key of an existing config or profile
  stamp [rev] [--print] [--force]   attach an encrypted stamp as git note (post-commit hook)
  pre-push <remote>                 merge and push the notes ref (pre-push hook)
  show [rev|PR URL|owner/repo#N]    decrypt the stamps of a commit or pull request
  resume [rev|PR URL|owner/repo#N]  continue the agent session that made a branch or pull request
    --print                         only print the command
  decode [stamp]                    decrypt a raw stamp, from the argument or stdin
  completion [bash|zsh|fish]        print the completion script of a shell, by default of $SHELL

  -h, --help                        print this usage
  -V, --version                     print the version";

/// Runs the command line `args` (without the program name) and returns the
/// exit code: 0 on success, 1 on an error, 2 on wrong usage.
pub fn run(
    ctx: &Ctx,
    args: &[String],
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen::keygen(ctx, rest, out),
        Some("stamp") => commands::stamp(ctx, rest, out),
        Some("pre-push") => commands::pre_push(ctx, rest, stdin),
        Some("show") => commands::show(ctx, rest, out),
        Some("resume") => resume::resume(ctx, rest, out, err),
        Some("decode") => commands::decode(ctx, rest, stdin, out),
        Some("completion") => completion::completion(ctx, rest, out),
        Some("--help" | "-h") => writeln!(out, "{USAGE}").map_err(Into::into),
        Some("--version" | "-V") => {
            writeln!(out, "git-provenance {}", env!("CARGO_PKG_VERSION")).map_err(Into::into)
        }
        _ => {
            let _ = writeln!(err, "{USAGE}");
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "git-provenance: {}", redact(&e.to_string()));
            log_error(ctx, args, &e.to_string());
            1
        }
    }
}

/// `text` with the credentials of URLs removed: their user info and query.
fn redact(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            let word = payload::without_credentials(word);
            let cut = word
                .find("://")
                .and_then(|at| word[at..].find('?').map(|q| at + q));
            cut.map_or(word.clone(), |q| word[..q].to_string())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Appends a failure to `log` in the config directory. The hooks hide the
/// exit code, so this is where a failed stamp or notes push shows up.
fn log_error(ctx: &Ctx, args: &[String], message: &str) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = format!(
        "{ts} {} {}: {}\n",
        ctx.cwd.display(),
        redact(&args.join(" ")),
        redact(message)
    );
    let _ = std::fs::create_dir_all(&ctx.home);
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(ctx.home.join("log"))
        .and_then(|mut file| file.write_all(line.as_bytes()));
}
