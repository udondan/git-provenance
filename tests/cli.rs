//! End-to-end tests of the commands, with temporary repositories and keys.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use git_provenance::{Ctx, run};
use tempfile::TempDir;

struct Env {
    dir: TempDir,
    ctx: Ctx,
}

impl Env {
    /// A temporary home with a key pair, and a repository with one commit.
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let gitconfig = dir.path().join("gitconfig");
        std::fs::write(
            &gitconfig,
            "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        let env = BTreeMap::from([
            ("PATH".to_string(), std::env::var("PATH").unwrap()),
            ("HOME".to_string(), dir.path().display().to_string()),
            (
                "GIT_CONFIG_GLOBAL".to_string(),
                gitconfig.display().to_string(),
            ),
            ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
            ("USER".to_string(), "tester".to_string()),
        ]);
        let ctx = Ctx {
            home: dir.path().join("config"),
            cwd: dir.path().join("repo"),
            env,
            gh: "gh".into(),
        };
        let env = Env { dir, ctx };
        ok(&env.ctx, &["keygen", "test-box"]);
        env.git_in(dir_of(&env, ""), &["init", "-q", "repo"]);
        env.commit("repo");
        env
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    fn at(&self, sub: &str) -> Ctx {
        Ctx {
            cwd: self.path(sub),
            ..self.ctx.clone()
        }
    }

    fn git_in(&self, cwd: PathBuf, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(&self.ctx.env)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn git(&self, sub: &str, args: &[&str]) -> String {
        self.git_in(self.path(sub), args)
    }

    fn commit(&self, sub: &str) {
        self.git(sub, &["commit", "-q", "--allow-empty", "-m", "test"]);
    }

    fn note(&self, sub: &str) -> String {
        self.git(sub, &["notes", "--ref=meta", "show", "HEAD"])
    }
}

fn dir_of(env: &Env, sub: &str) -> PathBuf {
    env.path(sub)
}

/// Runs a command line: exit code, stdout, stderr.
fn exec(ctx: &Ctx, args: &[&str], stdin: &str) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(ctx, &args, &mut stdin.as_bytes(), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn ok(ctx: &Ctx, args: &[&str]) -> String {
    let (code, out, err) = exec(ctx, args, "");
    assert_eq!(code, 0, "{args:?}: {err}");
    out
}

fn fails(ctx: &Ctx, args: &[&str]) -> String {
    let (code, _, err) = exec(ctx, args, "");
    assert_eq!(code, 1, "{args:?} should fail");
    err
}

fn json_of(output: &str) -> serde_json::Value {
    let start = output.find('{').unwrap();
    let end = output.rfind('}').unwrap();
    serde_json::from_str(&output[start..=end]).unwrap()
}

#[test]
fn usage() {
    let env = Env::new();
    for args in [&[][..], &["nope"][..]] {
        let (code, _, err) = exec(&env.ctx, args, "");
        assert_eq!(code, 2);
        assert!(err.contains("git-provenance <command>"));
    }
}

#[test]
fn keygen_writes_private_files_once() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let identity = env.ctx.home.join("identity.txt");
    let mode = std::fs::metadata(&identity).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let config_mode = std::fs::metadata(env.ctx.home.join("config.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(config_mode & 0o777, 0o600);
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(env.ctx.home.join("config.json")).unwrap())
            .unwrap();
    assert_eq!(config["host_label"], "test-box");
    assert!(config["recipient"].as_str().unwrap().starts_with("age1pq1"));
    assert_eq!(config["obf_key"].as_str().unwrap().len(), 64);
    assert!(fails(&env.ctx, &["keygen"]).contains("refusing to overwrite"));
}

#[test]
fn stamps_and_shows_a_commit() {
    let env = Env::new();
    let ctx = env.at("repo");
    let mut with_env = ctx.clone();
    for (k, v) in [
        ("CLAUDE_CODE_SESSION_ID", "session-1"),
        ("GIT_PROVENANCE_INITIATOR", "o/r#1"),
        ("SSH_CONNECTION", "1.2.3.4 1 5.6.7.8 22"),
        ("SECRET_TOKEN", "must-not-leak"),
    ] {
        with_env.env.insert(k.into(), v.into());
    }
    ok(&with_env, &["stamp"]);
    let note = env.note("repo");
    assert!(!note.contains("must-not-leak"));

    let shown = json_of(&ok(&ctx, &["show"]));
    assert_eq!(shown["host"], "test-box");
    assert_eq!(shown["user"], "tester");
    assert_eq!(shown["branch"], "main");
    assert_eq!(
        shown["path"],
        env.path("repo")
            .canonicalize()
            .unwrap()
            .display()
            .to_string()
    );
    assert_eq!(shown["env"]["CLAUDE_CODE_SESSION_ID"], "session-1");
    assert_eq!(shown["env"]["GIT_PROVENANCE_INITIATOR"], "o/r#1");
    assert_eq!(shown["env"]["SSH"], true);
    assert!(shown["env"].get("SECRET_TOKEN").is_none());
    assert!(shown.get("worktree").is_none());
    assert_ne!(shown["procs"], serde_json::json!([]));

    // A stamp stays unless forced.
    ok(&ctx, &["stamp"]);
    assert_eq!(env.note("repo"), note);
    ok(&ctx, &["stamp", "HEAD", "--force"]);
    assert_ne!(env.note("repo"), note);

    let printed = ok(&ctx, &["stamp", "--print"]);
    let decoded = json_of(&ok(&ctx, &["decode", printed.trim()]));
    assert_eq!(decoded["host"], "test-box");
    let (code, out, _) = exec(&ctx, &["decode"], &printed);
    assert_eq!(code, 0);
    assert_eq!(json_of(&out)["host"], "test-box");
}

#[test]
fn records_worktrees() {
    let env = Env::new();
    env.git("repo", &["worktree", "add", "-q", "-b", "feature", "../wt"]);
    env.commit("wt");
    let ctx = env.at("wt");
    ok(&ctx, &["stamp"]);
    let shown = json_of(&ok(&ctx, &["show", "HEAD"]));
    assert_eq!(shown["worktree"], true);
    assert_eq!(shown["branch"], "feature");
    assert_eq!(
        shown["main_repo"],
        env.path("repo")
            .canonicalize()
            .unwrap()
            .display()
            .to_string()
    );
}

#[test]
fn config_from_the_environment() {
    let env = Env::new();
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(env.ctx.home.join("config.json")).unwrap())
            .unwrap();
    let mut ctx = env.at("repo");
    ctx.home = env.path("config");
    std::fs::rename(
        env.ctx.home.join("config.json"),
        env.path("config.json.moved"),
    )
    .unwrap();
    assert!(fails(&ctx, &["stamp"]).contains("cannot read"));
    for (k, v) in [
        (
            "GIT_PROVENANCE_RECIPIENT",
            config["recipient"].as_str().unwrap(),
        ),
        (
            "GIT_PROVENANCE_OBF_KEY",
            config["obf_key"].as_str().unwrap(),
        ),
        ("GIT_PROVENANCE_HOST_LABEL", "cloud"),
        ("GIT_PROVENANCE_NOTES_REF", "other"),
    ] {
        ctx.env.insert(k.into(), v.into());
    }
    ok(&ctx, &["stamp"]);
    env.git("repo", &["notes", "--ref=other", "show", "HEAD"]);
    assert_eq!(json_of(&ok(&ctx, &["show"]))["host"], "cloud");
}

#[test]
fn environment_overrides_the_config_file() {
    let env = Env::new();
    let mut ctx = env.at("repo");
    ctx.env
        .insert("GIT_PROVENANCE_NOTES_REF".into(), "elsewhere".into());
    ok(&ctx, &["stamp"]);
    env.git("repo", &["notes", "--ref=elsewhere", "show", "HEAD"]);
    assert_eq!(json_of(&ok(&ctx, &["show"]))["host"], "test-box");
}

#[test]
fn rejects_broken_configs() {
    let env = Env::new();
    let ctx = env.at("repo");
    let path = env.ctx.home.join("config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let write = |config: &serde_json::Value| {
        std::fs::write(&path, serde_json::to_string(config).unwrap()).unwrap();
    };
    std::fs::write(&path, "not json").unwrap();
    fails(&ctx, &["stamp"]);
    config["obf_key"] = "abc".into();
    write(&config);
    assert!(fails(&ctx, &["stamp"]).contains("64 hex characters"));
    config["obf_key"] = "zz".repeat(32).into();
    write(&config);
    assert!(fails(&ctx, &["stamp"]).contains("invalid digit"));
}

#[test]
fn reports_missing_and_broken_stamps() {
    let env = Env::new();
    let ctx = env.at("repo");
    assert!(fails(&ctx, &["show"]).contains("no stamp"));
    assert!(fails(&ctx, &["show", "nope"]).contains("unknown revision"));
    let out = ok(&ctx, &["decode", "garbage!"]);
    assert!(out.contains("cannot decode the stamp"));
    // Outside of a repository there is nothing to attach the note to.
    let outside = env.at("");
    assert!(fails(&outside, &["stamp"]).contains("git notes add failed"));
}

#[test]
fn needs_the_private_key() {
    let env = Env::new();
    let ctx = env.at("repo");
    let identity = env.ctx.home.join("identity.txt");
    std::fs::remove_file(&identity).unwrap();
    assert!(fails(&ctx, &["show"]).contains("no private key"));
    assert!(fails(&ctx, &["decode", "x"]).contains("no private key"));
}

#[test]
fn pushes_and_merges_notes() {
    let env = Env::new();
    env.git_in(env.path(""), &["init", "-q", "--bare", "remote.git"]);
    env.git("repo", &["remote", "add", "origin", "../remote.git"]);
    env.git("repo", &["push", "-q", "origin", "main"]);
    let ctx = env.at("repo");

    // A token in the URL of the remote stays out of the stamp.
    env.git(
        "repo",
        &[
            "remote",
            "set-url",
            "origin",
            "https://x:token123@example.com/o/r.git",
        ],
    );
    let printed = ok(&ctx, &["stamp", "--print"]);
    let remote = json_of(&ok(&ctx, &["decode", printed.trim()]))["remote"].clone();
    assert_eq!(remote, "https://example.com/o/r.git");
    env.git("repo", &["remote", "set-url", "origin", "../remote.git"]);

    // Nothing to push yet.
    ok(&ctx, &["pre-push", "origin"]);
    assert!(fails(&ctx, &["pre-push"]).contains("usage"));

    ok(&ctx, &["stamp"]);
    let (code, _, err) = exec(
        &ctx,
        &["pre-push", "origin"],
        "refs/heads/main abc refs/heads/main def\n",
    );
    assert_eq!(code, 0, "{err}");

    // A second clone stamps another commit and merges the remote notes.
    env.git_in(env.path(""), &["clone", "-q", "remote.git", "clone"]);
    env.commit("clone");
    let clone = env.at("clone");
    ok(&clone, &["stamp"]);
    ok(&clone, &["pre-push", "origin"]);
    env.git("clone", &["push", "-q", "origin", "main"]);

    // A third clone without local notes finds both stamps on the remote.
    env.git_in(env.path(""), &["clone", "-q", "remote.git", "third"]);
    let third = env.at("third");
    let head = json_of(&ok(&third, &["show", "HEAD"]));
    assert_eq!(head["host"], "test-box");
    let first = json_of(&ok(&third, &["show", "HEAD~1"]));
    assert_eq!(first["branch"], "main");

    // A remote that is gone.
    env.git("repo", &["remote", "set-url", "origin", "../gone.git"]);
    assert!(fails(&ctx, &["pre-push", "origin"]).contains("pushing the notes failed"));
}

/// A stand-in for the GitHub CLI that answers from files in `dir`.
fn fake_gh(dir: &Path, script: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("gh");
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

#[test]
fn shows_the_stamps_of_a_pull_request() {
    use base64::Engine;
    let env = Env::new();
    let ctx = env.at("repo");
    ok(&ctx, &["stamp"]);
    let stamped = env.git("repo", &["rev-parse", "HEAD"]);
    let note = env.note("repo");
    // GitHub wraps the base64 of a blob.
    let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{note}\n{note}\n"));
    let wrapped = format!("{}\n{}", &encoded[..20], &encoded[20..]);
    let unstamped = "0".repeat(40);
    let fanout = format!("{}/{}", &stamped[..2], &stamped[2..]);
    std::fs::write(
        env.path("tree.json"),
        format!(r#"{{"tree":[{{"type":"tree","path":"x","sha":"t"}},{{"type":"blob","path":"{fanout}","sha":"blob1"}}]}}"#),
    )
    .unwrap();
    std::fs::write(env.path("blob.txt"), wrapped).unwrap();
    let dir = env.path("");
    let gh = fake_gh(
        &dir,
        &format!(
            r#"case "$*" in
  "pr view 12 -R o/r --json commits --jq .commits[].oid") printf '{stamped}\n{unstamped}\n' ;;
  "pr view 13 -R o/r --json commits --jq .commits[].oid") printf '{unstamped}\n' ;;
  "api repos/o/r/git/ref/notes/meta --jq .object.sha") echo notescommit ;;
  "api repos/o/r/git/commits/notescommit --jq .tree.sha") echo treesha ;;
  "api repos/o/r/git/trees/treesha?recursive=1") cat {dir}/tree.json ;;
  "api repos/o/r/git/blobs/blob1 --jq .content") cat {dir}/blob.txt ;;
  *) exit 1 ;;
esac"#,
            dir = dir.display()
        ),
    );
    let pr_ctx = Ctx { gh, ..ctx.clone() };
    let out = ok(&pr_ctx, &["show", "https://github.com/o/r/pull/12"]);
    assert_eq!(out.matches("\"host\": \"test-box\"").count(), 2);
    assert!(out.contains(&format!("{unstamped}: no stamp")));
    assert!(fails(&pr_ctx, &["show", "o/r#13"]).contains("no stamps in this pull request"));
    assert!(fails(&pr_ctx, &["show", "o/r#14"]).contains("cannot read the pull request"));
}

#[test]
fn binary_entry_point() {
    let env = Env::new();
    let bin = env!("CARGO_BIN_EXE_git-provenance");
    let run_bin = |vars: &[(&str, String)], args: &[&str]| {
        Command::new(bin)
            .args(args)
            .current_dir(env.path("repo"))
            .env_clear()
            .envs(&env.ctx.env)
            // Keeps the coverage measurement of the binary.
            .envs(
                std::env::vars()
                    .filter(|(k, _)| k.starts_with("LLVM_") || k.starts_with("CARGO_LLVM_COV")),
            )
            .envs(vars.iter().cloned())
            .output()
            .unwrap()
    };
    let out = run_bin(&[], &[]);
    assert_eq!(out.status.code(), Some(2));
    let home = ("GIT_PROVENANCE_HOME", env.ctx.home.display().to_string());
    let out = run_bin(&[home], &["stamp", "--print"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Without GIT_PROVENANCE_HOME the config is in ~/.config/git-provenance.
    let out = run_bin(&[], &["stamp", "--print"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains(".config/git-provenance/config.json"));
}

/// Commits a change of `file` in the repository `sub`.
fn change(env: &Env, sub: &str, file: &str, text: &str) {
    std::fs::write(env.path(sub).join(file), text).unwrap();
    env.git(sub, &["add", file]);
    env.git(sub, &["commit", "-q", "-m", &format!("change {file}")]);
}

#[test]
fn finds_stamps_after_a_rebase() {
    let env = Env::new();
    let ctx = env.at("repo");
    env.git_in(env.path(""), &["init", "-q", "--bare", "remote.git"]);
    env.git("repo", &["remote", "add", "origin", "../remote.git"]);
    env.git("repo", &["checkout", "-q", "-b", "feature"]);
    // Settings of the stamping machine don't change the key.
    for (key, value) in [
        ("diff.context", "0"),
        ("diff.renames", "false"),
        ("diff.interHunkContext", "5"),
        ("diff.suppressBlankEmpty", "true"),
        ("core.quotePath", "false"),
    ] {
        env.git("repo", &["config", key, value]);
    }
    change(&env, "repo", "café.txt", "1\n2\n3\n4\n5\n");
    change(&env, "repo", "café.txt", "1\n2\nthree\n4\n5\n");
    ok(&ctx, &["stamp"]);
    let before = env.git("repo", &["rev-parse", "HEAD"]);

    // main moves on, the branch is rebased: a new commit id without a note.
    env.git("repo", &["checkout", "-q", "main"]);
    change(&env, "repo", "b.txt", "main\n");
    env.git("repo", &["checkout", "-q", "feature"]);
    env.git("repo", &["rebase", "-q", "main"]);
    let after = env.git("repo", &["rev-parse", "HEAD"]);
    assert_ne!(before, after);
    let out = ok(&ctx, &["show"]);
    assert!(
        out.starts_with(&format!("{after} (matched by patch id)\n")),
        "{out}"
    );
    assert_eq!(json_of(&out)["commit"], before.as_str());

    // Another clone, which has neither the notes nor the blob of the key.
    env.git("repo", &["push", "-q", "origin", "main", "feature"]);
    ok(&ctx, &["pre-push", "origin"]);
    env.git_in(
        env.path(""),
        &["clone", "-q", "-b", "feature", "remote.git", "other"],
    );
    let other = env.at("other");
    let out = ok(&other, &["show"]);
    assert!(out.contains("(matched by patch id)"), "{out}");
    assert_eq!(json_of(&out)["commit"], before.as_str());
}

#[test]
fn finds_stamps_of_a_rebased_pull_request() {
    use base64::Engine;
    let env = Env::new();
    let ctx = env.at("repo");
    // A binary file too: its index line is part of the patch id.
    std::fs::write(env.path("repo").join("b.bin"), [0u8, 1, 2, 255]).unwrap();
    env.git("repo", &["add", "b.bin"]);
    change(&env, "repo", "a.txt", "stamped\n");
    ok(&ctx, &["stamp"]);
    let note = env.note("repo");
    // The note of the key: the second entry besides the one of the commit.
    let stamped = env.git("repo", &["rev-parse", "HEAD"]);
    let list = env.git("repo", &["notes", "--ref=meta", "list"]);
    let key = list
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(_, object)| object)
        .find(|object| *object != stamped)
        .unwrap()
        .to_string();
    // The pull request shows the commit after a rebase, under a new id.
    let rebased = "1".repeat(40);
    let patch = env.git("repo", &["format-patch", "-1", "--stdout", "HEAD"]);
    std::fs::write(env.path("patch.txt"), patch).unwrap();
    std::fs::write(
        env.path("tree.json"),
        format!(
            r#"{{"tree":[{{"type":"blob","path":"{}/{}","sha":"blob1"}}]}}"#,
            &key[..2],
            &key[2..]
        ),
    )
    .unwrap();
    std::fs::write(
        env.path("blob.txt"),
        base64::engine::general_purpose::STANDARD.encode(&note),
    )
    .unwrap();
    let dir = env.path("");
    let gh = fake_gh(
        &dir,
        &format!(
            r#"case "$*" in
  "pr view 5 -R o/r --json commits --jq .commits[].oid") echo {rebased} ;;
  "api repos/o/r/git/ref/notes/meta --jq .object.sha") echo notescommit ;;
  "api repos/o/r/git/commits/notescommit --jq .tree.sha") echo treesha ;;
  "api repos/o/r/git/trees/treesha?recursive=1") cat {dir}/tree.json ;;
  "api -H Accept: application/vnd.github.patch repos/o/r/commits/{rebased}") cat {dir}/patch.txt ;;
  "api repos/o/r/git/blobs/blob1 --jq .content") cat {dir}/blob.txt ;;
  *) exit 1 ;;
esac"#,
            dir = dir.display()
        ),
    );
    let pr_ctx = Ctx { gh, ..ctx };
    let out = ok(&pr_ctx, &["show", "o/r#5"]);
    assert!(
        out.starts_with(&format!("{rebased} (matched by patch id)\n")),
        "{out}"
    );
    assert_eq!(json_of(&out)["commit"], stamped.as_str());
}

#[test]
fn logs_failures() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let ctx = env.at("repo");
    ok(&ctx, &["stamp"]);
    let remote = "https://x-access-token:secret@127.0.0.1:9/gone.git?access_token=secret";
    let err = fails(&ctx, &["pre-push", remote]);
    assert!(err.contains("pushing the notes failed: "), "{err}");
    assert!(!err.contains("secret"), "{err}");
    let path = env.ctx.home.join("log");
    let log = std::fs::read_to_string(&path).unwrap();
    assert!(
        log.contains("pre-push https://127.0.0.1:9/gone.git: pushing the notes failed"),
        "{log}"
    );
    assert!(!log.contains("secret"), "{log}");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn keeps_every_stamp_of_the_same_changes() {
    let env = Env::new();
    let ctx = env.at("repo");
    change(&env, "repo", "a.txt", "same\n");
    ok(&ctx, &["stamp"]);
    ok(&ctx, &["stamp", "--force"]);
    let head = env.git("repo", &["rev-parse", "HEAD"]);
    let list = env.git("repo", &["notes", "--ref=meta", "list"]);
    let key = list
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(_, object)| object)
        .find(|object| *object != head)
        .unwrap()
        .to_string();
    let note = env.git("repo", &["notes", "--ref=meta", "show", &key]);
    assert_eq!(note.lines().count(), 2, "{note}");
    // The commit itself has the new stamp only.
    assert_eq!(env.note("repo").lines().count(), 1);
}

#[test]
fn files_kept_stamps_under_the_new_changes() {
    let env = Env::new();
    let ctx = env.at("repo");
    env.git("repo", &["config", "notes.rewriteRef", "refs/notes/meta"]);
    change(&env, "repo", "a.txt", "first\n");
    ok(&ctx, &["stamp"]);
    let stamp = env.note("repo");
    // The amend copies the note, and changes the patch id.
    std::fs::write(env.path("repo").join("a.txt"), "amended\n").unwrap();
    env.git("repo", &["commit", "-q", "-a", "--amend", "--no-edit"]);
    ok(&ctx, &["stamp"]);
    assert_eq!(env.note("repo"), stamp);
    let list = env.git("repo", &["notes", "--ref=meta", "list"]);
    let keys: Vec<&str> = list
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(_, object)| object)
        .filter(|object| env.git("repo", &["cat-file", "-t", object]) == "blob")
        .collect();
    // Keys of both diffs, each with the stamp of the first commit.
    assert_eq!(keys.len(), 2, "{list}");
    for key in keys {
        assert_eq!(
            env.git("repo", &["notes", "--ref=meta", "show", key]),
            stamp
        );
    }
}

#[test]
fn prefers_the_stamp_of_the_commit_on_the_remote() {
    let env = Env::new();
    let ctx = env.at("repo");
    env.git_in(env.path(""), &["init", "-q", "--bare", "remote.git"]);
    env.git("repo", &["remote", "add", "origin", "../remote.git"]);
    change(&env, "repo", "a.txt", "base\n");
    change(&env, "repo", "a.txt", "picked\n");
    ok(&ctx, &["stamp"]);
    let stamped = env.git("repo", &["rev-parse", "HEAD"]);
    env.git("repo", &["push", "-q", "origin", "main"]);
    ok(&ctx, &["pre-push", "origin"]);

    // A clone stamps a cherry-pick with the same changes, locally only.
    env.git_in(env.path(""), &["clone", "-q", "remote.git", "other"]);
    let other = env.at("other");
    env.git("other", &["checkout", "-q", "-b", "pick", "HEAD~1"]);
    env.git("other", &["cherry-pick", "-x", &stamped]);
    ok(&other, &["stamp"]);

    let out = ok(&other, &["show", &stamped]);
    assert!(out.starts_with(&format!("{stamped}\n")), "{out}");
    assert_eq!(json_of(&out)["commit"], stamped.as_str());
}
