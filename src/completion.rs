//! Shell completion: static scripts, as there are only a few commands. A new
//! command has to be added to each of them.

use std::io::Write;

use crate::{Ctx, Result};

const BASH: &str = include_str!("completions/git-provenance.bash");
const ZSH: &str = include_str!("completions/_git-provenance");
const FISH: &str = include_str!("completions/git-provenance.fish");

/// `completion [shell]`: prints the completion script of a shell, given by
/// its name or its path, `$SHELL` by default.
pub fn completion(ctx: &Ctx, args: &[String], out: &mut dyn Write) -> Result<()> {
    let shell = args
        .first()
        .map(String::as_str)
        .or_else(|| ctx.var("SHELL"))
        .unwrap_or_default();
    // A login shell is called `-zsh`.
    let name = shell.rsplit('/').next().unwrap_or(shell);
    let script = match name.trim_start_matches('-') {
        "bash" => BASH,
        "zsh" => ZSH,
        "fish" => FISH,
        _ => return Err("usage: completion bash|zsh|fish".into()),
    };
    out.write_all(script.as_bytes())?;
    Ok(())
}
