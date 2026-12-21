//! Encryption of a stamp: the packed record, encrypted, then obfuscated.
//!
//! ```text
//! header (1) | encapsulated key or nonce | ciphertext with tag
//! ```
//!
//! The header holds the version of the format and the method, and is
//! authenticated. The key of the config selects the method, by its prefix.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use hpke::kem::{X25519HkdfSha256, XWingRejectNonContrib};
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use serde_json::Value;

use crate::config::Config;
use crate::{Ctx, Result, ensure, obf, pack};

const VERSION: u8 = 1;
/// The plaintext is padded to a multiple of this, so its length tells little.
const PAD_BLOCK: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
/// Binds the keys to this use of HPKE.
const INFO: &[u8] = b"git-provenance stamp";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Method {
    None = 0,
    Symmetric = 1,
    X25519 = 2,
    Pq = 3,
}

impl Method {
    const ALL: [Method; 4] = [Method::Pq, Method::X25519, Method::Symmetric, Method::None];

    pub fn name(self) -> &'static str {
        match self {
            Method::None => "none",
            Method::Symmetric => "symmetric",
            Method::X25519 => "x25519",
            Method::Pq => "pq",
        }
    }

    pub fn parse(name: &str) -> Result<Self> {
        Ok(Self::ALL
            .into_iter()
            .find(|m| m.name() == name)
            .ok_or("the encryption must be pq, x25519, symmetric or none")?)
    }

    /// Whether the key that writes stamps also reads them.
    pub fn shared(self) -> bool {
        matches!(self, Method::Symmetric | Method::None)
    }

    fn header(self) -> u8 {
        VERSION << 4 | self as u8
    }
}

/// A key as text: `none` or `<method>:<base64url>`, for the private half of a
/// key pair `<method>-private:<base64url>`.
#[derive(Clone, PartialEq)]
pub struct Key {
    pub method: Method,
    private: bool,
    bytes: Vec<u8>,
}

impl Key {
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let (name, encoded) = text.split_once(':').unwrap_or((text, ""));
        let (name, private) = name
            .strip_suffix("-private")
            .map_or((name, false), |name| (name, true));
        // Without the text: it may be a secret.
        let method = Method::parse(name).map_err(|_| "invalid key: unknown method")?;
        ensure(!(private && method.shared()), "invalid key: unknown method")?;
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| "invalid key: not base64url")?;
        let length = match (method, private) {
            (Method::None, _) => 0,
            (Method::Pq, false) => <XWingRejectNonContrib as Kem>::PublicKey::size(),
            _ => KEY_LEN,
        };
        ensure(bytes.len() == length, "invalid key: wrong length")?;
        Ok(Key {
            method,
            private,
            bytes,
        })
    }

    pub fn to_text(&self) -> String {
        let name = self.method.name();
        if self.method == Method::None {
            return name.into();
        }
        let suffix = if self.private { "-private" } else { "" };
        format!("{name}{suffix}:{}", URL_SAFE_NO_PAD.encode(&self.bytes))
    }

    fn reads(&self) -> bool {
        self.private || self.method.shared()
    }

    /// A new key: the one that writes stamps and the one that reads them.
    pub fn generate(method: Method) -> (Key, Key) {
        let (public, private) = match method {
            Method::None => (Vec::new(), Vec::new()),
            Method::Symmetric => {
                let key: [u8; KEY_LEN] = rand::random();
                (key.to_vec(), key.to_vec())
            }
            Method::X25519 => key_pair::<X25519HkdfSha256>(),
            Method::Pq => key_pair::<XWingRejectNonContrib>(),
        };
        let key = |private: bool, bytes| Key {
            method,
            private,
            bytes,
        };
        (key(false, public), key(!method.shared(), private))
    }

    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>> {
        ensure(!self.private, "the config needs the public key")?;
        let aad = [self.method.header()];
        let sealed = match self.method {
            Method::None => plain.to_vec(),
            Method::Symmetric => {
                let nonce: [u8; NONCE_LEN] = rand::random();
                let sealed = self
                    .cipher()?
                    .encrypt(
                        &nonce.into(),
                        Payload {
                            msg: &pad(plain),
                            aad: &aad,
                        },
                    )
                    .ok()
                    .ok_or("encryption failed")?;
                [nonce.to_vec(), sealed].concat()
            }
            Method::X25519 => hpke_seal::<X25519HkdfSha256>(&self.bytes, &pad(plain), &aad)?,
            Method::Pq => hpke_seal::<XWingRejectNonContrib>(&self.bytes, &pad(plain), &aad)?,
        };
        Ok([aad.to_vec(), sealed].concat())
    }

    /// The plaintext of `stamp`, or `None` if this key does not fit.
    fn decrypt(&self, stamp: &[u8]) -> Option<Vec<u8>> {
        let (aad, sealed) = stamp.split_at_checked(1)?;
        if aad != [self.method.header()] {
            return None;
        }
        match self.method {
            Method::None => Some(sealed.to_vec()),
            Method::Symmetric => {
                let (nonce, msg) = sealed.split_first_chunk::<NONCE_LEN>()?;
                let plain = self
                    .cipher()
                    .ok()?
                    .decrypt(&(*nonce).into(), Payload { msg, aad })
                    .ok()?;
                unpad(plain)
            }
            Method::X25519 => unpad(hpke_open::<X25519HkdfSha256>(&self.bytes, sealed, aad)?),
            Method::Pq => unpad(hpke_open::<XWingRejectNonContrib>(
                &self.bytes,
                sealed,
                aad,
            )?),
        }
    }

    fn cipher(&self) -> Result<chacha20poly1305::ChaCha20Poly1305> {
        Ok(chacha20poly1305::ChaCha20Poly1305::new_from_slice(
            &self.bytes,
        )?)
    }
}

fn key_pair<K: Kem>() -> (Vec<u8>, Vec<u8>) {
    let (private, public) = K::gen_keypair();
    (public.to_bytes().to_vec(), private.to_bytes().to_vec())
}

fn hpke_seal<K: Kem>(public: &[u8], plain: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let public = K::PublicKey::from_bytes(public)?;
    let (encapsulated, sealed) = hpke::single_shot_seal::<
        hpke::aead::ChaCha20Poly1305,
        hpke::kdf::HkdfSha256,
        K,
    >(&OpModeS::Base, &public, INFO, plain, aad)?;
    Ok([encapsulated.to_bytes().to_vec(), sealed].concat())
}

fn hpke_open<K: Kem>(private: &[u8], stamp: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
    let private = K::PrivateKey::from_bytes(private).ok()?;
    let (encapsulated, sealed) = stamp.split_at_checked(K::EncappedKey::size())?;
    let encapsulated = K::EncappedKey::from_bytes(encapsulated).ok()?;
    hpke::single_shot_open::<hpke::aead::ChaCha20Poly1305, hpke::kdf::HkdfSha256, K>(
        &OpModeR::Base,
        &private,
        &encapsulated,
        INFO,
        sealed,
        aad,
    )
    .ok()
}

/// Pads with zeros and, as the last byte, the length of the padding.
fn pad(plain: &[u8]) -> Vec<u8> {
    let n = PAD_BLOCK - plain.len() % PAD_BLOCK;
    let mut padded = plain.to_vec();
    padded.resize(plain.len() + n - 1, 0);
    padded.push(u8::try_from(n).expect("a small block"));
    padded
}

fn unpad(mut padded: Vec<u8>) -> Option<Vec<u8>> {
    let n = usize::from(*padded.last()?);
    padded.truncate(padded.len().checked_sub(n)?);
    Some(padded)
}

/// The keys in the text of an identity file.
fn parse_identity(text: &str) -> Result<Vec<Key>> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(Key::parse)
        .collect()
}

/// Every key that can read stamps: the ones of `identity.txt`, and the one of
/// the config unless it is a public key.
pub fn load_keys(ctx: &Ctx, config: &Config) -> Result<Vec<Key>> {
    let own = config.key()?;
    let path = ctx.home.join("identity.txt");
    let mut keys = match std::fs::read_to_string(&path) {
        Ok(text) => parse_identity(&text).map_err(|e| format!("{}: {e}", path.display()))?,
        Err(_) if own.reads() => Vec::new(),
        Err(e) => return Err(format!("no private key ({}): {e}", path.display()).into()),
    };
    if !keys.contains(&own) {
        keys.push(own);
    }
    keys.retain(Key::reads);
    ensure(
        !keys.is_empty(),
        &format!("no private key in {}", path.display()),
    )?;
    Ok(keys)
}

pub fn seal(config: &Config, record: &Value) -> Result<String> {
    let layer = config.layer(config.obfuscation)?;
    let sealed = config.key()?.encrypt(&pack::pack(record)?)?;
    Ok(obf::encode(&layer, &sealed))
}

/// Decrypts a stamp with whichever key fits. The obfuscation may have been
/// changed since, so every one is tried, the one of the config first.
pub fn open(config: &Config, keys: &[Key], stamp: &str) -> Result<Value> {
    for layer in config.layers()? {
        let Ok(bytes) = obf::decode(&layer, stamp) else {
            continue;
        };
        let record = keys
            .iter()
            .filter_map(|key| key.decrypt(&bytes))
            .find_map(|plain| pack::unpack(&plain).ok());
        if let Some(record) = record {
            return Ok(record);
        }
    }
    Err("no key fits, or it is damaged or of version 0.2 or older".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Obfuscation;

    const OBF_KEY: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn config(key: &Key, obfuscation: Obfuscation) -> Config {
        Config {
            obfuscation,
            ..Config::new(key.to_text(), Some(OBF_KEY.into()))
        }
    }

    #[test]
    fn roundtrips_every_combination() {
        let record = pack::example();
        for method in Method::ALL {
            let (public, private) = Key::generate(method);
            assert!(Key::parse(&private.to_text()).unwrap() == private);
            for obfuscation in Obfuscation::ALL {
                let config = config(&public, obfuscation);
                let stamp = seal(&config, &record).unwrap();
                // Also after the obfuscation was changed.
                for now in Obfuscation::ALL {
                    let config = self::config(&public, now);
                    let keys = [private.clone()];
                    assert_eq!(open(&config, &keys, &stamp).unwrap(), record);
                }
                // The wrong key: another one, and one of another method.
                for other in Method::ALL {
                    let (_, key) = Key::generate(other);
                    if key != private {
                        assert!(open(&config, &[key], &stamp).is_err());
                    }
                }
            }
        }
    }

    /// Stamps of version 0.3.0. If this fails, a change made the stamps that
    /// exist unreadable.
    #[test]
    fn reads_stamps_of_0_3_0() {
        let mut methods = Vec::new();
        for line in include_str!("vectors.txt").lines() {
            let (key, stamp) = line.split_once(' ').unwrap();
            let key = Key::parse(key).unwrap();
            methods.push(key.method);
            let config = config(&key, Obfuscation::Light);
            assert_eq!(open(&config, &[key], stamp).unwrap(), pack::example());
        }
        assert_eq!(methods, Method::ALL);
    }

    #[test]
    fn rejects_damaged_stamps() {
        for method in [Method::Pq, Method::X25519, Method::Symmetric] {
            let (public, private) = Key::generate(method);
            let stamp = public.encrypt(b"text").unwrap();
            assert_eq!(private.decrypt(&stamp).unwrap(), b"text");
            for i in [0, 1, stamp.len() / 2, stamp.len() - 1] {
                let mut changed = stamp.clone();
                changed[i] ^= 1;
                assert!(private.decrypt(&changed).is_none(), "{method:?} byte {i}");
                assert!(private.decrypt(&stamp[..i]).is_none(), "{method:?} {i}");
            }
        }
    }

    #[test]
    fn pads_to_blocks() {
        for n in 0..40 {
            let plain = vec![7; n];
            let padded = pad(&plain);
            assert_eq!(padded.len() % PAD_BLOCK, 0);
            assert_eq!(unpad(padded).unwrap(), plain);
        }
        assert!(unpad(vec![]).is_none());
        assert!(unpad(vec![9]).is_none());
    }

    #[test]
    fn bad_keys() {
        let error = |text: &str| Key::parse(text).err().unwrap().to_string();
        assert_eq!(error("age1xyz"), "invalid key: unknown method");
        assert_eq!(error("symmetric-private:AA"), "invalid key: unknown method");
        assert_eq!(error("symmetric:?"), "invalid key: not base64url");
        assert_eq!(error("x25519:AA"), "invalid key: wrong length");
        assert_eq!(error("none:AA"), "invalid key: wrong length");
        let (_, private) = Key::generate(Method::X25519);
        assert!(private.encrypt(b"x").is_err());
    }

    /// The sizes in the README, in characters. Only the ones of `full` depend
    /// on the key of the obfuscation, so they are averages.
    #[test]
    fn sizes() {
        for (method, limit, full_limit) in [
            (Method::Pq, 1760, 2150),
            (Method::X25519, 310, 400),
            (Method::Symmetric, 280, 365),
            (Method::None, 240, 315),
        ] {
            let (key, _) = Key::generate(method);
            let size = |obfuscation, i: u8| {
                let config = Config {
                    obf_key: Some(format!("{i:02x}").repeat(32)),
                    ..config(&key, obfuscation)
                };
                seal(&config, &pack::example()).unwrap().len()
            };
            let light = size(Obfuscation::Light, 1);
            let full = (0..64).map(|i| size(Obfuscation::Full, i)).sum::<usize>() / 64;
            println!("{:10} full {full}, light {light}", method.name());
            assert_eq!(light, size(Obfuscation::None, 1));
            assert!(light <= limit && full <= full_limit);
        }
    }
}
