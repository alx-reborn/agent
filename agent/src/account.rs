//! Accounts: one provider credential each, in `<home>/accounts/<name>/auth.json`,
//! in the format of the agent program (pi-rust). Owner access only.

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use crate::{providers, report, store};

/// Letters, digits, `-` and `_` only: the name becomes a folder name.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The agent reads a key starting with `!` as a command to run and one starting
/// with `$` as an environment variable name, so neither is accepted.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic()) && !key.starts_with(['!', '$'])
}

/// `existing` auth.json text plus the key of `provider`. Other entries are kept as they are
/// (an OAuth entry can sit next to an api_key one); the same provider twice is refused.
pub fn with_entry(existing: Option<&str>, provider: &str, key: &str) -> Result<String, String> {
    providers::check(provider)?;
    let mut entries = match existing {
        Some(text) => match serde_json::from_str(text) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => return Err("the account's auth.json is not a JSON object".into()),
        },
        None => serde_json::Map::new(),
    };
    if entries.contains_key(provider) {
        return Err(format!(
            "the account already holds {provider}; one provider has one entry"
        ));
    }
    entries.insert(
        provider.into(),
        serde_json::json!({ "type": "api_key", "key": key }),
    );
    Ok(serde_json::Value::Object(entries).to_string())
}

/// `[]` is anthropic, `["--provider", id]` is `id`.
pub fn parse_provider<'a>(words: &[&'a str]) -> Option<&'a str> {
    match words {
        [] => Some("anthropic"),
        ["--provider", id] => Some(id),
        _ => None,
    }
}

fn accounts_dir() -> Result<PathBuf, String> {
    Ok(store::home()?.join("accounts"))
}

/// The folder of an existing account; the agent is pointed at it.
pub fn dir(name: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err("the account name may only have letters, digits, - and _".into());
    }
    let dir = accounts_dir()?.join(name);
    if !dir.join("auth.json").is_file() {
        return Err(format!(
            "no account {name}; add it with `alx account add {name}`"
        ));
    }
    Ok(dir)
}

/// The text of the account's auth.json.
pub fn read(dir: &Path) -> String {
    fs::read_to_string(dir.join("auth.json")).unwrap_or_default()
}

/// The folder of the account, made (0700, with an empty 0600 auth.json) when missing.
/// The second value tells that it was made now.
pub fn ensure(name: &str) -> Result<(PathBuf, bool), String> {
    if !valid_name(name) {
        return Err("the account name may only have letters, digits, - and _".into());
    }
    let dir = accounts_dir()?.join(name);
    if dir.join("auth.json").exists() {
        return Ok((dir, false));
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .recursive(true)
        .create(&dir)
        .map_err(|e| format!("cannot write {}: {e}", dir.display()))?;
    write_replacing(&dir.join("auth.json.tmp"), &dir.join("auth.json"), "{}")
        .map_err(|e| format!("cannot write {}: {e}", dir.display()))?;
    Ok((dir, true))
}

/// Creates the account, or adds a provider to it. Folder 0700, file 0600. The agent's
/// own lock (`auth.json.lock`, a folder) is held while the file is replaced.
pub fn add(name: &str, provider: &str, key: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err("the account name may only have letters, digits, - and _".into());
    }
    let dir = accounts_dir()?.join(name);
    let path = dir.join("auth.json");
    let existed = path.exists();
    let fail = |e: std::io::Error| format!("cannot write {}: {e}", dir.display());
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&dir).map_err(fail)?;
    let lock = dir.join("auth.json.lock");
    builder
        .recursive(false)
        .create(&lock)
        .map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => "the account is being updated; try again".to_string(),
            _ => fail(e),
        })?;
    let result = (|| {
        let old = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(fail(e)),
        };
        let text = with_entry(old.as_deref(), provider, key)?;
        write_replacing(&dir.join("auth.json.tmp"), &path, &text).map_err(fail)
    })();
    let _ = fs::remove_dir(&lock);
    if result.is_err() && !existed {
        let _ = fs::remove_dir_all(&dir);
    }
    result.map(|()| path)
}

/// Mode 0600 from the start, replaced in one step.
fn write_replacing(temporary: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let _ = fs::remove_file(temporary);
    let mut file = options.open(temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

/// `name: provider (kind), ...`
pub fn list() -> Result<Vec<String>, String> {
    let dir = accounts_dir()?;
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut lines: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| valid_name(name))
        .map(|name| {
            let text = fs::read_to_string(dir.join(&name).join("auth.json")).unwrap_or_default();
            format!("{name}: {}", report::summary(&text))
        })
        .collect();
    lines.sort();
    Ok(lines)
}

pub fn remove(name: &str) -> Result<(), String> {
    let dir = dir(name)?;
    fs::remove_dir_all(&dir).map_err(|e| format!("cannot remove {}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_escape_the_accounts_folder() {
        assert!(valid_name("work-1_a"));
        for bad in ["", ".", "..", "a/b", "../x", "a b", &"a".repeat(65)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn keys_that_the_agent_would_execute_are_refused() {
        assert!(valid_key("sk-ant-api03-abc"));
        for bad in ["", "!rm -rf", "$HOME", "a b", "é"] {
            assert!(!valid_key(bad), "{bad}");
        }
    }

    #[test]
    fn a_second_provider_joins_and_the_same_one_is_refused() {
        let first = with_entry(None, "anthropic", "k\"1").unwrap();
        let both = with_entry(Some(&first), "minimax", "m").unwrap();
        let value: serde_json::Value = serde_json::from_str(&both).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "anthropic": { "type": "api_key", "key": "k\"1" },
                "minimax": { "type": "api_key", "key": "m" }
            })
        );
        assert!(with_entry(Some(&both), "minimax", "x").is_err());
    }

    #[test]
    fn other_entries_are_kept_and_unknown_providers_refused() {
        let oauth = r#"{"openai-codex":{"type":"oauth","refresh":"r","access":"a","expires":1}}"#;
        let out = with_entry(Some(oauth), "groq", "g").unwrap();
        assert!(out.contains(r#""refresh":"r""#) && out.contains("groq"));
        let error = with_entry(None, "nope", "k").unwrap_err();
        assert!(error.contains("minimax"), "{error}");
        assert!(with_entry(Some("[]"), "groq", "g").is_err());
    }

    #[test]
    fn the_provider_defaults_to_anthropic() {
        assert_eq!(parse_provider(&[]), Some("anthropic"));
        assert_eq!(parse_provider(&["--provider", "minimax"]), Some("minimax"));
        assert_eq!(parse_provider(&["--provider"]), None);
        assert_eq!(parse_provider(&["x"]), None);
    }
}
