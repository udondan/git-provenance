//! The stamps of a pull request, read through the GitHub CLI.

use base64::Engine;
use serde_json::Value;

use crate::{Ctx, Result, content};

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
    let blobs: Vec<(String, String)> = listing["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["type"] == "blob")
        .filter_map(|entry| {
            // Notes trees use fan-out directories: ab/cdef… is the note of abcdef….
            let path = entry["path"].as_str()?.replace('/', "");
            Some((path, entry["sha"].as_str()?.to_string()))
        })
        .collect();

    // By commit id, else by the changes, which a rebase keeps.
    let find = |id: &str| blobs.iter().find(|(path, _)| path == id);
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
            Some((_, sha)) => {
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
                let clean: String = content.chars().filter(|c| !c.is_whitespace()).collect();
                let bytes = base64::engine::general_purpose::STANDARD.decode(clean)?;
                Some(String::from_utf8_lossy(&bytes).into_owned())
            }
            None => None,
        };
        notes.push((format!("{commit}{label}"), note));
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::parse_pr;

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
