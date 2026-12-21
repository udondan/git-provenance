//! What a stamp records.

use serde_json::{Map, Value, json};

use crate::Ctx;
use crate::config::Config;

/// Environment variables a stamp records. No others go in, so secrets don't.
/// Stamps hold the position in this list: add new names at the end only.
pub const RECORDED_ENV: &[&str] = &[
    "GIT_PROVENANCE_TRIGGER",
    "GIT_PROVENANCE_INITIATOR",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_CHILD_SESSION",
    "TERM_PROGRAM",
    "CODEX_THREAD_ID",
    "CODEX_SANDBOX",
    "CLAUDE_CODE_REMOTE_SESSION_ID",
];

/// The names of the parent processes, nearest first; no arguments.
pub fn process_chain(ctx: &Ctx) -> Vec<String> {
    let mut chain = Vec::new();
    let mut pid = std::os::unix::process::parent_id().to_string();
    for _ in 0..10 {
        let Some(line) = ctx.run("ps", &["-o", "ppid=,comm=", "-p", &pid]) else {
            break;
        };
        let (parent, comm) = line
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((&line, ""));
        let name = comm.trim().rsplit('/').next().unwrap_or_default();
        chain.extend((!name.is_empty()).then(|| name.to_string()));
        let parent = parent.trim();
        if ["", "0", "1", pid.as_str()].contains(&parent) {
            break;
        }
        pid = parent.to_string();
    }
    chain
}

/// The host label of a Mac without a configured one.
const PLATFORM_LABEL: Option<&str> = if cfg!(target_os = "macos") {
    Some("mac")
} else {
    None
};

/// The URL without `user:password@`: remotes of CI checkouts carry tokens there.
pub fn without_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let rest = rest
        .split_once('@')
        .filter(|(userinfo, _)| !userinfo.contains('/'))
        .map_or(rest, |(_, host)| host);
    format!("{scheme}://{rest}")
}

pub fn hostname(ctx: &Ctx) -> Option<String> {
    ctx.run("hostname", &[])
}

/// What a stamp calls this machine.
pub fn host(config: &Config, hostname: Option<&str>) -> String {
    config
        .host_label
        .as_deref()
        .or(PLATFORM_LABEL)
        .or(hostname)
        .unwrap_or("unknown")
        .to_string()
}

/// The stamp of `rev` in the repository of the working directory.
pub fn build(ctx: &Ctx, config: &Config, rev: &str) -> Value {
    let hostname = hostname(ctx);
    let host = host(config, hostname.as_deref());

    let mut p = Map::new();
    p.insert("v".into(), json!(1));
    p.insert("host".into(), json!(host));
    p.insert("hostname".into(), json!(hostname));
    p.insert("user".into(), json!(ctx.var("USER")));
    p.insert("commit".into(), json!(ctx.git(&["rev-parse", rev])));

    let absolute = |what: &str| ctx.git(&["rev-parse", "--path-format=absolute", what]);
    let git_dir = absolute("--git-dir");
    let common_dir = absolute("--git-common-dir");
    p.insert("path".into(), json!(absolute("--show-toplevel")));
    if git_dir.is_some() && git_dir != common_dir {
        let main_repo = common_dir.map(|dir| dir.trim_end_matches("/.git").to_string());
        p.insert("worktree".into(), json!(true));
        p.insert("main_repo".into(), json!(main_repo));
    }
    p.insert(
        "branch".into(),
        json!(ctx.git(&["symbolic-ref", "--short", "-q", "HEAD"])),
    );
    p.insert(
        "remote".into(),
        json!(
            ctx.git(&["remote", "get-url", "origin"])
                .as_deref()
                .map(without_credentials)
        ),
    );

    let mut env: Map<String, Value> = RECORDED_ENV
        .iter()
        .filter_map(|key| ctx.var(key).map(|value| ((*key).to_string(), json!(value))))
        .collect();
    if ctx.var("SSH_CONNECTION").is_some() {
        env.insert("SSH".into(), json!(true));
    }
    p.insert("env".into(), Value::Object(env));
    p.insert("procs".into(), json!(process_chain(ctx)));
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    p.insert("ts".into(), json!(ts));
    Value::Object(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// An environment in which no program is found.
    fn no_path() -> BTreeMap<String, String> {
        BTreeMap::from([("PATH".to_string(), "/nonexistent".to_string())])
    }

    #[test]
    fn without_ps_there_is_no_chain() {
        let ctx = Ctx {
            home: ".".into(),
            cwd: ".".into(),
            env: no_path(),
            ..Ctx::from_process()
        };
        assert_eq!(process_chain(&ctx), Vec::<String>::new());
    }

    #[test]
    fn strips_credentials_from_remotes() {
        for (url, expected) in [
            (
                "https://x-access-token:ghs_secret@github.com/o/r.git",
                "https://github.com/o/r.git",
            ),
            ("https://user@host/o/r", "https://host/o/r"),
            ("https://github.com/o/r.git", "https://github.com/o/r.git"),
            ("https://host/path/with@sign", "https://host/path/with@sign"),
            ("git@github.com:o/r.git", "git@github.com:o/r.git"),
        ] {
            assert_eq!(without_credentials(url), expected);
        }
    }

    #[test]
    fn falls_back_to_unknown_host() {
        let ctx = Ctx {
            home: ".".into(),
            cwd: "/".into(),
            env: no_path(),
            ..Ctx::from_process()
        };
        let config = Config::new(String::new(), None);
        let value = build(&ctx, &config, "HEAD");
        let expected = ["unknown", "mac"][usize::from(cfg!(target_os = "macos"))];
        assert_eq!(value["host"], expected);
    }
}
