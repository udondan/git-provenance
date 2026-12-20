//! `config.json`, or the same values from environment variables.

use serde::{Deserialize, Serialize};

use crate::{Ctx, Result, ensure};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    /// age public key (`age1…`) the stamps are encrypted to.
    pub recipient: String,
    /// 64 hex characters: the key of the obfuscation layer.
    pub obf_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_ref: Option<String>,
    /// Token for the GitHub API. With one, the notes of GitHub repositories
    /// are written through the API instead of a git push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_token: Option<String>,
}

impl Config {
    /// From `GIT_PROVENANCE_RECIPIENT` and `GIT_PROVENANCE_OBF_KEY` if both
    /// are set, for machines without a config file; else from `config.json`.
    /// `GIT_PROVENANCE_HOST_LABEL`, `GIT_PROVENANCE_NOTES_REF` and
    /// `GIT_PROVENANCE_GITHUB_TOKEN` override either source.
    pub fn load(ctx: &Ctx) -> Result<Self> {
        let mut config = if let (Some(recipient), Some(obf_key)) = (
            ctx.var("GIT_PROVENANCE_RECIPIENT"),
            ctx.var("GIT_PROVENANCE_OBF_KEY"),
        ) {
            Config {
                recipient: recipient.into(),
                obf_key: obf_key.into(),
                host_label: None,
                notes_ref: None,
                github_token: None,
            }
        } else {
            let path = ctx.home.join("config.json");
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            serde_json::from_str(&text)?
        };
        config.host_label = ctx
            .var("GIT_PROVENANCE_HOST_LABEL")
            .map(Into::into)
            .or(config.host_label);
        config.notes_ref = ctx
            .var("GIT_PROVENANCE_NOTES_REF")
            .map(Into::into)
            .or(config.notes_ref);
        config.github_token = ctx
            .var("GIT_PROVENANCE_GITHUB_TOKEN")
            .map(Into::into)
            .or(config.github_token);
        Ok(config)
    }

    /// The short name of the notes ref, `meta` by default.
    pub fn notes_ref(&self) -> &str {
        self.notes_ref.as_deref().unwrap_or("meta")
    }

    /// The token for the GitHub API; an empty one counts as none.
    pub fn github_token(&self) -> Option<&str> {
        self.github_token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
    }

    pub fn obf_key(&self) -> Result<[u8; 32]> {
        let hex = self.obf_key.trim();
        ensure(
            hex.len() == 64 && hex.is_ascii(),
            "obf_key must be 64 hex characters",
        )?;
        let mut key = [0u8; 32];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)?;
        }
        Ok(key)
    }
}
