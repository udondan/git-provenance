//! The compact binary form of a stamp's record.
//!
//! ```text
//! flags (1) | ts (5) | commit (20 or 32) | session id (16) | text
//! ```
//!
//! The text part holds the fields of [`FIELDS`], the environment and the
//! process names, each string with its length in front. It is deflated with
//! [`DICTIONARY`] when that makes it smaller. Everything here is part of the
//! format: changing it needs a new version in `seal`, or stamps that exist
//! become unreadable. Only new names at the end of `RECORDED_ENV` are fine.

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use serde_json::{Map, Value, json};

use crate::payload::RECORDED_ENV;
use crate::{Result, ensure};

const WORKTREE: u8 = 1;
const SSH: u8 = 1 << 1;
const SHA1: u8 = 1 << 2;
const SHA256: u8 = 1 << 3;
const SESSION: u8 = 1 << 4;
const DEFLATED: u8 = 1 << 5;

const FIELDS: [&str; 7] = [
    "host",
    "hostname",
    "user",
    "path",
    "main_repo",
    "branch",
    "remote",
];
const SESSION_ID: &str = "CLAUDE_CODE_SESSION_ID";
const TS_LEN: usize = 5;
const UUID_LEN: usize = 16;

/// The longest text part. It bounds what a stamp can inflate to.
const MAX_TEXT: usize = 1 << 16;

/// Text that is likely in a stamp, the most likely last.
const DICTIONARY: &[u8] = b"environment-manageriTerm.appApple_Terminalghosttytmuxvscodecodex\
systemdlaunchdcronsshdloginfishnodesdk-clisdk-tsremoteclaude-vscodeautomation:.local\
raspberrypiubuntucloudpimacdevelopmasterchore/docs/feat/fix/mainroot/home/user/Users/\
/.claude/worktrees//Code/github.com/git@github.com:https://github.com/.git\
lefthookhuskypre-commitpost-rewritebashzshclaudeclishgitpost-commit";

/// The bytes of `text` if it is lower-case hex, which `unpack` gives back.
fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(*pair.get(1)?)?))
        .collect()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::new(), |hex, b| hex + &format!("{b:02x}"))
}

fn uuid_text(bytes: &[u8]) -> String {
    let hex = to_hex(bytes);
    [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-")
}

/// Appends a string: its length plus one as a varint, 0 for none, then it.
fn put(out: &mut Vec<u8>, text: Option<&str>) {
    let mut n = text.map_or(0, |t| t.len() + 1);
    while n > 0x7f {
        out.push(0x80 | u8::try_from(n & 0x7f).expect("seven bits"));
        n >>= 7;
    }
    out.push(u8::try_from(n).expect("seven bits"));
    out.extend_from_slice(text.unwrap_or_default().as_bytes());
}

fn deflate(text: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut z = Compress::new(Compression::best(), false);
    z.set_dictionary(DICTIONARY)?;
    let mut out = Vec::with_capacity(text.len());
    // It does not end when the output would be longer than the input.
    let status = z.compress_vec(text, &mut out, FlushCompress::Finish)?;
    Ok((status == Status::StreamEnd && out.len() < text.len()).then_some(out))
}

fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut z = Decompress::new(false);
    z.set_dictionary(DICTIONARY)?;
    let mut out = Vec::with_capacity(MAX_TEXT);
    let status = z.decompress_vec(data, &mut out, FlushDecompress::Finish)?;
    let complete = status == Status::StreamEnd && z.total_in() == data.len() as u64;
    ensure(complete, "stamp is damaged")?;
    Ok(out)
}

/// Packs a record as `payload::build` makes it.
pub fn pack(record: &Value) -> Result<Vec<u8>> {
    let env = &record["env"];
    let mut flags = 0;
    let mut set = |flag: u8, on: bool| flags |= if on { flag } else { 0 };
    set(WORKTREE, record["worktree"] == true);
    set(SSH, env["SSH"] == true);

    let commit = record["commit"]
        .as_str()
        .and_then(from_hex)
        .filter(|hash| matches!(hash.len(), 20 | 32))
        .unwrap_or_default();
    set(SHA1, commit.len() == 20);
    set(SHA256, commit.len() == 32);
    let session = env[SESSION_ID].as_str().and_then(|id| {
        let bytes = from_hex(&id.replace('-', "")).filter(|b| b.len() == UUID_LEN)?;
        (uuid_text(&bytes) == id).then_some(bytes)
    });
    set(SESSION, session.is_some());

    let mut text = Vec::new();
    for field in FIELDS {
        put(&mut text, record[field].as_str());
    }
    let vars: Vec<(u8, &str)> = (0u8..)
        .zip(RECORDED_ENV)
        .filter(|(_, name)| session.is_none() || **name != SESSION_ID)
        .filter_map(|(i, name)| Some((i, env[*name].as_str()?)))
        .collect();
    text.push(u8::try_from(vars.len())?);
    for (i, value) in vars {
        text.push(i);
        put(&mut text, Some(value));
    }
    for name in record["procs"].as_array().into_iter().flatten() {
        put(&mut text, name.as_str());
    }
    ensure(text.len() <= MAX_TEXT, "stamp too large")?;
    let deflated = deflate(&text)?;
    set(DEFLATED, deflated.is_some());

    let ts = record["ts"].as_u64().unwrap_or_default().to_be_bytes();
    let mut out = vec![flags];
    out.extend_from_slice(&ts[ts.len() - TS_LEN..]);
    out.extend_from_slice(&commit);
    out.extend_from_slice(&session.unwrap_or_default());
    out.extend_from_slice(&deflated.unwrap_or(text));
    Ok(out)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("stamp is damaged")?;
        self.0 = rest;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn string(&mut self) -> Result<Option<&'a str>> {
        let (mut n, mut shift) = (0, 0);
        loop {
            let b = self.byte()?;
            n |= usize::from(b & 0x7f) << shift;
            shift += 7;
            if b < 0x80 {
                break;
            }
            ensure(shift < 21, "stamp is damaged")?;
        }
        if n == 0 {
            return Ok(None);
        }
        Ok(Some(std::str::from_utf8(self.take(n - 1)?)?))
    }
}

/// The record that `pack` packed.
pub fn unpack(data: &[u8]) -> Result<Value> {
    let mut head = Reader(data);
    let flags = head.byte()?;
    let has = |flag: u8| flags & flag != 0;
    let ts = head
        .take(TS_LEN)?
        .iter()
        .fold(0u64, |ts, b| ts << 8 | u64::from(*b));
    let commit = match (has(SHA1), has(SHA256)) {
        (true, _) => Some(to_hex(head.take(20)?)),
        (_, true) => Some(to_hex(head.take(32)?)),
        _ => None,
    };
    let mut env = Map::new();
    if has(SESSION) {
        env.insert(SESSION_ID.into(), json!(uuid_text(head.take(UUID_LEN)?)));
    }
    if has(SSH) {
        env.insert("SSH".into(), json!(true));
    }

    let text = if has(DEFLATED) {
        inflate(head.0)?
    } else {
        head.0.to_vec()
    };
    let mut text = Reader(&text);
    let mut p = Map::new();
    for field in FIELDS {
        p.insert(field.into(), json!(text.string()?));
    }
    if has(WORKTREE) {
        p.insert("worktree".into(), json!(true));
    } else {
        p.remove("main_repo");
    }
    for _ in 0..text.byte()? {
        let i = usize::from(text.byte()?);
        // A newer version may have recorded a variable this one doesn't know.
        let name = RECORDED_ENV
            .get(i)
            .map_or_else(|| format!("unknown variable {i}"), ToString::to_string);
        env.insert(name, json!(text.string()?));
    }
    let mut procs = Vec::new();
    while !text.0.is_empty() {
        procs.push(text.string()?);
    }
    p.insert("v".into(), json!(1));
    p.insert("ts".into(), json!(ts));
    p.insert("commit".into(), json!(commit));
    p.insert("env".into(), Value::Object(env));
    p.insert("procs".into(), json!(procs));
    Ok(Value::Object(p))
}

/// A typical record: a commit of an AI agent session in a worktree.
#[cfg(test)]
pub fn example() -> Value {
    json!({
        "v": 1,
        "host": "mac",
        "hostname": "Janes-MacBook-Pro.local",
        "user": "jane",
        "commit": "3f786850e387550fdab836ed7e6dc881de23001b",
        "path": "/Users/jane/Code/github.com/octo-org/hello-world/.claude/worktrees/retry-uploads",
        "worktree": true,
        "main_repo": "/Users/jane/Code/github.com/octo-org/hello-world",
        "branch": "feat/retry-uploads",
        "remote": "https://github.com/octo-org/hello-world.git",
        "env": {
            "CLAUDECODE": "1",
            "CLAUDE_CODE_ENTRYPOINT": "claude-vscode",
            "CLAUDE_CODE_SESSION_ID": "0b5a7c1e-93d4-4f6a-8e21-6c0d9f3b7a58",
            "CLAUDE_CODE_SESSION_ATTENDED": "1",
            "TERM_PROGRAM": "vscode"
        },
        "procs": ["post-commit", "git", "zsh", "claude", "Code Helper (Plugin)"],
        "ts": 1_790_000_000
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips() {
        let mut plain = example();
        let p = plain.as_object_mut().unwrap();
        p.remove("worktree");
        p.remove("main_repo");
        let mut variants = vec![example(), plain.clone()];
        for (field, value) in [
            ("commit", json!("ab".repeat(32))),
            ("commit", json!(null)),
            ("branch", json!(null)),
            ("branch", json!("")),
            ("user", json!("jürgen")),
            ("path", json!("/long".repeat(100))),
            ("procs", json!([])),
            ("env", json!({})),
            ("env", json!({"SSH": true, SESSION_ID: "session-1"})),
            // Not the form that `unpack` writes.
            (
                "env",
                json!({SESSION_ID: "0B5A7C1E-93d4-4f6a-8e21-6c0d9f3b7a58"}),
            ),
            (
                "env",
                json!({SESSION_ID: "0b5a7c1e93d44f6a8e216c0d9f3b7a58"}),
            ),
        ] {
            let mut variant = plain.clone();
            variant[field] = value;
            variants.push(variant);
        }
        for record in variants {
            assert_eq!(unpack(&pack(&record).unwrap()).unwrap(), record);
        }
    }

    #[test]
    fn stores_text_that_does_not_shrink() {
        let record = json!({"v": 1, "host": "q", "hostname": "Zx", "user": "J7w", "path": "K%vQ",
            "branch": "", "remote": "X!z", "commit": null, "env": {}, "procs": [], "ts": 5});
        let packed = pack(&record).unwrap();
        assert_eq!(packed[0] & DEFLATED, 0);
        assert_eq!(unpack(&packed).unwrap(), record);
    }

    #[test]
    fn rejects_what_is_too_large() {
        let mut record = example();
        record["path"] = json!("x".repeat(MAX_TEXT));
        assert_eq!(pack(&record).unwrap_err().to_string(), "stamp too large");
    }

    #[test]
    fn rejects_damaged_data() {
        let packed = pack(&example()).unwrap();
        for n in 0..packed.len() {
            assert!(unpack(&packed[..n]).is_err(), "{n} bytes");
        }
        let mut longer = packed;
        longer.push(0);
        assert!(unpack(&longer).is_err());
        // A length that never ends, and text that is not UTF-8.
        assert!(unpack(&[0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]).is_err());
        assert!(unpack(&[0, 0, 0, 0, 0, 0, 2, 0xff]).is_err());
    }

    #[test]
    fn keeps_variables_of_newer_versions() {
        // Seven empty fields, one variable, no processes.
        let mut data = vec![0; 1 + TS_LEN + FIELDS.len()];
        data.extend_from_slice(&[1, 200, 2, b'x']);
        assert_eq!(
            unpack(&data).unwrap()["env"],
            json!({"unknown variable 200": "x"})
        );
    }
}
