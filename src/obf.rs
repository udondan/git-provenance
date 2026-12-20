//! Obfuscation layer around the age ciphertext.
//!
//! This layer adds no cryptographic strength; the age layer provides that.
//! It hides the format: no recognisable age header, no standard base64, no
//! stable structure. The code is public, so nothing here is fixed: every
//! parameter, the order of the per-chunk steps and the number of rounds are
//! derived from the installation's secret `obf_key`. Two installations with
//! different keys produce structurally different output.
//!
//! Encode pipeline:
//!   for each round (1..=3, from key):
//!     split into chunks (size range from key, sizes per stamp)
//!     per chunk, in an order from the key: reverse / XOR with own keystream
//!       (own key per chunk and round) / rotate bits
//!     shuffle chunk order
//!   insert the masked salt, of a key-derived length, at a key-derived
//!   relative position
//!   base64 with a key-derived alphabet
//!   insert noise characters at key-derived gaps

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher};
use hkdf::Hkdf;
use rand::Rng;
use sha2::Sha256;

const STD_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

struct Stream(ChaCha20);

impl Stream {
    fn new(key: [u8; 32]) -> Self {
        Stream(ChaCha20::new(&key.into(), &[0u8; 12].into()))
    }
    fn u8(&mut self) -> u8 {
        let mut b = [0u8; 1];
        self.0.apply_keystream(&mut b);
        b[0]
    }
    fn u32(&mut self) -> u32 {
        let mut b = [0u8; 4];
        self.0.apply_keystream(&mut b);
        u32::from_be_bytes(b)
    }
    /// uniform-ish value in lo..=hi
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.u32() as usize) % (hi - lo + 1)
    }
    fn xor(&mut self, data: &mut [u8]) {
        self.0.apply_keystream(data);
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.u32() as usize) % (i + 1);
            v.swap(i, j);
        }
    }
}

fn derive(hk: &Hkdf<Sha256>, info: &[u8]) -> [u8; 32] {
    let mut okm = [0u8; 32];
    hk.expand(info, &mut okm).expect("hkdf expand");
    okm
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Reverse,
    Xor,
    Rotate,
}

/// Per-installation profile, derived from the master key only.
struct Profile {
    alphabet: [u8; 64],
    reverse: [u8; 256],
    noise_gaps: Vec<usize>,
    salt_mask: Vec<u8>,
    salt_pos: u8, // relative position of the salt, in 1/256 of the length
    rounds: usize,
    ops: Vec<Op>, // order of per-chunk steps
    chunk_min: usize,
    chunk_max: usize,
}

impl Profile {
    fn new(master: &[u8; 32]) -> Self {
        let hk = Hkdf::<Sha256>::new(None, master);

        let mut alphabet = *STD_ALPHABET;
        Stream::new(derive(&hk, b"alphabet")).shuffle(&mut alphabet);
        let mut reverse = [255u8; 256];
        for (i, c) in (0u8..).zip(alphabet.iter()) {
            reverse[usize::from(*c)] = i;
        }

        let mut s = Stream::new(derive(&hk, b"profile"));
        let gap_min = s.range(2, 5);
        let gap_max = gap_min + s.range(3, 8);
        let pattern_len = s.range(8, 24);
        let noise_gaps = (0..pattern_len)
            .map(|_| s.range(gap_min, gap_max))
            .collect();

        let rounds = s.range(1, 3);
        let mut ops = vec![Op::Reverse, Op::Xor, Op::Rotate];
        s.shuffle(&mut ops);
        let chunk_min = s.range(8, 24);
        let chunk_max = chunk_min + s.range(8, 40);
        let salt_pos = s.u8();
        let salt_len = s.range(6, 16);

        let mut salt_mask = vec![0u8; salt_len];
        Stream::new(derive(&hk, b"salt-mask")).xor(&mut salt_mask);

        Profile {
            alphabet,
            reverse,
            noise_gaps,
            salt_mask,
            salt_pos,
            rounds,
            ops,
            chunk_min,
            chunk_max,
        }
    }

    fn salt_offset(&self, body_len: usize) -> usize {
        body_len * self.salt_pos as usize / 256
    }
}

/// Per-stamp, per-round layout: chunk sizes, flags, order, chunk keys.
struct Layout {
    sizes: Vec<usize>,
    reversed: Vec<bool>,
    rotation: Vec<u32>, // 0 = no rotation
    perm: Vec<usize>,   // perm[position] = original chunk index
    keys: Vec<[u8; 32]>,
}

impl Layout {
    fn new(p: &Profile, master: &[u8; 32], salt: &[u8], round: usize, total: usize) -> Self {
        let hk = Hkdf::<Sha256>::new(Some(salt), master);
        let mut info = b"round".to_vec();
        info.extend_from_slice(&u32::try_from(round).expect("few rounds").to_be_bytes());
        let mut s = Stream::new(derive(&hk, &info));

        let (mut sizes, mut reversed, mut rotation) = (Vec::new(), Vec::new(), Vec::new());
        let mut remaining = total;
        while remaining > 0 {
            let size = s.range(p.chunk_min, p.chunk_max).min(remaining);
            sizes.push(size);
            reversed.push(s.u8() & 1 == 1);
            rotation.push(if s.u8() & 1 == 1 {
                1 + u32::from(s.u8() % 7)
            } else {
                0
            });
            remaining -= size;
        }
        let n = sizes.len();
        let mut perm: Vec<usize> = (0..n).collect();
        s.shuffle(&mut perm);
        let keys = (0..n)
            .map(|i| {
                let mut info = info.clone();
                info.extend_from_slice(b"chunk");
                info.extend_from_slice(&u32::try_from(i).expect("few chunks").to_be_bytes());
                derive(&hk, &info)
            })
            .collect();
        Layout {
            sizes,
            reversed,
            rotation,
            perm,
            keys,
        }
    }

    fn apply(&self, op: Op, i: usize, c: &mut [u8], forward: bool) {
        match op {
            Op::Reverse if self.reversed[i] => c.reverse(),
            Op::Xor => Stream::new(self.keys[i]).xor(c),
            Op::Rotate if self.rotation[i] > 0 => {
                let r = self.rotation[i];
                for b in c.iter_mut() {
                    *b = if forward {
                        b.rotate_left(r)
                    } else {
                        b.rotate_right(r)
                    };
                }
            }
            _ => {}
        }
    }
}

fn scramble_round(
    p: &Profile,
    master: &[u8; 32],
    salt: &[u8],
    round: usize,
    data: &[u8],
) -> Vec<u8> {
    let l = Layout::new(p, master, salt, round, data.len());
    let mut chunks = Vec::with_capacity(l.sizes.len());
    let mut off = 0;
    for (i, &size) in l.sizes.iter().enumerate() {
        let mut c = data[off..off + size].to_vec();
        for &op in &p.ops {
            l.apply(op, i, &mut c, true);
        }
        chunks.push(c);
        off += size;
    }
    l.perm.iter().flat_map(|&o| chunks[o].clone()).collect()
}

fn unscramble_round(
    p: &Profile,
    master: &[u8; 32],
    salt: &[u8],
    round: usize,
    data: &[u8],
) -> Vec<u8> {
    let l = Layout::new(p, master, salt, round, data.len());
    let mut chunks = vec![Vec::new(); l.sizes.len()];
    let mut off = 0;
    for &orig in &l.perm {
        let size = l.sizes[orig];
        let mut c = data[off..off + size].to_vec();
        for &op in p.ops.iter().rev() {
            l.apply(op, orig, &mut c, false);
        }
        chunks[orig] = c;
        off += size;
    }
    chunks.concat()
}

pub fn encode(master: &[u8; 32], data: &[u8]) -> String {
    let p = Profile::new(master);
    let salt: Vec<u8> = (0..p.salt_mask.len()).map(|_| rand::random()).collect();

    let mut body = data.to_vec();
    for round in 0..p.rounds {
        body = scramble_round(&p, master, &salt, round, &body);
    }
    let masked: Vec<u8> = salt
        .iter()
        .zip(p.salt_mask.iter())
        .map(|(a, b)| a ^ b)
        .collect();
    let at = p.salt_offset(body.len());
    let mut bytes = body[..at].to_vec();
    bytes.extend_from_slice(&masked);
    bytes.extend_from_slice(&body[at..]);

    // keyed base64
    let mut chars = Vec::with_capacity(bytes.len() * 4 / 3 + 4);
    for group in bytes.chunks(3) {
        let n = (u32::from(group[0]) << 16)
            | (u32::from(*group.get(1).unwrap_or(&0)) << 8)
            | u32::from(*group.get(2).unwrap_or(&0));
        for k in 0..=group.len() {
            chars.push(p.alphabet[((n >> (18 - 6 * k)) & 63) as usize]);
        }
    }

    // noise
    let mut rng = rand::rng();
    let mut out = String::with_capacity(chars.len() * 5 / 4);
    let (mut cnt, mut j) = (0usize, 0usize);
    for c in chars {
        if cnt == p.noise_gaps[j] {
            out.push(p.alphabet[(rng.next_u32() % 64) as usize] as char);
            j = (j + 1) % p.noise_gaps.len();
            cnt = 0;
        }
        out.push(c as char);
        cnt += 1;
    }
    out
}

pub fn decode(master: &[u8; 32], text: &str) -> Result<Vec<u8>, String> {
    let p = Profile::new(master);

    // strip noise
    let mut chars = Vec::new();
    let (mut cnt, mut j) = (0usize, 0usize);
    for c in text.trim().bytes() {
        if cnt == p.noise_gaps[j] {
            j = (j + 1) % p.noise_gaps.len();
            cnt = 0;
            continue;
        }
        chars.push(c);
        cnt += 1;
    }

    // keyed base64
    let mut bytes = Vec::new();
    for group in chars.chunks(4) {
        if group.len() < 2 {
            return Err("truncated stamp".into());
        }
        let mut n = 0u32;
        for (k, c) in group.iter().enumerate() {
            let v = p.reverse[*c as usize];
            if v == 255 {
                return Err("invalid character in stamp".into());
            }
            n |= u32::from(v) << (18 - 6 * k);
        }
        for k in 0..group.len() - 1 {
            bytes.push(((n >> (16 - 8 * k)) & 0xff) as u8);
        }
    }
    let salt_len = p.salt_mask.len();
    if bytes.len() <= salt_len {
        return Err("stamp too short".into());
    }

    let body_len = bytes.len() - salt_len;
    let at = p.salt_offset(body_len);
    let salt: Vec<u8> = bytes[at..at + salt_len]
        .iter()
        .zip(p.salt_mask.iter())
        .map(|(a, b)| a ^ b)
        .collect();
    let mut body = bytes[..at].to_vec();
    body.extend_from_slice(&bytes[at + salt_len..]);

    for round in (0..p.rounds).rev() {
        body = unscramble_round(&p, master, &salt, round, &body);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_many_keys() {
        for k in 0..64u8 {
            let key = [k.wrapping_mul(37).wrapping_add(11); 32];
            for len in [1usize, 2, 3, 17, 100, 487, 1000] {
                let data: Vec<u8> = (0..len)
                    .map(|i| u8::try_from(i * 31 % 251).unwrap())
                    .collect();
                let s = encode(&key, &data);
                assert_eq!(decode(&key, &s).unwrap(), data, "key {k} len {len}");
            }
        }
    }

    #[test]
    fn differs_each_time() {
        let key = [1u8; 32];
        assert_ne!(encode(&key, b"same input"), encode(&key, b"same input"));
    }

    #[test]
    fn profiles_differ_between_keys() {
        let shapes: std::collections::HashSet<_> = (0..32u8)
            .map(|k| {
                let p = Profile::new(&[k; 32]);
                (
                    p.rounds,
                    format!("{:?}", p.ops),
                    p.chunk_min,
                    p.chunk_max,
                    p.noise_gaps.len(),
                    p.salt_mask.len(),
                )
            })
            .collect();
        assert!(shapes.len() > 20);
    }

    #[test]
    fn wrong_key_does_not_roundtrip() {
        let s = encode(&[3u8; 32], b"some payload bytes here");
        assert_ne!(
            decode(&[4u8; 32], &s).ok().as_deref(),
            Some(&b"some payload bytes here"[..])
        );
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn rejects_broken_stamps() {
        let key = [9u8; 32];
        let p = Profile::new(&key);
        // A character outside the alphabet of this key.
        let foreign = (b'!'..=b'~')
            .find(|c| p.reverse[usize::from(*c)] == 255)
            .unwrap();
        let valid = encode(&key, b"0123456789abcdef");
        let mut broken = valid.clone().into_bytes();
        broken[0] = foreign;
        assert_eq!(
            decode(&key, std::str::from_utf8(&broken).unwrap()).unwrap_err(),
            "invalid character in stamp"
        );
        assert_eq!(decode(&key, "A").unwrap_err(), "truncated stamp");
        assert_eq!(decode(&key, "").unwrap_err(), "stamp too short");
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

    /// A stamp layer written by version 0.1.0. Updates of the crypto crates
    /// must still read it, or existing stamps become unreadable.
    const VECTOR_0_1_0: &str = "7Y6gtIJiVnJlOQV6P3C91v8cEWsLi-VYHRQMhcvJMyuqEc-XYAQ4_2KW8p-yjOU-qeLAKCvuh37c1ZjiCDmibtwhQqVGDQq4WzUpDmI3AWjDP7Q2Qm1iF10qyEglvku21lpPV4-o5qaNOqnPua3tkDB9QDEv9KEpCikUZwIQoD_9yiOFBd852ZtmdDt_us75FUmTCuA9UtRXWId8-NP_4Q4z5Ric0OvyYCXpuAcOcLMain7yISLio45kfSprLDUKe3juS2VUI2FcFyEy8zLUuyFCgz7n3tJtigVPL7F8lu4By13PIqD6oxl2r1HVG1LlUiwGTDSfZbpqArb6YFB5v";

    #[test]
    fn reads_stamps_of_0_1_0() {
        let data: Vec<u8> = (0u8..=200).collect();
        assert_eq!(decode(&[0x5a; 32], VECTOR_0_1_0).unwrap(), data);
    }
}
