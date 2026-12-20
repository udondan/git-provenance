//! A second key for a stamp that survives a rebase.
//!
//! A git note belongs to a commit id, and a rebase or an update of a pull
//! request branch on GitHub gives every commit a new id. The patch id of a
//! commit, a hash of its diff, stays the same as long as the changes do. The
//! stamp is therefore also attached to a blob whose content names the patch
//! id, so it can be found again after a rebase. Commits without changes have
//! no patch id and keep only the stamp on their commit id.

use crate::Ctx;

/// Follows the commit id of a stamp found by its changes: the stamp may be of
/// another commit with the same changes, whose id the stamp holds.
pub const MATCHED: &str = " (matched by patch id)";

/// The id of the blob that stands for the changes of `patch`, a diff as
/// `git show` or GitHub's patch format prints it. `write` stores the blob,
/// which `git notes add` needs.
pub fn key_of_patch(ctx: &Ctx, patch: &str, write: bool) -> Option<String> {
    let line = ctx
        .exec(
            "git",
            &["patch-id", "--stable"],
            format!("{patch}\n").as_bytes(),
        )
        .ok()?;
    let id = line.split_whitespace().next()?;
    let args: &[&str] = if write {
        &["hash-object", "-w", "--stdin"]
    } else {
        &["hash-object", "--stdin"]
    };
    ctx.exec(
        "git",
        args,
        format!("git-provenance patch-id {id}\n").as_bytes(),
    )
    .ok()
}

/// The key of the changes of a commit in the current repository.
pub fn key_of_commit(ctx: &Ctx, rev: &str, write: bool) -> Option<String> {
    // Fixed rendering, so the key does not depend on the diff settings of
    // the machine; GitHub's patches use the same.
    let patch = ctx.git(&[
        "-c",
        "diff.interHunkContext=0",
        "-c",
        "diff.suppressBlankEmpty=false",
        "-c",
        "core.quotePath=true",
        "show",
        "--format=",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--unified=3",
        "--diff-algorithm=myers",
        "--find-renames",
        "--full-index",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        rev,
    ])?;
    key_of_patch(ctx, &patch, write)
}
