//! Base64 without padding, with the characters in any order.

pub const STD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// The characters of base64, in the order of a key.
pub struct Alphabet {
    pub chars: [u8; 64],
    pub reverse: [u8; 256],
}

impl Alphabet {
    pub fn new(chars: [u8; 64]) -> Self {
        let mut reverse = [255u8; 256];
        for (i, c) in (0u8..).zip(chars.iter()) {
            reverse[usize::from(*c)] = i;
        }
        Alphabet { chars, reverse }
    }

    pub fn encode(&self, bytes: &[u8]) -> Vec<u8> {
        let mut chars = Vec::with_capacity(bytes.len() * 4 / 3 + 4);
        for group in bytes.chunks(3) {
            let n = (u32::from(group[0]) << 16)
                | (u32::from(*group.get(1).unwrap_or(&0)) << 8)
                | u32::from(*group.get(2).unwrap_or(&0));
            for k in 0..=group.len() {
                chars.push(self.chars[((n >> (18 - 6 * k)) & 63) as usize]);
            }
        }
        chars
    }

    pub fn decode(&self, chars: &[u8]) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        for group in chars.chunks(4) {
            if group.len() < 2 {
                return Err("truncated stamp".into());
            }
            let mut n = 0u32;
            for (k, c) in group.iter().enumerate() {
                let v = self.reverse[*c as usize];
                if v == 255 {
                    return Err("invalid character in stamp".into());
                }
                n |= u32::from(v) << (18 - 6 * k);
            }
            for k in 0..group.len() - 1 {
                bytes.push(((n >> (16 - 8 * k)) & 0xff) as u8);
            }
        }
        Ok(bytes)
    }
}
