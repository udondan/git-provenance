//! The subcommands.

use std::io::{Read, Write};
use std::path::Path;

use crate::config::{Config, Obfuscation};
use crate::seal::{Key, Method};
use crate::{Ctx, Result, content, ensure, github, pack, payload, seal};

const KEYGEN_USAGE: &str = "usage: keygen [host-label] [--encryption pq|x25519|symmetric|none] [--obfuscation full|light|none] [--rotate]";

/// Writes a file that only the user can read. It replaces an existing one
/// only once everything is written, so a failure leaves that intact.
fn write_private(path: &Path, text: &str) -> Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    // Keeps a symlink, for example into a repository with dotfiles.
    let path = std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
    let new = path.with_extension("new");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    // A file left behind may have other permissions.
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(std::fs::rename(&new, &path)?)
}

/// `keygen [host-label] [--encryption …] [--obfuscation …] [--rotate]`:
/// creates the key and `config.json`. With `--rotate` it replaces the key of
/// an existing config; what is not given stays, and `identity.txt` keeps the
/// old key, so that existing stamps stay readable.
pub fn keygen(ctx: &Ctx, args: &[String], out: &mut dyn Write) -> Result<()> {
    let (mut label, mut method, mut obfuscation, mut rotate) = (None, None, None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--encryption" => method = Some(Method::parse(args.next().ok_or(KEYGEN_USAGE)?)?),
            "--obfuscation" => {
                obfuscation = Some(Obfuscation::parse(args.next().ok_or(KEYGEN_USAGE)?)?);
            }
            "--rotate" => rotate = true,
            other if label.is_none() && !other.starts_with('-') => label = Some(other.to_string()),
            _ => return Err(KEYGEN_USAGE.into()),
        }
    }

    let identity_path = ctx.home.join("identity.txt");
    let config_path = ctx.home.join("config.json");
    let mut old_key = None;
    let mut config = if rotate {
        let config = Config::read(ctx)?;
        old_key = Some(config.key()?);
        config
    } else {
        ensure(
            !identity_path.exists() && !config_path.exists(),
            &format!(
                "{} is set up already, refusing to overwrite it; --rotate replaces the key",
                ctx.home.display()
            ),
        )?;
        Config::new(String::new(), None)
    };
    let method = method
        .or(old_key.as_ref().map(|key| key.method))
        .unwrap_or(Method::Symmetric);
    let (write_key, read_key) = Key::generate(method);
    config.key = write_key.to_text();
    config.obfuscation = obfuscation.unwrap_or(config.obfuscation);
    config.host_label = label.or(config.host_label);
    if config.obfuscation != Obfuscation::None && config.obf_key.is_none() {
        config.obf_key = Some(pack::to_hex(&rand::random::<[u8; 32]>()));
    }

    std::fs::create_dir_all(&ctx.home)?;
    let mut identity = if identity_path.exists() {
        std::fs::read_to_string(&identity_path)?
    } else {
        "# git-provenance keys that read stamps - keep them private".into()
    };
    // The old key may only be in the config, on a machine that got a copy.
    let old_key = old_key.filter(|key| key.method.shared());
    for key in old_key.iter().chain([&read_key]) {
        let key = key.to_text();
        if !identity.lines().any(|line| line.trim() == key) {
            identity = format!("{}\n{key}\n", identity.trim_end());
        }
    }
    // First the key, so that no stamp is written that it can't read.
    write_private(&identity_path, &identity)?;
    let text = serde_json::to_string_pretty(&config)? + "\n";
    write_private(&config_path, &text)?;
    writeln!(out, "wrote {}", identity_path.display())?;
    writeln!(out, "wrote {}", config_path.display())?;
    let note = match method {
        Method::None => {
            "WARNING: stamps are not encrypted. Everyone who can read the repository can read them: paths, user name, session ids."
        }
        Method::Symmetric => {
            "Keep config.json secret on every machine: its key also reads the stamps."
        }
        Method::X25519 | Method::Pq => {
            "Keep identity.txt on this machine only. The other machines need just config.json, which can't read stamps."
        }
    };
    writeln!(out, "{note}")?;
    Ok(())
}

/// `stamp [rev] [--print] [--force]`: attaches a stamp to a commit, `HEAD` by
/// default. A commit that has one already keeps it, unless `--force`: amend
/// and rebase copy the stamp of the original commit. Either way the stamp is
/// also filed under the patch id of the commit.
pub fn stamp(ctx: &Ctx, args: &[String], out: &mut dyn Write) -> Result<()> {
    let config = Config::load(ctx)?;
    let flag = |name: &str| args.iter().any(|a| a == name);
    let rev = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map_or("HEAD", String::as_str);
    let stamp = seal::seal(&config, &payload::build(ctx, &config, rev))?;
    if flag("--print") {
        writeln!(out, "{stamp}")?;
        return Ok(());
    }
    let notes_ref = format!("--ref={}", config.notes_ref());
    // An amended or rebased commit got the note of the original: keep it.
    let kept = ctx
        .git(&["notes", &notes_ref, "show", rev])
        .filter(|_| !flag("--force"));
    let stamp = if let Some(note) = kept {
        note
    } else {
        ctx.git(&["notes", &notes_ref, "add", "-f", "-m", &stamp, rev])
            .ok_or("git notes add failed")?;
        stamp
    };
    // The same stamp under the patch id, which a rebase keeps; an amend may
    // have changed it. Commits with the same changes, such as cherry-picks,
    // share the key: keep every stamp.
    if let Some(key) = content::key_of_commit(ctx, rev, true) {
        let existing = ctx
            .git(&["notes", &notes_ref, "show", &key])
            .unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        let stamps: Vec<&str> = existing
            .lines()
            .chain(stamp.lines())
            .map(str::trim)
            .filter(|line| !line.is_empty() && seen.insert(*line))
            .collect();
        ctx.git(&[
            "notes",
            &notes_ref,
            "add",
            "-f",
            "-m",
            &stamps.join("\n"),
            &key,
        ])
        .ok_or("git notes add failed")?;
    }
    Ok(())
}

/// `pre-push <remote>`: merges the notes of the remote into the local ones
/// and pushes them, so several machines can stamp the same repository. With a
/// token, the notes of a GitHub repository go through the API instead, which
/// also works where a proxy refuses to push them.
pub fn pre_push(ctx: &Ctx, args: &[String], stdin: &mut dyn Read) -> Result<()> {
    // git passes the refs to push on stdin; they don't matter here.
    std::io::copy(stdin, &mut std::io::sink())?;
    let remote = args.first().ok_or("usage: pre-push <remote>")?;
    let config = Config::load(ctx)?;
    let name = config.notes_ref();
    let local = format!("refs/notes/{name}");
    if ctx.git(&["rev-parse", "-q", "--verify", &local]).is_none() {
        return Ok(());
    }
    let Some(token) = config.github_token() else {
        return push_with_git(ctx, remote, name);
    };
    // A remote can have several push URLs. One that is given as a URL has no
    // name to look up.
    let urls = ctx
        .git(&["remote", "get-url", "--push", "--all", remote])
        .unwrap_or_else(|| remote.clone());
    if urls.lines().all(|url| github::parse_remote(url).is_none()) {
        return push_with_git(ctx, remote, name);
    }
    // Every URL gets its turn, also when another one fails.
    let errors: Vec<String> = urls
        .lines()
        .filter_map(|url| {
            let result = match github::parse_remote(url) {
                Some(repo) => github::push_notes(ctx, token, &repo, name)
                    .map_err(|e| format!("writing the notes through the GitHub API failed: {e}")),
                None => push_with_git(ctx, url, name).map_err(|e| e.to_string()),
            };
            result.err()
        })
        .collect();
    ensure(errors.is_empty(), &errors.join("; "))
}

/// Merges the notes of `remote`, a name or URL, into the local ones and
/// pushes them with git.
fn push_with_git(ctx: &Ctx, remote: &str, name: &str) -> Result<()> {
    let local = format!("refs/notes/{name}");
    let fetched = format!("refs/notes/{name}-remote");
    if ctx
        .git(&["fetch", "-q", remote, &format!("+{local}:{fetched}")])
        .is_some()
    {
        ctx.git(&[
            "notes",
            &format!("--ref={name}"),
            "merge",
            "-q",
            "-s",
            "cat_sort_uniq",
            &fetched,
        ]);
        ctx.git(&["update-ref", "-d", &fetched]);
    }
    ctx.exec(
        "git",
        &[
            "push",
            "-q",
            "--no-verify",
            remote,
            &format!("{local}:{local}"),
        ],
        &[],
    )
    .map_err(|e| format!("pushing the notes failed: {e}"))?;
    Ok(())
}

/// Writes every stamp of a note: one per line, several after a merge.
fn print_note(
    config: &Config,
    keys: &[Key],
    commit: &str,
    note: &str,
    out: &mut dyn Write,
) -> Result<()> {
    for line in note.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match seal::open(config, keys, line) {
            Ok(value) => writeln!(out, "{commit}\n{}\n", serde_json::to_string_pretty(&value)?)?,
            Err(e) => writeln!(out, "{commit}: cannot decode the stamp: {e}\n")?,
        }
    }
    Ok(())
}

/// `show [rev|PR URL|owner/repo#N]`: decrypts the stamps of a commit, `HEAD`
/// by default, or of every commit of a pull request.
pub fn show(ctx: &Ctx, args: &[String], out: &mut dyn Write) -> Result<()> {
    let config = Config::load(ctx)?;
    let keys = seal::load_keys(ctx, &config)?;
    let name = config.notes_ref();
    let target = args.first().map_or("HEAD", String::as_str);

    if let Some((repo, number)) = github::parse_pr(target) {
        let notes = github::pr_notes(ctx, &repo, &number, name)?;
        ensure(
            notes.iter().any(|(_, note)| note.is_some()),
            "no stamps in this pull request",
        )?;
        for (commit, note) in notes {
            match note {
                Some(note) => print_note(&config, &keys, &commit, &note, out)?,
                None => writeln!(out, "{commit}: no stamp\n")?,
            }
        }
        return Ok(());
    }

    let commit = ctx.git(&["rev-parse", target]).ok_or("unknown revision")?;
    // The note of `id` in `notes_ref`, read from the list of the notes: the
    // blob of a patch key may not exist here.
    let find = |notes_ref: &str, id: &str| {
        let list = ctx.git(&["notes", &format!("--ref={notes_ref}"), "list"])?;
        let blob = list
            .lines()
            .find_map(|l| l.split_once(' ').filter(|(_, o)| *o == id).map(|(n, _)| n))?;
        ctx.git(&["cat-file", "-p", blob])
    };
    let remote = format!("{name}-remote");
    let note = find(name, &commit).map(|note| (note, "")).or_else(|| {
        // The stamp of the commit itself may be on the remote only; it wins
        // over one found by the changes, which a rebase keeps.
        let fetched = ctx
            .git(&[
                "fetch",
                "-q",
                "origin",
                &format!("+refs/notes/{name}:refs/notes/{remote}"),
            ])
            .is_some();
        let refs = if fetched {
            vec![name, remote.as_str()]
        } else {
            vec![name]
        };
        refs.iter()
            .find_map(|r| find(r, &commit))
            .map(|note| (note, ""))
            .or_else(|| {
                let key = content::key_of_commit(ctx, &commit, false)?;
                let note = refs.iter().find_map(|r| find(r, &key))?;
                Some((note, content::MATCHED))
            })
    });
    let (note, label) = note.ok_or_else(|| format!("{commit}: no stamp"))?;
    print_note(&config, &keys, &format!("{commit}{label}"), &note, out)
}

/// `decode [stamp]`: decrypts a raw stamp from the argument or stdin.
pub fn decode(ctx: &Ctx, args: &[String], stdin: &mut dyn Read, out: &mut dyn Write) -> Result<()> {
    let config = Config::load(ctx)?;
    let keys = seal::load_keys(ctx, &config)?;
    let mut stamp = args.first().cloned().unwrap_or_default();
    if stamp.is_empty() {
        stdin.read_to_string(&mut stamp)?;
    }
    print_note(&config, &keys, "stamp", &stamp, out)
}
