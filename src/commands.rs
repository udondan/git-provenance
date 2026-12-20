//! The subcommands.

use std::io::{Read, Write};

use age::pq::Identity;

use crate::config::Config;
use crate::{Ctx, Result, content, ensure, github, payload, seal};

/// `keygen [host-label]`: creates the key pair and `config.json`.
pub fn keygen(ctx: &Ctx, args: &[String], out: &mut dyn Write) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    let identity_path = ctx.home.join("identity.txt");
    let config_path = ctx.home.join("config.json");
    ensure(
        !identity_path.exists() && !config_path.exists(),
        &format!(
            "{} is set up already, refusing to overwrite it",
            ctx.home.display()
        ),
    )?;
    std::fs::create_dir_all(&ctx.home)?;
    let (identity, recipient) = seal::new_identity();
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&identity_path)?
        .write_all(identity.as_bytes())?;

    let key: [u8; 32] = rand::random();
    let config = Config {
        recipient,
        obf_key: key
            .iter()
            .fold(String::new(), |hex, b| hex + &format!("{b:02x}")),
        host_label: args.first().cloned(),
        notes_ref: None,
    };
    // obf_key is meant to stay private too.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&config_path)?
        .write_all((serde_json::to_string_pretty(&config)? + "\n").as_bytes())?;
    writeln!(out, "created {}", identity_path.display())?;
    writeln!(out, "created {}", config_path.display())?;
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
/// and pushes them, so several machines can stamp the same repository.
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
    identity: &Identity,
    commit: &str,
    note: &str,
    out: &mut dyn Write,
) -> Result<()> {
    for line in note.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match seal::open(config, identity, line) {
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
    let identity = seal::load_identity(ctx)?;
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
                Some(note) => print_note(&config, &identity, &commit, &note, out)?,
                None => writeln!(out, "{commit}: no stamp\n")?,
            }
        }
        return Ok(());
    }

    let commit = ctx.git(&["rev-parse", target]).ok_or("unknown revision")?;
    // By commit id, else by the changes, which a rebase keeps.
    let key = content::key_of_commit(ctx, &commit, false);
    // From the list of the notes: the blob of the key may not exist here.
    let lookup = |notes_ref: &str| {
        let list = ctx.git(&["notes", &format!("--ref={notes_ref}"), "list"])?;
        let note_of = |id: &str| {
            list.lines()
                .find_map(|l| l.split_once(' ').filter(|(_, o)| *o == id).map(|(n, _)| n))
        };
        let (blob, label) = note_of(&commit)
            .map(|blob| (blob, ""))
            .or_else(|| Some((note_of(key.as_deref()?)?, content::MATCHED)))?;
        Some((ctx.git(&["cat-file", "-p", blob])?, label))
    };
    let note = lookup(name).or_else(|| {
        // Not here yet: the stamp may be on the remote only.
        ctx.git(&[
            "fetch",
            "-q",
            "origin",
            &format!("+refs/notes/{name}:refs/notes/{name}-remote"),
        ])?;
        lookup(&format!("{name}-remote"))
    });
    let (note, label) = note.ok_or_else(|| format!("{commit}: no stamp"))?;
    print_note(&config, &identity, &format!("{commit}{label}"), &note, out)
}

/// `decode [stamp]`: decrypts a raw stamp from the argument or stdin.
pub fn decode(ctx: &Ctx, args: &[String], stdin: &mut dyn Read, out: &mut dyn Write) -> Result<()> {
    let config = Config::load(ctx)?;
    let identity = seal::load_identity(ctx)?;
    let mut stamp = args.first().cloned().unwrap_or_default();
    if stamp.is_empty() {
        stdin.read_to_string(&mut stamp)?;
    }
    print_note(&config, &identity, "stamp", &stamp, out)
}
