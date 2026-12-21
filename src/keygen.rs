//! `keygen`: the keys, `config.json` and `identity.txt`.

use std::io::Write;
use std::path::Path;

use crate::config::{Config, Obfuscation, Profile};
use crate::seal::{Key, Method};
use crate::{Ctx, Result, ensure, pack, seal};

const USAGE: &str = "usage: keygen [host-label] [--encryption pq|x25519|symmetric|none] [--obfuscation full|light|none] [--profile name] [--rotate]";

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

/// The arguments of `keygen`.
#[derive(Default)]
struct KeygenArgs {
    label: Option<String>,
    method: Option<Method>,
    obfuscation: Option<Obfuscation>,
    profile: Option<String>,
    rotate: bool,
}

impl KeygenArgs {
    fn parse(args: &[String]) -> Result<Self> {
        let mut parsed = KeygenArgs::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(USAGE);
            match arg.as_str() {
                "--encryption" => parsed.method = Some(Method::parse(value()?)?),
                "--obfuscation" => parsed.obfuscation = Some(Obfuscation::parse(value()?)?),
                "--profile" => parsed.profile = Some(value()?.clone()),
                "--rotate" => parsed.rotate = true,
                other if parsed.label.is_none() && !other.starts_with('-') => {
                    parsed.label = Some(other.to_string());
                }
                _ => return Err(USAGE.into()),
            }
        }
        if let Some(name) = &parsed.profile {
            let valid = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            ensure(
                !name.is_empty() && !name.starts_with('-') && name.chars().all(valid),
                "the name of a profile may only have letters, digits, - and _",
            )?;
            ensure(
                parsed.label.is_none(),
                "the host label is the same for all profiles: leave out one of the two",
            )?;
        }
        Ok(parsed)
    }
}

/// `keygen [host-label] [--encryption …] [--obfuscation …] [--profile …]
/// [--rotate]`: creates the key and `config.json`, or adds a profile with its
/// own key to it. With `--rotate` it replaces the key of an existing config or
/// profile; what is not given stays, and `identity.txt` keeps the old key, so
/// that existing stamps stay readable.
pub fn keygen(ctx: &Ctx, args: &[String], out: &mut dyn Write) -> Result<()> {
    let args = KeygenArgs::parse(args)?;
    let identity_path = ctx.home.join("identity.txt");
    let config_path = ctx.home.join("config.json");
    let mut config = if args.rotate || args.profile.is_some() {
        Config::read(ctx)?
    } else {
        ensure(
            !identity_path.exists() && !config_path.exists(),
            &format!(
                "{} is set up already, refusing to overwrite it; --rotate replaces the key, --profile adds one",
                ctx.home.display()
            ),
        )?;
        Config::new(String::new(), None)
    };
    // The config itself is the default profile.
    let mut profile = match &args.profile {
        None => Profile {
            key: config.key.clone(),
            obfuscation: Some(config.obfuscation),
            obf_key: config.obf_key.clone(),
        },
        Some(name) if args.rotate => config.profile(name)?.clone(),
        Some(name) => {
            ensure(
                !config.profiles.contains_key(name),
                &format!("the profile {name} exists already; --rotate replaces its key"),
            )?;
            Profile::default()
        }
    };
    let old_key = if args.rotate {
        Some(Key::parse(&profile.key)?)
    } else {
        None
    };
    let method = args
        .method
        .or(old_key.as_ref().map(|key| key.method))
        .unwrap_or(Method::Symmetric);
    let (write_key, read_key) = Key::generate(method);
    profile.key = write_key.to_text();
    profile.obfuscation = args.obfuscation.or(profile.obfuscation);
    if profile.obfuscation.unwrap_or(config.obfuscation) != Obfuscation::None
        && profile.obf_key.is_none()
        && config.obf_key.is_none()
    {
        profile.obf_key = Some(pack::to_hex(&rand::random::<[u8; 32]>()));
    }
    if let Some(name) = &args.profile {
        config.profiles.insert(name.clone(), profile);
    } else {
        config.key = profile.key;
        config.obfuscation = profile.obfuscation.unwrap_or_default();
        config.obf_key = profile.obf_key;
    }
    config.host_label = args.label.or(config.host_label);

    std::fs::create_dir_all(&ctx.home)?;
    let identity = if identity_path.exists() {
        std::fs::read_to_string(&identity_path)?
    } else {
        "# git-provenance keys that read stamps - keep them private".into()
    };
    // The old key may only be in the config, on a machine that got a copy.
    let old_key = old_key.filter(|key| key.method.shared());
    let lines = config
        .obf_keys()
        .map(|key| format!("{}{}", seal::OBF_PREFIX, key.trim()))
        .chain(old_key.iter().chain([&read_key]).map(Key::to_text));
    // First the keys, so that no stamp is written that they can't read.
    write_private(&identity_path, &with_lines(identity, lines))?;
    let text = serde_json::to_string_pretty(&config)? + "\n";
    write_private(&config_path, &text)?;
    writeln!(out, "wrote {}", identity_path.display())?;
    writeln!(out, "wrote {}", config_path.display())?;
    writeln!(out, "{}", note_on(method))?;
    if let Some(name) = &args.profile {
        let command = format!("git config provenance.profile {name}");
        writeln!(out, "To use the profile, run in a repository: {command}")?;
    }
    Ok(())
}

/// `text` with the lines added that it doesn't have yet.
fn with_lines(mut text: String, lines: impl Iterator<Item = String>) -> String {
    for new in lines {
        if !text.lines().any(|line| line.trim() == new) {
            text = format!("{}\n{new}\n", text.trim_end());
        }
    }
    text
}

/// What to know about the keys of a method.
fn note_on(method: Method) -> &'static str {
    match method {
        Method::None => {
            "WARNING: stamps are not encrypted. Everyone who can read the repository can read them: paths, user name, session ids."
        }
        Method::Symmetric => {
            "Keep config.json secret on every machine: its key also reads the stamps."
        }
        Method::X25519 | Method::Pq => {
            "Keep identity.txt on this machine only. The other machines need just config.json, whose public key can't read stamps."
        }
    }
}
