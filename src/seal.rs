//! Encryption of a stamp: JSON, deflate, random padding, age, obfuscation.
//!
//! The keys are age's hybrid post-quantum keys (ML-KEM-768 with X25519).

use std::io::{Read, Write};

use age::pq::{Identity, Recipient};
use age::secrecy::ExposeSecret;
use rand::Rng;
use serde_json::Value;

use crate::config::Config;
use crate::{Ctx, Result, obf};

/// The plaintext is padded to a multiple of this, so its length tells little.
const PAD_BLOCK: usize = 128;

fn parse_recipient(text: &str) -> Result<Recipient> {
    Ok(text
        .trim()
        .parse()
        .map_err(|e: &str| format!("invalid recipient: {e}"))?)
}

pub fn parse_identity(text: &str) -> Result<Identity> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("AGE-SECRET-KEY-PQ-"))
        .ok_or("no AGE-SECRET-KEY-PQ line in the identity file")?;
    Ok(line
        .parse()
        .map_err(|e: &str| format!("invalid identity: {e}"))?)
}

/// The private key, from `identity.txt`.
pub fn load_identity(ctx: &Ctx) -> Result<Identity> {
    let path = ctx.home.join("identity.txt");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("no private key ({}): {e}", path.display()))?;
    parse_identity(&text)
}

/// The text of a new identity file and the public key that goes with it.
pub fn new_identity() -> (String, String) {
    let identity = Identity::generate();
    let recipient = identity.to_public().to_string();
    let text = format!(
        "# git-provenance private key - keep it on this machine only\n# public key: {recipient}\n{}\n",
        identity.to_string().expose_secret()
    );
    (text, recipient)
}

pub fn seal(config: &Config, payload: &Value) -> Result<String> {
    let raw = serde_json::to_vec(payload)?;
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&raw)?;
    let deflated = z.finish()?;
    let length = u16::try_from(deflated.len()).map_err(|_| "stamp too large")?;
    let mut plain = length.to_be_bytes().to_vec();
    plain.extend_from_slice(&deflated);
    let mut pad = vec![0u8; plain.len().div_ceil(PAD_BLOCK) * PAD_BLOCK - plain.len()];
    rand::rng().fill_bytes(&mut pad);
    plain.extend_from_slice(&pad);

    let recipient = parse_recipient(&config.recipient)?;
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))?;
    let mut ciphertext = Vec::new();
    let mut writer = encryptor.wrap_output(&mut ciphertext)?;
    writer.write_all(&plain)?;
    writer.finish()?;
    Ok(obf::encode(&config.obf_key()?, &ciphertext))
}

pub fn open(config: &Config, identity: &Identity, stamp: &str) -> Result<Value> {
    let ciphertext = obf::decode(&config.obf_key()?, stamp)?;
    let decryptor = age::Decryptor::new(&ciphertext[..])?;
    let mut reader = decryptor.decrypt(std::iter::once(identity as &dyn age::Identity))?;
    let mut plain = Vec::new();
    reader.read_to_end(&mut plain)?;
    let length = plain
        .get(..2)
        .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])));
    let deflated = length
        .and_then(|n| plain.get(2..2 + n))
        .ok_or("stamp has a wrong length")?;
    let mut raw = Vec::new();
    flate2::read::DeflateDecoder::new(deflated).read_to_end(&mut raw)?;
    Ok(serde_json::from_slice(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(recipient: String) -> Config {
        Config {
            recipient,
            obf_key: "11".repeat(32),
            host_label: None,
            notes_ref: None,
            github_token: None,
        }
    }

    #[test]
    fn roundtrip() {
        let (text, recipient) = new_identity();
        let identity = parse_identity(&text).unwrap();
        let config = config(recipient);
        let value = serde_json::json!({"a": 1, "path": "/x"});
        let stamp = seal(&config, &value).unwrap();
        assert!(!stamp.contains("YWdl"), "no visible age header");
        assert_eq!(open(&config, &identity, &stamp).unwrap(), value);
    }

    #[test]
    fn wrong_length_is_an_error() {
        let (text, recipient) = new_identity();
        let identity = parse_identity(&text).unwrap();
        let config = config(recipient.clone());
        let recipient = parse_recipient(&recipient).unwrap();
        let encryptor =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .unwrap();
        let mut ciphertext = Vec::new();
        let mut writer = encryptor.wrap_output(&mut ciphertext).unwrap();
        writer.write_all(&[0xff, 0xff, 1]).unwrap();
        writer.finish().unwrap();
        let stamp = obf::encode(&config.obf_key().unwrap(), &ciphertext);
        assert_eq!(
            open(&config, &identity, &stamp).unwrap_err().to_string(),
            "stamp has a wrong length"
        );
    }

    #[test]
    fn bad_keys() {
        assert!(
            parse_recipient("nope")
                .unwrap_err()
                .to_string()
                .starts_with("invalid recipient")
        );
        let error = |text: &str| parse_identity(text).err().unwrap().to_string();
        assert!(error("AGE-SECRET-KEY-PQ-1NOPE").starts_with("invalid identity"));
        let missing = "no AGE-SECRET-KEY-PQ line in the identity file";
        assert_eq!(error("# nothing"), missing);
        // A classic X25519 key is not accepted.
        assert_eq!(error("AGE-SECRET-KEY-1QYQSZQGPQYQSZQGPQ"), missing);
    }
}
