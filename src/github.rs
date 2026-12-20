//! The stamps of a pull request, read through the GitHub CLI, and the notes of
//! a repository, written through the GitHub API.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use serde_json::{Value, json};

use crate::{Ctx, Result, content, ensure};

/// A pull request given as `https://github.com/owner/repo/pull/12` or
/// `owner/repo#12`: the repository and the number.
pub fn parse_pr(target: &str) -> Option<(String, String)> {
    let is_number = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
    if let Some(rest) = target.split("github.com/").nth(1) {
        let parts: Vec<&str> = rest.split(['/', '#', '?']).collect();
        return (parts.len() >= 4 && parts[2] == "pull" && is_number(parts[3]))
            .then(|| (format!("{}/{}", parts[0], parts[1]), parts[3].to_string()));
    }
    let (repo, number) = target.split_once('#')?;
    (repo.contains('/') && is_number(number)).then(|| (repo.to_string(), number.to_string()))
}

fn gh(ctx: &Ctx, args: &[&str], what: &str) -> Result<String> {
    Ok(ctx
        .run(&ctx.gh, args)
        .ok_or_else(|| format!("cannot read {what}"))?)
}

/// A note in the tree of a notes commit.
struct NoteBlob {
    path: String,
    sha: String,
}

/// The notes of a recursive tree listing, by the id of their object.
fn note_blobs(listing: &Value) -> BTreeMap<String, NoteBlob> {
    listing["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["type"] == "blob")
        .filter_map(|entry| {
            let path = entry["path"].as_str()?.to_string();
            let sha = entry["sha"].as_str()?.to_string();
            // Notes trees use fan-out directories: ab/cdef… is the note of abcdef….
            Some((path.replace('/', ""), NoteBlob { path, sha }))
        })
        .collect()
}

/// The text of a blob from its base64, which GitHub wraps.
fn decode_blob(content: &str) -> Result<String> {
    let clean: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(clean)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The commits of the pull request, each with its note if it has one.
pub fn pr_notes(
    ctx: &Ctx,
    repo: &str,
    number: &str,
    notes_ref: &str,
) -> Result<Vec<(String, Option<String>)>> {
    let commits = gh(
        ctx,
        &[
            "pr",
            "view",
            number,
            "-R",
            repo,
            "--json",
            "commits",
            "--jq",
            ".commits[].oid",
        ],
        "the pull request",
    )?;
    let notes_commit = gh(
        ctx,
        &[
            "api",
            &format!("repos/{repo}/git/ref/notes/{notes_ref}"),
            "--jq",
            ".object.sha",
        ],
        "the notes of the repository",
    )?;
    let tree = gh(
        ctx,
        &[
            "api",
            &format!("repos/{repo}/git/commits/{notes_commit}"),
            "--jq",
            ".tree.sha",
        ],
        "the notes commit",
    )?;
    let listing: Value = serde_json::from_str(&gh(
        ctx,
        &["api", &format!("repos/{repo}/git/trees/{tree}?recursive=1")],
        "the notes tree",
    )?)?;
    let blobs = note_blobs(&listing);

    // By commit id, else by the changes, which a rebase keeps.
    let find = |id: &str| blobs.get(id);
    let by_content = |commit: &str| {
        let patch = ctx.run(
            &ctx.gh,
            &[
                "api",
                "-H",
                "Accept: application/vnd.github.patch",
                &format!("repos/{repo}/commits/{commit}"),
            ],
        )?;
        find(&content::key_of_patch(ctx, &patch, false)?)
    };
    let mut notes = Vec::new();
    for commit in commits.lines() {
        let found = find(commit)
            .map(|blob| (blob, ""))
            .or_else(|| Some((by_content(commit)?, content::MATCHED)));
        let label = found.map_or("", |(_, label)| label);
        let note = match found.map(|(blob, _)| blob) {
            Some(NoteBlob { sha, .. }) => {
                let content = gh(
                    ctx,
                    &[
                        "api",
                        &format!("repos/{repo}/git/blobs/{sha}"),
                        "--jq",
                        ".content",
                    ],
                    "a note",
                )?;
                Some(decode_blob(&content)?)
            }
            None => None,
        };
        notes.push((format!("{commit}{label}"), note));
    }
    Ok(notes)
}

/// `owner/repo` of the URL of a remote on GitHub. A remote on this machine is
/// taken for a git proxy, whose paths end with `owner/repo`.
pub fn parse_remote(url: &str) -> Option<String> {
    let (authority, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    let host = authority.rsplit('@').next()?.split(':').next()?;
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let known = match host.to_ascii_lowercase().as_str() {
        "github.com" | "www.github.com" | "ssh.github.com" => parts.len() == 2,
        "localhost" | "127.0.0.1" => parts.len() >= 2,
        _ => false,
    };
    let is_name = |part: &&str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let repo = parts.get(parts.len().checked_sub(2)?..)?;
    (known && repo.iter().all(is_name)).then(|| repo.join("/"))
}

/// The API of one repository.
struct Api<'a> {
    ctx: &'a Ctx,
    token: &'a str,
    repo: &'a str,
    /// Holds the body of a request while it is sent.
    body_file: String,
}

impl Api<'_> {
    /// Sends a request with curl: the HTTP status and the JSON of the answer.
    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        let url = format!("{}/repos/{}/{path}", self.ctx.api, self.repo);
        // No proxy: one that refuses the notes is the reason to come here.
        let mut args = vec![
            "-q",
            "-sS",
            // A renamed repository redirects; keep the body of a write.
            "-L",
            "--post301",
            "--post302",
            "--noproxy",
            "*",
            "--connect-timeout",
            "10",
            "--max-time",
            "30",
            "-w",
            "\n%{http_code}",
            "-H",
            "Accept: application/vnd.github+json",
            "-K",
            "-",
            "-X",
            method,
            &url,
        ];
        // Other users can see the arguments of a process: the token goes in
        // through stdin, so the body needs a file.
        let auth = format!("header = \"Authorization: Bearer {}\"\n", self.token);
        let data = format!("@{}", self.body_file);
        if let Some(body) = body {
            std::fs::write(&self.body_file, body.to_string())?;
            args.extend(["--data-binary", &data]);
        }
        let answer = self.ctx.exec("curl", &args, auth.as_bytes());
        if body.is_some() {
            let _ = std::fs::remove_file(&self.body_file);
        }
        let answer = answer?;
        let (text, status) = answer.rsplit_once('\n').unwrap_or(("", &answer));
        Ok((
            status.parse()?,
            serde_json::from_str(text).unwrap_or_default(),
        ))
    }

    /// Like `request`, but any status other than success is an error.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        let (status, value) = self.request(method, path, body)?;
        ensure(
            (200..300).contains(&status),
            &failure(method, path, status, &value),
        )?;
        Ok(value)
    }
}

/// Describes a request that GitHub refused.
fn failure(method: &str, path: &str, status: u16, answer: &Value) -> String {
    let message = answer["message"].as_str().unwrap_or("no message");
    format!("{method} {path}: HTTP {status}: {message}")
}

/// A string field of an answer.
fn text<'a>(value: &'a Value, pointer: &str) -> Result<&'a str> {
    Ok(value
        .pointer(pointer)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("unexpected answer, {pointer} is missing"))?)
}

/// The stamps of a note, one per line.
fn stamps(note: &str) -> BTreeSet<&str> {
    note.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

/// The tree entries that bring the local notes into `remote`. Notes that both
/// sides have are merged, so stamps of other machines stay.
fn new_entries(
    api: &Api,
    notes_ref: &str,
    remote: &BTreeMap<String, NoteBlob>,
) -> Result<Vec<Value>> {
    let list = api
        .ctx
        .git(&["notes", &format!("--ref={notes_ref}"), "list"])
        .ok_or("cannot list the local notes")?;
    let mut entries = Vec::new();
    for (blob, object) in list.lines().filter_map(|line| line.split_once(' ')) {
        let known = remote.get(object);
        if known.is_some_and(|note| note.sha == blob) {
            continue;
        }
        let local = api
            .ctx
            .git(&["cat-file", "-p", blob])
            .ok_or("cannot read a local note")?;
        let mut path = object;
        let mut note = local.clone();
        if let Some(known) = known {
            let answer = api.call("GET", &format!("git/blobs/{}", known.sha), None)?;
            let theirs = decode_blob(text(&answer, "/content")?)?;
            let theirs = stamps(&theirs);
            let ours = stamps(&local);
            if ours.is_subset(&theirs) {
                continue;
            }
            let merged: Vec<&str> = ours.union(&theirs).copied().collect();
            note = merged.join("\n");
            path = &known.path;
        }
        entries.push(json!({
            "path": path, "mode": "100644", "type": "blob", "content": note + "\n",
        }));
    }
    Ok(entries)
}

/// How often to start over when another machine writes the notes meanwhile.
const ATTEMPTS: usize = 3;

/// Writes the local notes that are missing in the repository through the API.
pub fn push_notes(ctx: &Ctx, token: &str, repo: &str, notes_ref: &str) -> Result<()> {
    ensure(
        token
            .chars()
            .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\'),
        "the GitHub token contains invalid characters",
    )?;
    let git_dir = ctx
        .git(&["rev-parse", "--absolute-git-dir"])
        .ok_or("not a git repository")?;
    let api = Api {
        ctx,
        token,
        repo,
        body_file: format!("{git_dir}/git-provenance-{}.json", std::process::id()),
    };
    let ref_path = format!("git/ref/notes/{notes_ref}");
    let mut refused = String::new();
    for _ in 0..ATTEMPTS {
        let (status, head) = api.request("GET", &ref_path, None)?;
        ensure(
            status == 200 || status == 404,
            &failure("GET", &ref_path, status, &head),
        )?;
        let mut tree = json!({});
        let mut parents = Vec::new();
        let mut remote = BTreeMap::new();
        if status == 200 {
            let parent = text(&head, "/object/sha")?;
            let commit = api.call("GET", &format!("git/commits/{parent}"), None)?;
            let base = text(&commit, "/tree/sha")?;
            let listing = api.call("GET", &format!("git/trees/{base}?recursive=1"), None)?;
            ensure(
                listing["truncated"] != true,
                "the repository has too many notes for the API",
            )?;
            remote = note_blobs(&listing);
            tree["base_tree"] = json!(base);
            parents.push(parent);
        }
        let entries = new_entries(&api, notes_ref, &remote)?;
        if entries.is_empty() {
            return Ok(());
        }
        tree["tree"] = json!(entries);
        let tree = api.call("POST", "git/trees", Some(&tree))?;
        let commit = json!({
            "message": "Notes added by 'git-provenance'",
            "tree": text(&tree, "/sha")?,
            "parents": parents,
        });
        let commit = api.call("POST", "git/commits", Some(&commit))?;
        let sha = text(&commit, "/sha")?;
        let (method, path, update) = if parents.is_empty() {
            let name = format!("refs/notes/{notes_ref}");
            let body = json!({"ref": name, "sha": sha});
            ("POST", "git/refs".to_string(), body)
        } else {
            let body = json!({"sha": sha, "force": false});
            ("PATCH", format!("git/refs/notes/{notes_ref}"), body)
        };
        let (status, answer) = api.request(method, &path, Some(&update))?;
        if (200..300).contains(&status) {
            return Ok(());
        }
        refused = failure(method, &path, status, &answer);
        // 409 and 422: the ref has moved or exists by now.
        ensure(status == 409 || status == 422, &refused)?;
    }
    Err(refused.into())
}

#[cfg(test)]
mod tests {
    use super::{parse_pr, parse_remote};

    #[test]
    fn parses_remotes() {
        for url in [
            "https://github.com/o/r.git",
            "https://x-access-token:secret@github.com/o/r",
            "https://GitHub.com/o/r/",
            "git@github.com:o/r.git",
            "ssh://git@github.com/o/r.git",
            "ssh://git@ssh.github.com:443/o/r.git",
            "http://proxy@127.0.0.1:1234/git/o/r",
            "http://localhost:1234/o/r.git",
        ] {
            assert_eq!(parse_remote(url).as_deref(), Some("o/r"), "{url}");
        }
        for url in [
            "https://gitlab.com/o/r.git",
            "https://github.com.example.org/o/r",
            "https://github.com/o",
            "https://github.com/o/r/x",
            "https://github.com/o/r?x",
            "https://github.com//r",
            "https://github.com",
            "http://localhost/r",
            "git@example.com:o/r.git",
            "../github.com/o/r",
            "file:///srv/o/r.git",
        ] {
            assert_eq!(parse_remote(url), None, "{url}");
        }
    }

    #[test]
    fn parses_pull_requests() {
        let pr = |repo: &str, n: &str| Some((repo.to_string(), n.to_string()));
        assert_eq!(parse_pr("https://github.com/o/r/pull/12"), pr("o/r", "12"));
        assert_eq!(
            parse_pr("https://github.com/o/r/pull/12/files"),
            pr("o/r", "12")
        );
        assert_eq!(parse_pr("o/r#7"), pr("o/r", "7"));
        assert_eq!(parse_pr("https://github.com/o/r/issues/3"), None);
        assert_eq!(parse_pr("https://github.com/o"), None);
        assert_eq!(parse_pr("r#7"), None);
        assert_eq!(parse_pr("o/r#"), None);
        assert_eq!(parse_pr("o/r#x"), None);
        assert_eq!(parse_pr("HEAD"), None);
    }
}
