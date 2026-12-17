//! Protocol version 1. Pure: text in, messages out. See `tests/protocol/v1/`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u64 = 1;
pub const MAX_FRAME: usize = 64 * 1024;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Hello {
        name: String,
        os: String,
        version: String,
    },
    Welcome {
        heartbeat_seconds: u64,
    },
    Stats(Stats),
    Ping {
        id: Value,
    },
    Pong {
        id: Value,
    },
    Error {
        reason: String,
    },
}

/// What the PC is using right now. Sizes are in KiB.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<u64>,
    pub memory_used_kb: u64,
    pub memory_total_kb: u64,
    pub disk_used_kb: u64,
    pub disk_total_kb: u64,
}

/// Why a frame was refused. The names are the protocol's error reasons.
#[derive(Debug, PartialEq)]
pub enum Refused {
    UnsupportedVersion,
    InvalidMessage,
    UnknownType,
}

impl Refused {
    pub fn reason(&self) -> &'static str {
        match self {
            Refused::UnsupportedVersion => "unsupported_version",
            Refused::InvalidMessage => "invalid_message",
            Refused::UnknownType => "unknown_type",
        }
    }
}

pub fn encode(message: &Message) -> String {
    let mut value = serde_json::to_value(message).expect("messages are always valid JSON");
    value["v"] = VERSION.into();
    value.to_string()
}

pub fn decode(text: &str) -> Result<Message, Refused> {
    let value: Value = serde_json::from_str(text).map_err(|_| Refused::InvalidMessage)?;
    let (Some(version), Some(kind)) = (value["v"].as_u64(), value["type"].as_str()) else {
        return Err(Refused::InvalidMessage);
    };
    // An error is read whatever its version: it may be the one saying ours is too old.
    if version != VERSION && kind != "error" {
        return Err(Refused::UnsupportedVersion);
    }
    if !["hello", "welcome", "stats", "ping", "pong", "error"].contains(&kind) {
        return Err(Refused::UnknownType);
    }
    serde_json::from_value(value).map_err(|_| Refused::InvalidMessage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn examples(folder: &str) -> Vec<(String, String)> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/protocol/v1")
            .join(folder);
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                found.push((name, fs::read_to_string(path).unwrap()));
            }
        }
        assert!(!found.is_empty());
        found
    }

    #[test]
    fn every_example_decodes_and_encodes_back() {
        for (name, text) in examples("") {
            let message = decode(&text).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let ours: Value = serde_json::from_str(&encode(&message)).unwrap();
            let theirs: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(ours, theirs, "{name}");
        }
    }

    #[test]
    fn every_refused_example_is_refused() {
        for (name, text) in examples("refused") {
            let expected = match name.as_str() {
                "unknown_type.json" => Refused::UnknownType,
                "unknown_version.json" => Refused::UnsupportedVersion,
                _ => panic!("no expectation for the new example {name}"),
            };
            assert_eq!(decode(&text), Err(expected), "{name}");
        }
    }

    #[test]
    fn extra_fields_are_ignored_and_junk_is_invalid() {
        let extra = r#"{"v":1,"type":"ping","id":1,"more":true}"#;
        assert_eq!(decode(extra), Ok(Message::Ping { id: 1.into() }));
        for junk in ["", "[]", "{}", r#"{"v":1}"#, r#"{"v":1,"type":"ping"}"#] {
            assert_eq!(decode(junk), Err(Refused::InvalidMessage), "{junk}");
        }
    }
}
