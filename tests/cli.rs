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
    /// A temporary home with a key, and a repository with one commit.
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
            // Nothing listens here: tests never reach GitHub.
            api: "http://127.0.0.1:9".into(),
            // Runs the program and comes back.
            replace: |program| program.status().map(|_| ()),
        };
        let env = Env { dir, ctx };
        ok(&env.ctx, &["keygen", "test-box"]);
        env.git_in(dir_of(&env, ""), &["init", "-q", "repo"]);
        env.commit("repo");
        env
    }

    fn config(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.ctx.home.join("config.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn write_config(&self, config: &serde_json::Value) {
        std::fs::write(self.ctx.home.join("config.json"), config.to_string()).unwrap();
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
fn help_and_version() {
    let env = Env::new();
    for flag in ["--help", "-h"] {
        assert!(ok(&env.ctx, &[flag]).starts_with("git-provenance <command>"));
    }
    for flag in ["--version", "-V"] {
        let version = format!("git-provenance {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(ok(&env.ctx, &[flag]), version);
    }
}

#[test]
fn prints_completion_scripts() {
    let mut env = Env::new();
    let commands: Vec<&str> = git_provenance::USAGE
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| !word.starts_with('-'))
        .collect();
    assert!(commands.contains(&"completion"));
    for shell in ["bash", "zsh", "fish"] {
        let script = ok(&env.ctx, &["completion", shell]);
        for command in &commands {
            assert!(script.contains(command), "{shell}: {command}");
        }
        // By its path, and as a login shell.
        for name in [format!("/usr/bin/{shell}"), format!("-{shell}")] {
            assert_eq!(ok(&env.ctx, &["completion", &name]), script);
        }
    }
    let usage = "usage: completion bash|zsh|fish";
    assert!(fails(&env.ctx, &["completion", "/bin/sh"]).contains(usage));
    assert!(fails(&env.ctx, &["completion"]).contains(usage));
    env.ctx.env.insert("SHELL".into(), "/bin/zsh".into());
    assert!(ok(&env.ctx, &["completion"]).starts_with("#compdef git-provenance\n"));
}

#[test]
fn completes_in_bash() {
    let env = Env::new();
    env.git("repo", &["branch", "feature"]);
    // A ref name must not run as a command.
    env.git("repo", &["branch", "fe$(touch${IFS}pwned)"]);
    env.git("repo", &["remote", "add", "origin", "/nowhere"]);
    env.git_in(env.path(""), &["init", "-q", "other"]);
    env.commit("other");
    env.git("other", &["branch", "elsewhere"]);
    env.git("other", &["remote", "add", "upstream", "/nowhere"]);
    // `__git` is the wrapper of git's completion, here for `git -C ../other`.
    let script = ok(&env.ctx, &["completion", "bash"])
        + "[[ $2 != -C || $3 != ../other ]] || __git() { git -C ../other \"$@\"; }\n"
        + "COMP_WORDS=(\"$@\"); COMP_CWORD=$(($# - 1)); _git_provenance\n"
        + "((${#COMPREPLY[@]} == 0)) || printf '%s|' \"${COMPREPLY[@]}\"\n";
    let complete = |words: &[&str]| {
        let mut args = vec!["-c", &script, "bash"];
        args.extend(words);
        let out = Command::new("bash")
            .args(args)
            .current_dir(env.path("repo"))
            .env_clear()
            .envs(&env.ctx.env)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{words:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let bin = "git-provenance";
    for (words, expected) in [
        (
            &[bin, ""][..],
            "keygen|stamp|pre-push|show|resume|decode|completion|",
        ),
        (&[bin, "s"], "stamp|show|"),
        (&[bin, "--"], "--help|--version|"),
        (
            &[bin, "keygen", "--"],
            "--encryption|--obfuscation|--profile|--rotate|",
        ),
        (&[bin, "keygen", ""], ""),
        (
            &[bin, "keygen", "--encryption", ""],
            "symmetric|pq|x25519|none|",
        ),
        (&[bin, "keygen", "--obfuscation", "f"], "full|"),
        (&[bin, "stamp", "--"], "--print|--force|"),
        (&[bin, "stamp", "--print", "H"], "HEAD|"),
        (&[bin, "show", "fea"], "feature|"),
        (&[bin, "show", "HEAD", ""], ""),
        (&[bin, "resume", "--"], "--print|"),
        (&[bin, "resume", "fea"], "feature|"),
        (&[bin, "pre-push", ""], "origin|"),
        (&[bin, "completion", ""], "bash|zsh|fish|"),
        (&[bin, "decode", ""], ""),
        // The completion of git does not add the space itself.
        (&["git", "provenance", "st"], "stamp |"),
        (
            &["git", "-C", ".", "provenance", "show", "fea"],
            "feature |",
        ),
        (
            &["git", "-C", "../other", "provenance", "show", "e"],
            "elsewhere |",
        ),
        (
            &["git", "-C", "../other", "provenance", "pre-push", ""],
            "upstream |",
        ),
        (&["git", "other", ""], ""),
    ] {
        assert_eq!(complete(words), expected, "{words:?}");
    }
    assert!(complete(&[bin, "show", "fe$"]).contains(r"fe\$\(touch"));
    assert!(!env.path("repo/pwned").exists());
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
    let config = env.config();
    assert_eq!(config["host_label"], "test-box");
    assert!(config["key"].as_str().unwrap().starts_with("symmetric:"));
    assert_eq!(config["obfuscation"], "light");
    assert_eq!(config["obf_key"].as_str().unwrap().len(), 64);
    assert!(fails(&env.ctx, &["keygen"]).contains("refusing to overwrite"));
}

#[test]
fn keygen_rejects_bad_arguments() {
    let mut env = Env::new();
    env.ctx.home = env.path("new");
    for (args, message) in [
        (&["--encryption"][..], "usage: keygen"),
        (&["--obfuscation"], "usage: keygen"),
        (&["--nope"], "usage: keygen"),
        (&["mac", "pi"], "usage: keygen"),
        (&["--encryption", "rsa"], "must be pq, x25519, symmetric"),
        (&["--obfuscation", "much"], "must be full, light or none"),
        (&["--rotate"], "cannot read"),
        (&["--profile"], "usage: keygen"),
        (&["--profile", "a"], "cannot read"),
        (&["--profile", ""], "letters, digits"),
        (&["--profile", "--rotate"], "letters, digits"),
        (&["--profile", "a b"], "letters, digits"),
        (&["--profile", "a", "mac"], "the same for all profiles"),
    ] {
        let args = [&["keygen"], args].concat();
        assert!(fails(&env.ctx, &args).contains(message), "{args:?}");
    }
    // Errors are logged there, but nothing else is written.
    assert!(!env.ctx.home.join("identity.txt").exists());
    assert!(!env.ctx.home.join("config.json").exists());
}

#[test]
fn stamps_with_every_encryption() {
    let mut env = Env::new();
    for (method, notice, reads_with_config) in [
        ("pq", "Keep identity.txt on this machine only", false),
        ("x25519", "Keep identity.txt on this machine only", false),
        ("symmetric", "Keep config.json secret", true),
        ("none", "WARNING: stamps are not encrypted", true),
    ] {
        env.ctx.home = env.path(method);
        let args = ["keygen", "--encryption", method, "--obfuscation", "none"];
        assert!(ok(&env.ctx, &args).contains(notice), "{method}");
        assert!(env.config().get("obf_key").is_none());
        let ctx = env.at("repo");
        ok(&ctx, &["stamp", "--force"]);
        assert_eq!(json_of(&ok(&ctx, &["show"]))["user"], "tester");
        // A machine that only got the config.
        std::fs::remove_file(env.ctx.home.join("identity.txt")).unwrap();
        if reads_with_config {
            assert_eq!(json_of(&ok(&ctx, &["show"]))["user"], "tester");
        } else {
            assert!(ok(&ctx, &["show"]).contains("no key in identity.txt"));
        }
    }
}

/// The first line of the output of `show`, without the id of the commit.
fn mark(shown: &str) -> &str {
    let line = shown.lines().next().unwrap();
    line.split_once(' ').map_or("", |(_, mark)| mark)
}

#[test]
fn stamps_with_the_profile_of_the_repository() {
    let mut env = Env::new();
    for method in ["pq", "x25519", "symmetric", "none"] {
        let args = ["keygen", "--profile", method, "--encryption", method];
        let out = ok(&env.ctx, &args);
        assert!(out.contains(&format!("git config provenance.profile {method}")));
        assert!(fails(&env.ctx, &args).contains("exists already"));
        env.git_in(env.path(""), &["init", "-q", method]);
        env.git(method, &["config", "provenance.profile", method]);
        env.commit(method);
        ok(&env.at(method), &["stamp"]);
    }
    let config = env.config();
    assert!(config["key"].as_str().unwrap().starts_with("symmetric:"));
    let profiles = config["profiles"].as_object().unwrap();
    for (name, profile) in profiles {
        assert!(profile["key"].as_str().unwrap().starts_with(name));
        assert!(profile.get("obf_key").is_none(), "it is shared");
    }
    let note = |ctx: &Ctx| ok(ctx, &["stamp", "--print"]).trim().len();
    let repo = env.at("repo");
    assert!(note(&env.at("pq")) > 1000 && note(&repo) < 1000);

    // The variable wins; an empty one selects the default profile.
    let mut ctx = env.at("pq");
    let mut set = |value: &str| {
        ctx.env
            .insert("GIT_PROVENANCE_PROFILE".into(), value.into());
        note(&ctx)
    };
    assert!(set("none") < set("x25519"));
    assert!(set("") < 1000);
    // A key from the environment is the only one there.
    let mut ctx = env.at("pq");
    let key = config["key"].as_str().unwrap();
    ctx.env.insert("GIT_PROVENANCE_KEY".into(), key.into());
    ctx.env
        .insert("GIT_PROVENANCE_OBFUSCATION".into(), "none".into());
    assert!(note(&ctx) < 1000);

    // Worktrees share the choice.
    env.git("pq", &["worktree", "add", "-q", "../linked"]);
    assert!(note(&env.at("linked")) > 1000);

    // The identity file alone reads them all, wherever `show` runs.
    let stamps: Vec<(&str, String)> = ["pq", "x25519", "symmetric", "none"]
        .map(|name| (name, env.note(name)))
        .into();
    let home = env.path("backup");
    std::fs::create_dir(&home).unwrap();
    let identity = |home: &Path| home.join("identity.txt");
    std::fs::copy(identity(&env.ctx.home), identity(&home)).unwrap();
    env.ctx.home = home;
    env.write_config(&serde_json::json!({"key": "none", "obfuscation": "none"}));
    for (name, stamp) in stamps {
        let shown = ok(&env.ctx, &["decode", &stamp]);
        assert_eq!(json_of(&shown)["user"], "tester");
        let expected = if name == "none" {
            "(not encrypted)"
        } else {
            ""
        };
        assert_eq!(mark(&shown), expected, "{name}");
    }
}

#[test]
fn an_unknown_profile_only_stops_stamps() {
    let env = Env::new();
    let ctx = env.at("repo");
    ok(&ctx, &["stamp"]);
    env.git("repo", &["config", "provenance.profile", "gone"]);
    assert!(fails(&ctx, &["stamp", "--force"]).contains("unknown profile gone"));
    assert_eq!(json_of(&ok(&ctx, &["show"]))["user"], "tester");
    let args = ["keygen", "--rotate", "--profile", "gone"];
    assert!(fails(&ctx, &args).contains("unknown profile gone"));
}

#[test]
fn rotates_the_key_of_a_profile() {
    let env = Env::new();
    let mut ctx = env.at("repo");
    let mut config = env.config();
    // The default profile needs no `obf_key`, so the new one gets its own.
    config["obfuscation"] = "none".into();
    config.as_object_mut().unwrap().remove("obf_key");
    env.write_config(&config);
    let keygen = ["keygen", "--profile", "work", "--obfuscation", "full"];
    ok(&ctx, &keygen);
    env.git("repo", &["config", "provenance.profile", "work"]);
    let old = env.config()["profiles"]["work"].clone();
    assert_eq!(old["obf_key"].as_str().unwrap().len(), 64);
    let mut stamps = vec![ok(&ctx, &["stamp", "--print"])];
    let args = [
        "keygen",
        "--rotate",
        "--profile",
        "work",
        "--encryption",
        "x25519",
    ];
    ok(&ctx, &args);
    let new = env.config();
    for (name, value) in config.as_object().unwrap() {
        assert_eq!(&new[name], value, "the default profile stays");
    }
    let work = &new["profiles"]["work"];
    assert!(work["key"].as_str().unwrap().starts_with("x25519:"));
    assert_eq!(work["obfuscation"], "full");
    assert_eq!(work["obf_key"], old["obf_key"]);
    stamps.push(ok(&ctx, &["stamp", "--print"]));
    // The variable overrides the obfuscation of a profile, too.
    ctx.env
        .insert("GIT_PROVENANCE_OBFUSCATION".into(), "none".into());
    let plain = ok(&ctx, &["stamp", "--print"]);
    assert!(plain.starts_with('E'), "the plain header: {plain}");
    stamps.push(plain);
    for stamp in stamps {
        let shown = ok(&ctx, &["decode", stamp.trim()]);
        assert_eq!(json_of(&shown)["user"], "tester");
    }
}

#[test]
fn reads_the_stamps_of_another_setup() {
    let env = Env::new();
    let mut other = env.at("repo");
    other.home = env.path("other");
    ok(&other, &["keygen", "--encryption", "x25519"]);
    let foreign = ok(&other, &["stamp", "--print"]);
    let ctx = env.at("repo");
    let own = ok(&ctx, &["stamp", "--print"]);
    // One that can't be read doesn't hide the other.
    let both = format!("{foreign}{own}");
    let shown = ok(&ctx, &["decode", &both]);
    assert!(shown.contains("no key in identity.txt"));
    assert_eq!(shown.matches("\"tester\"").count(), 1);

    let identity = env.ctx.home.join("identity.txt");
    let read = |path: &Path| std::fs::read_to_string(path).unwrap();
    let merged = read(&identity) + &read(&other.home.join("identity.txt"));
    std::fs::write(&identity, merged).unwrap();
    let shown = ok(&ctx, &["decode", &both]);
    assert_eq!(shown.matches("\"tester\"").count(), 2);
}

#[test]
fn rotates_the_key() {
    let env = Env::new();
    let ctx = env.at("repo");
    let identity = env.ctx.home.join("identity.txt");
    let mut config = env.config();
    config["github_token"] = "token".into();
    env.write_config(&config);
    // As on a machine that only got the config: its key must not be lost.
    std::fs::remove_file(&identity).unwrap();
    let mut stamps = vec![ok(&ctx, &["stamp", "--print"])];
    for args in [
        &["--encryption", "x25519", "--obfuscation", "full"][..],
        &["renamed"],
        &["--encryption", "symmetric", "--obfuscation", "none"],
    ] {
        let old = env.config();
        ok(&ctx, &[&["keygen", "--rotate"], args].concat());
        let new = env.config();
        assert_ne!(new["key"], old["key"]);
        for kept in ["obf_key", "github_token"] {
            assert_eq!(new[kept], config[kept]);
        }
        if args == ["renamed"] {
            assert_eq!(new["host_label"], "renamed");
            assert_eq!(new["obfuscation"], "full");
            assert!(new["key"].as_str().unwrap().starts_with("x25519:"));
        }
        stamps.push(ok(&ctx, &["stamp", "--print"]));
        // Without the end of the last line, as an editor may leave it.
        let text = std::fs::read_to_string(&identity).unwrap();
        std::fs::write(&identity, text.trim_end()).unwrap();
    }
    for stamp in stamps {
        let shown = json_of(&ok(&ctx, &["decode", stamp.trim()]));
        assert_eq!(shown["user"], "tester");
    }
    let text = std::fs::read_to_string(&identity).unwrap();
    assert_eq!(text.matches("symmetric:").count(), 2);
    assert_eq!(text.matches("x25519-private:").count(), 2);
}

#[test]
fn a_failed_rotation_keeps_the_config() {
    let env = Env::new();
    let ctx = env.at("repo");
    let stamp = ok(&ctx, &["stamp", "--print"]);
    let config = env.config();
    // The new config can't be written here.
    let blocked = env.ctx.home.join("config.new");
    std::fs::create_dir(&blocked).unwrap();
    fails(&ctx, &["keygen", "--rotate"]);
    assert_eq!(env.config(), config);
    ok(&ctx, &["decode", stamp.trim()]);
    std::fs::remove_dir(&blocked).unwrap();

    // A symlinked config stays one.
    let (link, target) = (env.ctx.home.join("config.json"), env.path("dotfile.json"));
    std::fs::rename(&link, &target).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    ok(&ctx, &["keygen", "--rotate"]);
    assert!(link.is_symlink());
    assert_ne!(env.config(), config);
}

#[test]
fn explains_the_upgrade_from_0_2() {
    let env = Env::new();
    let mut ctx = env.at("repo");
    env.write_config(&serde_json::json!({"recipient": "age1pq1x", "obf_key": "11".repeat(32)}));
    for args in [&["stamp"][..], &["show"], &["keygen", "--rotate"]] {
        assert!(fails(&ctx, args).contains("version 0.2 or older"));
    }
    ctx.env
        .insert("GIT_PROVENANCE_RECIPIENT".into(), "age1pq1x".into());
    assert!(fails(&ctx, &["stamp"]).contains("GIT_PROVENANCE_KEY"));
}

#[test]
fn stamps_and_shows_a_commit() {
    let env = Env::new();
    let ctx = env.at("repo");
    let mut with_env = ctx.clone();
    for (k, v) in [
        ("CLAUDE_CODE_SESSION_ID", "session-1"),
        // Codex, started by Claude Code: both sessions are recorded.
        ("CODEX_THREAD_ID", "01a297be-8f19-7e83-9e8e-10eeacd4d403"),
        ("CODEX_SANDBOX", "seatbelt"),
        ("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01AbC"),
        ("CODEX_ACCESS_TOKEN", "must-not-leak"),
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
    assert_eq!(
        shown["env"]["CODEX_THREAD_ID"],
        "01a297be-8f19-7e83-9e8e-10eeacd4d403"
    );
    assert_eq!(shown["env"]["CODEX_SANDBOX"], "seatbelt");
    assert_eq!(shown["env"]["CLAUDE_CODE_REMOTE_SESSION_ID"], "cse_01AbC");
    assert_eq!(shown["env"]["GIT_PROVENANCE_INITIATOR"], "o/r#1");
    assert_eq!(shown["env"]["SSH"], true);
    assert!(shown["env"].get("SECRET_TOKEN").is_none());
    assert!(shown["env"].get("CODEX_ACCESS_TOKEN").is_none());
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
    let config = env.config();
    let mut ctx = env.at("repo");
    ctx.home = env.path("config");
    std::fs::rename(
        env.ctx.home.join("config.json"),
        env.path("config.json.moved"),
    )
    .unwrap();
    assert!(fails(&ctx, &["stamp"]).contains("cannot read"));
    for (k, v) in [
        ("GIT_PROVENANCE_KEY", config["key"].as_str().unwrap()),
        ("GIT_PROVENANCE_OBFUSCATION", "full"),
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
    for level in ["light", "none"] {
        ctx.env
            .insert("GIT_PROVENANCE_OBFUSCATION".into(), level.into());
        let stamp = ok(&ctx, &["stamp", "--print"]);
        let shown = json_of(&ok(&ctx, &["decode", stamp.trim()]));
        assert_eq!(shown["host"], "cloud");
    }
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
    let mut config = env.config();
    std::fs::write(env.ctx.home.join("config.json"), "not json").unwrap();
    fails(&ctx, &["stamp"]);
    config["obf_key"] = "abc".into();
    env.write_config(&config);
    assert!(fails(&ctx, &["stamp"]).contains("64 hex characters"));
    config["obf_key"] = "zz".repeat(32).into();
    env.write_config(&config);
    assert!(fails(&ctx, &["stamp"]).contains("invalid digit"));
    config["obf_key"] = "11".repeat(32).into();
    config["key"] = "rsa:AAAA".into();
    env.write_config(&config);
    assert!(fails(&ctx, &["stamp"]).contains("invalid key"));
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
    ok(&ctx, &["keygen", "--rotate", "--encryption", "x25519"]);
    std::fs::write(&identity, "# empty\n").unwrap();
    let stamp = ok(&ctx, &["stamp", "--print"]);
    let missing = "cannot decode the stamp: no key in identity.txt";
    assert!(ok(&ctx, &["decode", &stamp]).contains(missing));
    std::fs::write(&identity, "x").unwrap();
    assert!(fails(&ctx, &["decode", &stamp]).contains("identity.txt: invalid key"));
    std::fs::write(&identity, "obf:x").unwrap();
    assert!(fails(&ctx, &["decode", &stamp]).contains("64 hex characters"));
    std::fs::remove_file(&identity).unwrap();
    assert!(ok(&ctx, &["decode", &stamp]).contains(missing));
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

/// Answers a request in place of the server: method, path and the number of
/// earlier requests with the same method and path.
type Override = Box<dyn Fn(&str, &str, usize) -> Option<(u16, String)> + Send>;

/// A stand-in for the GitHub API of `o/r`, backed by a bare repository.
struct Api {
    url: String,
    /// Method, path and `Authorization` header of every request.
    requests: std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>,
}

impl Api {
    fn new(env: &Env, instead: Override) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = requests.clone();
        let repo = BareRepo {
            dir: env.path("remote.git"),
            env: env.ctx.env.clone(),
        };
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (method, path, auth, body) = read_request(&mut stream);
                let earlier = {
                    let mut log = log.lock().unwrap();
                    let same = |r: &&(String, String, String)| r.0 == method && r.1 == path;
                    let count = log.iter().filter(same).count();
                    log.push((method.clone(), path.clone(), auth));
                    count
                };
                let (status, answer) = instead(&method, &path, earlier)
                    .unwrap_or_else(|| repo.answer(&method, &path, &body));
                write_answer(&mut stream, status, &answer);
            }
        });
        Api { url, requests }
    }

    fn count(&self, method: &str) -> usize {
        let requests = self.requests.lock().unwrap();
        requests.iter().filter(|r| r.0 == method).count()
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> (String, String, String, serde_json::Value) {
    use std::io::{BufRead, Read, Write};
    let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut first = line.split_whitespace().map(String::from);
    let (method, path) = (first.next().unwrap(), first.next().unwrap());
    let (mut auth, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "authorization" => auth = value.into(),
            "content-length" => length = value.parse().unwrap(),
            "expect" => stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body = serde_json::from_slice(&body).unwrap_or_default();
    (method, path, auth, body)
}

fn write_answer(stream: &mut std::net::TcpStream, status: u16, answer: &str) {
    use std::io::Write;
    // The answer of a redirect is its target.
    let location = match status {
        301 => format!("Location: {answer}\r\n"),
        _ => String::new(),
    };
    write!(
        stream,
        "HTTP/1.1 {status} x\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    )
    .unwrap();
}

struct BareRepo {
    dir: PathBuf,
    env: BTreeMap<String, String>,
}

impl BareRepo {
    fn git(&self, args: &[&str], input: &str) -> Option<String> {
        use std::io::Write;
        let mut child = Command::new("git")
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .envs(&self.env)
            .env("GIT_INDEX_FILE", self.dir.join("api-index"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        out.status.success().then(|| text.trim_end().to_string())
    }

    fn answer(&self, method: &str, path: &str, body: &serde_json::Value) -> (u16, String) {
        let path = path.strip_prefix("/repos/o/r/git/").unwrap();
        let (kind, rest) = path.split_once('/').unwrap_or((path, ""));
        let answer = match (method, kind) {
            ("GET", "ref") => self
                .git(
                    &["rev-parse", "-q", "--verify", &format!("refs/{rest}")],
                    "",
                )
                .map(|sha| serde_json::json!({"object": {"sha": sha}}))
                .ok_or(404),
            ("GET", "commits") => {
                let tree = self.git(&["rev-parse", &format!("{rest}^{{tree}}")], "");
                Ok(serde_json::json!({"tree": {"sha": tree}}))
            }
            ("GET", "trees") => {
                let tree = rest.strip_suffix("?recursive=1").unwrap();
                let list = self.git(&["ls-tree", "-r", tree], "").unwrap();
                let entries: Vec<_> = list
                    .lines()
                    .map(|line| {
                        let (meta, path) = line.split_once('\t').unwrap();
                        let sha = meta.split(' ').nth(2).unwrap();
                        serde_json::json!({"type": "blob", "path": path, "sha": sha})
                    })
                    .collect();
                Ok(serde_json::json!({"tree": entries, "truncated": false}))
            }
            ("GET", "blobs") => {
                use base64::Engine;
                let text = self.git(&["cat-file", "-p", rest], "").unwrap() + "\n";
                let content = base64::engine::general_purpose::STANDARD.encode(text);
                Ok(serde_json::json!({"content": content}))
            }
            ("POST", "trees") => Ok(self.create_tree(body)),
            ("POST", "commits") => {
                let mut args = vec!["commit-tree", body["tree"].as_str().unwrap()];
                for parent in body["parents"].as_array().unwrap() {
                    args.extend(["-p", parent.as_str().unwrap()]);
                }
                args.extend(["-m", body["message"].as_str().unwrap()]);
                Ok(serde_json::json!({"sha": self.git(&args, "").unwrap()}))
            }
            ("POST", "refs") => {
                let (name, sha) = (body["ref"].as_str(), body["sha"].as_str());
                let none = "0".repeat(40);
                self.git(&["update-ref", name.unwrap(), sha.unwrap(), &none], "")
                    .map(|_| serde_json::json!({}))
                    .ok_or(422)
            }
            ("PATCH", "refs") => {
                assert_eq!(body["force"], false);
                let (name, sha) = (format!("refs/{rest}"), body["sha"].as_str().unwrap());
                self.git(&["merge-base", "--is-ancestor", &name, sha], "")
                    .and_then(|_| self.git(&["update-ref", &name, sha], ""))
                    .map(|_| serde_json::json!({}))
                    .ok_or(422)
            }
            _ => panic!("unexpected request: {method} {path}"),
        };
        match answer {
            Ok(value) => (200, value.to_string()),
            Err(status) => (status, r#"{"message":"refused"}"#.into()),
        }
    }

    fn create_tree(&self, body: &serde_json::Value) -> serde_json::Value {
        let base = body["base_tree"].as_str().unwrap_or("--empty");
        self.git(&["read-tree", base], "").unwrap();
        for entry in body["tree"].as_array().unwrap() {
            let content = entry["content"].as_str().unwrap();
            let blob = self.git(&["hash-object", "-w", "--stdin"], content);
            let info = format!(
                "100644,{},{}",
                blob.unwrap(),
                entry["path"].as_str().unwrap()
            );
            self.git(&["update-index", "--add", "--cacheinfo", &info], "")
                .unwrap();
        }
        serde_json::json!({"sha": self.git(&["write-tree"], "").unwrap()})
    }
}

const TOKEN: &str = "github_pat_must-not-leak";

/// A repository with a pushed, stamped commit, whose remote looks like GitHub
/// for pushes, and a context with a token for the stand-in of the API.
fn api_env(instead: Override) -> (Env, Ctx, Api) {
    let env = Env::new();
    env.git_in(env.path(""), &["init", "-q", "--bare", "remote.git"]);
    env.git("repo", &["remote", "add", "origin", "../remote.git"]);
    change(&env, "repo", "a.txt", "one\n");
    env.git("repo", &["push", "-q", "origin", "main"]);
    github_push_url(&env, "repo");
    let api = Api::new(&env, instead);
    let mut ctx = env.at("repo");
    ctx.api.clone_from(&api.url);
    ctx.env
        .insert("GIT_PROVENANCE_GITHUB_TOKEN".into(), TOKEN.into());
    ok(&ctx, &["stamp"]);
    (env, ctx, api)
}

fn github_push_url(env: &Env, sub: &str) {
    let url = "https://github.com/o/r.git";
    env.git(sub, &["remote", "set-url", "--push", "origin", url]);
}

#[test]
fn writes_notes_through_the_api() {
    let (env, mut ctx, api) = api_env(Box::new(|_, _, _| None));
    // Proxies are ignored; nothing listens on this one.
    for key in ["http_proxy", "HTTPS_PROXY", "ALL_PROXY"] {
        ctx.env.insert(key.into(), "http://127.0.0.1:9".into());
    }
    ok(&ctx, &["pre-push", "origin"]);
    for (_, _, auth) in api.requests.lock().unwrap().iter() {
        assert_eq!(auth, &format!("Bearer {TOKEN}"));
    }
    let left: Vec<_> = std::fs::read_dir(env.path("repo/.git"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("git-provenance"))
        .collect();
    assert_eq!(left, Vec::<String>::new());

    // Git reads the notes, with the same blobs as the local ones.
    env.git_in(env.path(""), &["clone", "-q", "remote.git", "clone"]);
    let clone = env.at("clone");
    let shown = ok(&clone, &["show"]);
    assert_eq!(json_of(&shown)["host"], "test-box");
    assert!(!shown.contains(TOKEN));
    let list = ["notes", "--ref=meta", "list"];
    assert_eq!(env.git("remote.git", &list), env.git("repo", &list));

    // Nothing is new the second time, also when the remote is a URL.
    let writes = api.count("POST");
    ok(&ctx, &["pre-push", "https://github.com/o/r"]);
    assert_eq!((api.count("POST"), api.count("PATCH")), (writes, 0));
}

#[test]
fn merges_notes_through_the_api() {
    let (env, ctx, api) = api_env(Box::new(|_, _, _| None));
    // Another machine stamped the same commit and one more, with fan-out.
    env.git_in(env.path(""), &["clone", "-q", "remote.git", "other"]);
    let other = env.at("other");
    ok(&other, &["stamp"]);
    let shared = env.git("repo", &["rev-parse", "HEAD"]);
    let theirs = env.note("other");
    let ours = env.note("repo");
    change(&env, "other", "b.txt", "two\n");
    ok(&other, &["stamp"]);
    let second = env.git("other", &["rev-parse", "HEAD"]);
    let repo = BareRepo {
        dir: env.path("other/.git"),
        env: env.ctx.env.clone(),
    };
    let tree = env.git("other", &["ls-tree", "-r", "refs/notes/meta"]);
    let fanned: Vec<String> = tree
        .lines()
        .map(|line| {
            let (meta, path) = line.split_once('\t').unwrap();
            let sha = meta.split(' ').nth(2).unwrap();
            format!("100644 {sha}\t{}/{}\n", &path[..2], &path[2..])
        })
        .collect();
    repo.git(&["read-tree", "--empty"], "").unwrap();
    repo.git(&["update-index", "--index-info"], &fanned.concat())
        .unwrap();
    let tree = repo.git(&["write-tree"], "").unwrap();
    let commit = repo.git(&["commit-tree", &tree, "-m", "x"], "").unwrap();
    env.git(
        "other",
        &["push", "-q", "origin", &format!("{commit}:refs/notes/meta")],
    );

    ok(&ctx, &["pre-push", "origin"]);
    let note = |id: &str| env.git("remote.git", &["notes", "--ref=meta", "show", id]);
    let mut expected = vec![ours.as_str(), theirs.as_str()];
    expected.sort_unstable();
    assert_eq!(note(&shared).lines().collect::<Vec<_>>(), expected);
    assert_eq!(note(&second), env.note("other"));
    let paths = env.git(
        "remote.git",
        &["ls-tree", "-r", "--name-only", "refs/notes/meta"],
    );
    assert!(paths.lines().all(|path| path.contains('/')), "{paths}");

    // The remote has every stamp now, although the local note differs.
    ok(&ctx, &["pre-push", "origin"]);
    assert_eq!(api.count("PATCH"), 1);
}

#[test]
fn retries_when_the_notes_moved() {
    let moved = || Some((422, r#"{"message":"moved"}"#.to_string()));
    let refs = "/repos/o/r/git/refs";
    let (_env, ctx, api) = api_env(Box::new(move |method, path, earlier| {
        (method == "POST" && path == refs && earlier == 0)
            .then(moved)
            .flatten()
    }));
    ok(&ctx, &["pre-push", "origin"]);
    assert_eq!(api.count("POST"), 6);

    let (_env, ctx, api) = api_env(Box::new(move |_, path, _| {
        (path == refs).then(moved).flatten()
    }));
    let err = fails(&ctx, &["pre-push", "origin"]);
    assert!(err.contains("POST git/refs: HTTP 422: moved"), "{err}");
    assert_eq!(api.count("POST"), 9);
}

#[test]
fn reports_failures_of_the_api() {
    let cases = [
        (
            "/repos/o/r/git/ref/notes/meta",
            401,
            r#"{"message":"Bad credentials"}"#,
            "HTTP 401: Bad credentials",
        ),
        (
            "/repos/o/r/git/trees",
            403,
            "not json",
            "POST git/trees: HTTP 403: no message",
        ),
        (
            "/repos/o/r/git/refs",
            500,
            "{}",
            "POST git/refs: HTTP 500: no message",
        ),
        (
            "/repos/o/r/git/commits",
            201,
            "{}",
            "unexpected answer, /sha is missing",
        ),
    ];
    for (at, status, answer, expected) in cases {
        let (env, ctx, _api) = api_env(Box::new(move |_, path, _| {
            (path == at).then(|| (status, answer.to_string()))
        }));
        let err = fails(&ctx, &["pre-push", "origin"]);
        assert!(err.contains("through the GitHub API failed"), "{err}");
        assert!(err.contains(expected), "{err}");
        let log = std::fs::read_to_string(env.ctx.home.join("log")).unwrap();
        assert!(log.contains(expected), "{log}");
        assert!(!err.contains(TOKEN) && !log.contains(TOKEN));
    }

    let (_env, mut ctx, _api) = api_env(Box::new(|_, path, earlier| {
        (path.contains("/trees/") && earlier == 0)
            .then(|| (200, r#"{"tree":[],"truncated":true}"#.to_string()))
    }));
    ok(&ctx, &["pre-push", "origin"]);
    assert!(fails(&ctx, &["pre-push", "origin"]).contains("too many notes"));
    ctx.api = "http://127.0.0.1:9".into();
    assert!(fails(&ctx, &["pre-push", "origin"]).contains("curl: (7)"));
    ctx.env
        .insert("GIT_PROVENANCE_GITHUB_TOKEN".into(), "a\"b".into());
    assert!(fails(&ctx, &["pre-push", "origin"]).contains("invalid characters"));
}

#[test]
fn uses_the_api_only_with_a_token_and_github() {
    let (env, mut ctx, api) = api_env(Box::new(|_, _, _| None));
    // Another remote: pushed with git although there is a token.
    ok(&ctx, &["pre-push", "../remote.git"]);
    assert_eq!(api.count("GET"), 0);

    // The token of the config file; an empty variable turns it off.
    let path = env.ctx.home.join("config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["github_token"] = "from-config".into();
    std::fs::write(&path, config.to_string()).unwrap();
    env.git(
        "repo",
        &["remote", "set-url", "--push", "origin", "../remote.git"],
    );
    ctx.env
        .insert("GIT_PROVENANCE_GITHUB_TOKEN".into(), String::new());
    ok(&ctx, &["pre-push", "origin"]);
    assert_eq!(api.count("GET"), 0);
    github_push_url(&env, "repo");
    ctx.env.remove("GIT_PROVENANCE_GITHUB_TOKEN");
    ok(&ctx, &["pre-push", "origin"]);
    let requests = api.requests.lock().unwrap();
    assert_eq!(requests[0].2, "Bearer from-config");
}

#[test]
fn writes_notes_to_every_push_url() {
    let (env, ctx, api) = api_env(Box::new(|_, path, earlier| {
        (path.contains("/ref/") && earlier == 0).then(|| (500, "{}".to_string()))
    }));
    env.git_in(env.path(""), &["init", "-q", "--bare", "mirror.git"]);
    let mirror = env.path("mirror.git").display().to_string();
    env.git(
        "repo",
        &["remote", "set-url", "--push", "--add", "origin", &mirror],
    );
    let list = ["notes", "--ref=meta", "list"];
    // The mirror gets the notes although GitHub fails.
    assert!(fails(&ctx, &["pre-push", "origin"]).contains("HTTP 500"));
    assert_eq!(env.git("mirror.git", &list), env.git("repo", &list));
    ok(&ctx, &["pre-push", "origin"]);
    assert_eq!(env.git("remote.git", &list), env.git("repo", &list));
    assert_eq!(api.count("GET"), 2);
}

#[test]
fn follows_the_redirects_of_a_renamed_repository() {
    let (env, ctx, api) = api_env(Box::new(|_, path, _| {
        let rest = path.strip_prefix("/repos/o/old/")?;
        Some((301, format!("/repos/o/r/{rest}")))
    }));
    ok(&ctx, &["pre-push", "https://github.com/o/old.git"]);
    let list = ["notes", "--ref=meta", "list"];
    assert_eq!(env.git("remote.git", &list), env.git("repo", &list));
    assert_eq!(api.count("POST"), 6);
}

/// An `Env` with agents that write their directory and arguments to `started`.
struct Agents {
    env: Env,
}

const CLAUDE: (&str, &str) = ("CLAUDE_CODE_SESSION_ID", "3f0c9a52-7d1e");
const CLAUDE_CLOUD: (&str, &str) = ("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01HJ");
const CODEX: (&str, &str) = ("CODEX_THREAD_ID", "01a297df-5c3e");

impl Agents {
    fn new() -> Self {
        let mut env = Env::new();
        let bin = env.path("bin");
        std::fs::create_dir(&bin).unwrap();
        for (name, script) in [
            ("claude", "echo \"$PWD: claude $*\" >> \"$HOME/started\""),
            ("codex", "echo \"$PWD: codex $*\" >> \"$HOME/started\""),
            ("hostname", "echo \"${FAKE_HOSTNAME-box.local}\""),
        ] {
            std::fs::rename(fake_gh(&bin, script), bin.join(name)).unwrap();
        }
        let path = format!("{}:{}", bin.display(), env.ctx.env["PATH"]);
        env.ctx.env.insert("PATH".into(), path);
        env.git("repo", &["checkout", "-q", "-b", "feature"]);
        Agents { env }
    }

    fn with(&self, sub: &str, vars: &[(&str, &str)]) -> Ctx {
        let mut ctx = self.env.at(sub);
        let vars = vars.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        ctx.env.extend(vars);
        ctx
    }

    /// A stamped commit made with these variables.
    fn commit(&self, sub: &str, vars: &[(&str, &str)]) {
        self.env.commit(sub);
        ok(&self.with(sub, vars), &["stamp"]);
    }

    /// Runs `resume`: exit code, stdout, stderr and what was started.
    fn resume(&self, sub: &str, args: &[&str]) -> (i32, String, String, String) {
        let (code, out, err) = exec(&self.env.at(sub), &[&["resume"], args].concat(), "");
        let log = self.env.path("started");
        let started = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(log);
        (code, out, err, started)
    }

    /// Leaves only git and the fake programs in the `PATH`.
    fn hide_real_agents(&mut self) {
        let bin = self.env.path("bin");
        let git = Command::new("sh")
            .args(["-c", "command -v git"])
            .env("PATH", &self.env.ctx.env["PATH"])
            .output();
        let git = String::from_utf8(git.unwrap().stdout).unwrap();
        std::os::unix::fs::symlink(git.trim(), bin.join("git")).unwrap();
        let path = bin.display().to_string();
        self.env.ctx.env.insert("PATH".into(), path);
    }

    /// The directory as git and the agents print it.
    fn real(&self, sub: &str) -> String {
        let path = self.env.path(sub).canonicalize().unwrap();
        path.display().to_string()
    }
}

#[test]
fn resumes_the_session_of_a_branch() {
    let agents = Agents::new();
    let env = &agents.env;
    let dir = agents.real("repo");
    agents.commit("repo", &[CLAUDE, CODEX]);
    // The tip has no session, and one commit no stamp at all.
    agents.commit("repo", &[]);
    env.commit("repo");
    let command = format!("cd {dir} && claude --resume {}\n", CLAUDE.1);
    let started = format!("{dir}: claude --resume {}\n", CLAUDE.1);
    for args in [&[][..], &["feature"], &["HEAD"], &["HEAD~2"]] {
        let result = agents.resume("repo", args);
        assert_eq!(
            result,
            (0, String::new(), command.clone(), started.clone()),
            "{args:?}"
        );
    }
    let (code, out, err, started) = agents.resume("repo", &["--print", "feature"]);
    assert_eq!(
        (code, out, err, started),
        (0, command, String::new(), String::new())
    );

    // A single commit is only itself, and main has no session.
    for target in ["HEAD~1", "main"] {
        let (code, _, err, _) = agents.resume("repo", &[target]);
        assert_eq!(code, 1);
        assert!(err.contains(&format!("{target}: no agent session found")));
    }

    // Without a known default branch, it looks at the last commits.
    env.git("repo", &["branch", "-q", "-m", "main", "trunk"]);
    let (code, _, err, _) = agents.resume("repo", &["feature"]);
    assert_eq!(code, 0, "{err}");
    env.git("repo", &["branch", "-q", "-m", "trunk", "main"]);

    // The newest session wins. Codex on its own has its own session.
    env.git("repo", &["checkout", "-q", "-b", "codex", "main"]);
    // Its own message: in the same second, the commit would else be the one
    // of the other branch.
    env.git("repo", &["commit", "-q", "--allow-empty", "-m", "codex"]);
    agents.commit("repo", &[CLAUDE]);
    agents.commit("repo", &[CODEX]);
    let (_, _, _, started) = agents.resume("repo", &[]);
    assert_eq!(started, format!("{dir}: codex resume {}\n", CODEX.1));
}

#[test]
fn resumes_a_branch_of_the_remote() {
    let agents = Agents::new();
    let env = &agents.env;
    env.git_in(env.path(""), &["init", "-q", "--bare", "remote.git"]);
    env.git("repo", &["remote", "add", "origin", "../remote.git"]);
    agents.commit("repo", &[CLAUDE]);
    env.git("repo", &["push", "-q", "origin", "main", "feature"]);
    ok(&env.at("repo"), &["pre-push", "origin"]);
    env.git_in(env.path(""), &["clone", "-q", "remote.git", "clone"]);
    let (code, _, err, started) = agents.resume("clone", &["feature"]);
    assert_eq!(code, 0, "{err}");
    let dir = agents.real("repo");
    assert_eq!(started, format!("{dir}: claude --resume {}\n", CLAUDE.1));
}

#[test]
fn resumes_the_session_of_a_pull_request() {
    use base64::Engine;
    let agents = Agents::new();
    let env = &agents.env;
    agents.commit("repo", &[CLAUDE]);
    let commit = env.git("repo", &["rev-parse", "HEAD"]);
    let note = base64::engine::general_purpose::STANDARD.encode(env.note("repo"));
    let gh = fake_gh(
        &env.path(""),
        &format!(
            r#"case "$*" in
  "pr view 12 "*) echo {commit} ;;
  *git/ref/notes*) echo notescommit ;;
  *git/commits*) echo treesha ;;
  *git/trees*) echo '{{"tree":[{{"type":"blob","path":"{commit}","sha":"b"}}]}}' ;;
  *git/blobs*) echo {note} ;;
  *) exit 1 ;;
esac"#
        ),
    );
    let ctx = Ctx {
        gh,
        ..env.ctx.clone()
    };
    let out = ok(&ctx, &["resume", "--print", "o/r#12"]);
    assert!(out.ends_with(&format!("claude --resume {}\n", CLAUDE.1)));
    assert!(fails(&ctx, &["resume", "o/r#13"]).contains("cannot read the pull request"));
}

#[test]
fn resumes_in_the_main_checkout_without_the_worktree() {
    let agents = Agents::new();
    let env = &agents.env;
    env.git(
        "repo",
        &["worktree", "add", "-q", "-b", "fix", "../my tree"],
    );
    agents.commit("my tree", &[CLAUDE]);
    let (tree, repo) = (agents.real("my tree"), agents.real("repo"));
    let (_, out, err, _) = agents.resume("repo", &["fix", "--print"]);
    assert!(out.starts_with(&format!("cd '{tree}' && claude")), "{out}");
    assert_eq!(err, "");

    env.git("repo", &["worktree", "remove", "../my tree"]);
    let (code, _, err, started) = agents.resume("repo", &["fix"]);
    assert_eq!(code, 0);
    assert!(err.contains(&format!("{tree} is gone, using {repo}")));
    assert!(err.contains(&format!("branch fix, but {repo} has feature checked out")));
    assert_eq!(started, format!("{repo}: claude --resume {}\n", CLAUDE.1));

    env.git("repo", &["checkout", "-q", "--detach"]);
    let (_, _, err, _) = agents.resume("repo", &["fix"]);
    assert!(err.contains("has no branch checked out"));

    // Nothing is left of a repository that moved.
    env.git_in(env.path(""), &["clone", "-q", "repo", "moved"]);
    env.git(
        "moved",
        &["fetch", "-q", "origin", "refs/notes/meta:refs/notes/meta"],
    );
    std::fs::rename(env.path("repo"), env.path("elsewhere")).unwrap();
    let (code, out, err, started) = agents.resume("moved", &["fix"]);
    assert_eq!((code, started.as_str()), (1, ""));
    assert!(out.contains("claude --resume"));
    assert!(err.contains(&format!("{tree} does not exist any more")));
}

#[test]
fn resumes_only_on_the_machine_of_the_session() {
    let agents = Agents::new();
    let server = [
        CLAUDE,
        ("GIT_PROVENANCE_HOST_LABEL", "server"),
        ("FAKE_HOSTNAME", "server.local"),
    ];
    agents.commit("repo", &server);
    let command = format!(
        "cd {} && claude --resume {}\n",
        agents.real("repo"),
        CLAUDE.1
    );
    let (code, out, err, started) = agents.resume("repo", &[]);
    assert_eq!((code, &out, started.as_str()), (1, &command, ""));
    assert!(err.contains("the session ran on server: run this there"));
    let (code, out, err, _) = agents.resume("repo", &["--print"]);
    assert_eq!((code, &out), (0, &command));
    assert_eq!(err, "the session ran on server: run this there\n");

    // The label may have changed since: the host name is enough.
    agents.commit("repo", &[CLAUDE, ("GIT_PROVENANCE_HOST_LABEL", "old")]);
    let (code, _, err, _) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn resumes_sessions_in_the_cloud() {
    let agents = Agents::new();
    let env = &agents.env;
    let url = "https://github.com/example/shop.git";
    env.git("repo", &["remote", "add", "origin", url]);
    std::fs::write(env.path("repo/a.txt"), "a").unwrap();
    env.git("repo", &["add", "a.txt"]);
    agents.commit("repo", &[CLAUDE, CLAUDE_CLOUD]);
    let link = "in the browser: https://claude.ai/code/session_01HJ\n";
    let command = "claude --teleport session_01HJ\n";
    let dir = agents.real("repo");
    let (code, out, err, started) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!((code, out.as_str()), (0, ""));
    assert_eq!(err, format!("{link}{command}"));
    assert_eq!(started, format!("{dir}: {command}"));

    // Teleport needs a clean checkout of the same repository.
    std::fs::write(env.path("repo/a.txt"), "b").unwrap();
    let (code, out, err, started) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!((code, out.as_str(), started.as_str()), (1, command, ""));
    assert!(err.starts_with(link));
    assert!(err.contains("commit or stash the changes"));
    env.git(
        "repo",
        &["remote", "set-url", "origin", "git@github.com:o/r.git"],
    );
    let (code, _, err, _) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!(code, 1);
    assert!(err.contains("run this in a clone of example/shop"));

    // Codex in the cloud needs no checkout.
    agents.commit(
        "repo",
        &[CODEX, ("GIT_PROVENANCE_HOST_LABEL", "codex-cloud")],
    );
    let (code, _, _, started) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!(code, 0);
    assert_eq!(
        started,
        format!("{dir}: codex resume --cloud {}\n", CODEX.1)
    );
}

#[test]
fn resume_reports_errors() {
    let mut agents = Agents::new();
    for args in [&["a", "b"][..], &["--nope"]] {
        let (code, _, err, _) = agents.resume("repo", args);
        assert_eq!(code, 1);
        assert!(err.contains("usage: resume"));
    }
    let (_, _, err, _) = agents.resume("repo", &["nope"]);
    assert!(err.contains("unknown revision nope"));

    // An option in place of an ID never reaches the agent.
    for id in ["--dangerous", "a;b", ""] {
        agents.commit("repo", &[("CLAUDE_CODE_SESSION_ID", id)]);
        let (code, _, err, started) = agents.resume("repo", &["HEAD~0"]);
        assert_eq!((code, started.as_str()), (1, ""), "{id}");
        assert!(err.contains("no agent session found"));
    }

    agents.env.commit("repo");
    agents
        .env
        .git("repo", &["notes", "--ref=meta", "add", "-m", "junk"]);
    let (_, _, err, _) = agents.resume("repo", &["HEAD~0"]);
    assert!(err.contains("cannot decode the stamp"));

    // Anyone can write an unencrypted stamp.
    agents.env.ctx.home = agents.env.path("open");
    ok(&agents.env.ctx, &["keygen", "--encryption", "none"]);
    agents.commit("repo", &[CLAUDE]);
    let (code, _, err, _) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!(code, 0);
    assert!(err.contains("not encrypted: everyone who can push can forge it"));

    agents.commit("repo", &[CODEX]);
    std::fs::remove_file(agents.env.path("bin/codex")).unwrap();
    agents.hide_real_agents();
    let (code, _, err, _) = agents.resume("repo", &["HEAD~0"]);
    assert_eq!(code, 1);
    assert!(err.contains("codex: "), "{err}");
}

#[test]
fn resume_hands_the_terminal_to_the_agent() {
    let mut agents = Agents::new();
    agents.hide_real_agents();
    agents.commit("repo", &[CLAUDE]);
    let resume = || {
        Command::new(env!("CARGO_BIN_EXE_git-provenance"))
            .arg("resume")
            .current_dir(agents.env.path("repo"))
            .env_clear()
            .envs(&agents.env.ctx.env)
            // Keeps the coverage measurement of the binary.
            .envs(
                std::env::vars()
                    .filter(|(k, _)| k.starts_with("LLVM_") || k.starts_with("CARGO_LLVM_COV")),
            )
            .env("GIT_PROVENANCE_HOME", &agents.env.ctx.home)
            .output()
            .unwrap()
    };
    // The exit code is the one of the agent.
    let claude = agents.env.path("bin/claude");
    std::fs::write(&claude, "#!/bin/sh\necho \"$*\"\nexit 7\n").unwrap();
    let out = resume();
    assert_eq!(out.status.code(), Some(7));
    let args = format!("--resume {}\n", CLAUDE.1);
    assert_eq!(String::from_utf8_lossy(&out.stdout), args);

    std::fs::remove_file(&claude).unwrap();
    let out = resume();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("claude: "));
}
