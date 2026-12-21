//! The notes of commits in the current repository.

use std::collections::BTreeMap;

use crate::{Ctx, content};

/// The blobs of the notes in `notes_ref`, by the object they belong to.
fn list(ctx: &Ctx, notes_ref: &str) -> BTreeMap<String, String> {
    ctx.git(&["notes", &format!("--ref={notes_ref}"), "list"])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(blob, object)| (object.to_string(), blob.to_string()))
        .collect()
}

/// The commits, each with its note if it has one. If one has none here, the
/// notes of `origin` are read as well.
pub fn of_commits(ctx: &Ctx, name: &str, commits: &[&str]) -> Vec<(String, Option<String>)> {
    let mut lists = vec![list(ctx, name)];
    if commits.iter().any(|commit| !lists[0].contains_key(*commit)) {
        let remote = format!("{name}-remote");
        let refspec = format!("+refs/notes/{name}:refs/notes/{remote}");
        if ctx.git(&["fetch", "-q", "origin", &refspec]).is_some() {
            lists.push(list(ctx, &remote));
        }
    }
    let find = |id: &str| lists.iter().find_map(|notes| notes.get(id));
    commits
        .iter()
        .map(|commit| {
            // The stamp of the commit itself wins over one found by the
            // changes, which a rebase keeps.
            let found = find(commit).map(|blob| (blob, "")).or_else(|| {
                let key = content::key_of_commit(ctx, commit, false)?;
                Some((find(&key)?, content::MATCHED))
            });
            // Read by the blob: the object of a patch key may not exist here.
            let note = found.and_then(|(blob, _)| ctx.git(&["cat-file", "-p", blob]));
            let label = found.map_or("", |(_, label)| label);
            (format!("{commit}{label}"), note)
        })
        .collect()
}
