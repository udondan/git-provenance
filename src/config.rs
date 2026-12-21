//! `config.json`, or the same values from environment variables.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::obf::Layer;
use crate::seal::Key;
use crate::{Ctx, Result, ensure};

/// How the format of a stamp is hidden.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Obfuscation {
    Full,
    #[default]
    Light,
    None,
}

impl Obfuscation {
    pub fn parse(name: &str) -> Result<Self> {
        match name.trim() {
            "full" => Ok(Obfuscation::Full),
            "light" => Ok(Obfuscation::Light),
            "none" => Ok(Obfuscation::None),
            _ => Err("the obfuscation must be full, light or none".into()),
        }
    }
}

/// Another key, for the repositories that choose it. What is not set is taken
/// from the config itself, which is the default profile.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obfuscation: Option<Obfuscation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obf_key: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Config {
    /// The key the stamps are encrypted with, see `seal::Key`. Its prefix
    /// selects the encryption. A symmetric one also reads stamps.
    pub key: String,
    #[serde(default)]
    pub obfuscation: Obfuscation,
    /// 64 hex characters: the key of the obfuscation layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obf_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_ref: Option<String>,
    /// Token for the GitHub API. With one, the notes of GitHub repositories
    /// are written through the API instead of a git push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_token: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, Profile>,
}

impl Config {
    pub fn new(key: String, obf_key: Option<String>) -> Self {
        Config {
            key,
            obfuscation: Obfuscation::default(),
            obf_key,
            host_label: None,
            notes_ref: None,
            github_token: None,
            profiles: BTreeMap::new(),
        }
    }

    /// `config.json`, without the environment.
    pub fn read(ctx: &Ctx) -> Result<Self> {
        let path = ctx.home.join("config.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let value: serde_json::Value = serde_json::from_str(&text)?;
        ensure(
            value.get("key").is_some() || value.get("recipient").is_none(),
            &format!(
                "{} is of version 0.2 or older: move {} aside and run keygen",
                path.display(),
                ctx.home.display()
            ),
        )?;
        Ok(serde_json::from_value(value)?)
    }

    /// From `GIT_PROVENANCE_KEY` and `GIT_PROVENANCE_OBF_KEY` if the first is
    /// set, for machines without a config file; else from `config.json`.
    /// `GIT_PROVENANCE_OBFUSCATION`, `GIT_PROVENANCE_HOST_LABEL`,
    /// `GIT_PROVENANCE_NOTES_REF` and `GIT_PROVENANCE_GITHUB_TOKEN` override
    /// either source.
    pub fn load(ctx: &Ctx) -> Result<Self> {
        let var = |name: &str| ctx.var(name).map(String::from);
        let mut config = if let Some(key) = var("GIT_PROVENANCE_KEY") {
            Config::new(key, var("GIT_PROVENANCE_OBF_KEY"))
        } else {
            ensure(
                ctx.var("GIT_PROVENANCE_RECIPIENT").is_none(),
                "GIT_PROVENANCE_RECIPIENT is of version 0.2 or older: replace it by GIT_PROVENANCE_KEY with the key of a new config.json",
            )?;
            Self::read(ctx)?
        };
        if let Some(name) = ctx.var("GIT_PROVENANCE_OBFUSCATION") {
            config.obfuscation = Obfuscation::parse(name)?;
        }
        config.host_label = var("GIT_PROVENANCE_HOST_LABEL").or(config.host_label);
        config.notes_ref = var("GIT_PROVENANCE_NOTES_REF").or(config.notes_ref);
        config.github_token = var("GIT_PROVENANCE_GITHUB_TOKEN").or(config.github_token);
        Ok(config)
    }

    /// The config with the key of the profile that this repository uses, to
    /// write stamps: `GIT_PROVENANCE_PROFILE`, else `provenance.profile` of
    /// the git config, else the default one. A key from the environment is the
    /// only one there. An unknown profile is an error, because the default one
    /// may protect the stamps less.
    pub fn for_repository(mut self, ctx: &Ctx) -> Result<Self> {
        if ctx.var("GIT_PROVENANCE_KEY").is_some() {
            return Ok(self);
        }
        let name = ctx
            .var("GIT_PROVENANCE_PROFILE")
            .map(String::from)
            .or_else(|| ctx.git(&["config", "--get", "provenance.profile"]))
            .unwrap_or_default();
        if name.is_empty() {
            return Ok(self);
        }
        let profile = self.profile(&name)?.clone();
        self.key = profile.key;
        self.obf_key = profile.obf_key.or(self.obf_key);
        if ctx.var("GIT_PROVENANCE_OBFUSCATION").is_none() {
            self.obfuscation = profile.obfuscation.unwrap_or(self.obfuscation);
        }
        Ok(self)
    }

    pub fn profile(&self, name: &str) -> Result<&Profile> {
        Ok(self
            .profiles
            .get(name)
            .ok_or_else(|| format!("unknown profile {name}: it is not in config.json"))?)
    }

    pub fn key(&self) -> Result<Key> {
        Key::parse(&self.key)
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

    /// The layer that new stamps get.
    pub fn layer(&self) -> Result<Layer> {
        let key = || parse_obf_key(self.obf_key.as_deref().unwrap_or_default());
        Ok(match self.obfuscation {
            Obfuscation::Full => Layer::Full(key()?),
            Obfuscation::Light => Layer::Light(key()?),
            Obfuscation::None => Layer::None,
        })
    }

    /// Every `obf_key`, of the config itself and of the profiles.
    pub fn obf_keys(&self) -> impl Iterator<Item = &str> {
        let of_profiles = self.profiles.values().map(|p| &p.obf_key);
        std::iter::once(&self.obf_key)
            .chain(of_profiles)
            .filter_map(Option::as_deref)
    }
}

pub fn parse_obf_key(hex: &str) -> Result<[u8; 32]> {
    let hex = hex.trim();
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
