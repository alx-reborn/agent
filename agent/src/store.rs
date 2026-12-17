//! `node.json`: the Central's url and this node's token. Disk only.

use std::{env, fs, io::Write, path::PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct Node {
    pub url: String,
    pub token: String,
}

pub fn home() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("ALX_HOME").filter(|d| !d.is_empty()) {
        return Ok(dir.into());
    }
    let user = env::var_os("HOME").ok_or("neither ALX_HOME nor HOME is set")?;
    Ok(PathBuf::from(user).join(".alx"))
}

/// Writes the file readable by its owner only, replacing it in one step.
pub fn save(node: &Node) -> Result<PathBuf, String> {
    let dir = home()?;
    let path = dir.join("node.json");
    let temporary = dir.join("node.json.tmp");
    let write = || -> std::io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            builder.mode(0o700);
            options.mode(0o600);
        }
        builder.recursive(true).create(&dir)?;
        let _ = fs::remove_file(&temporary);
        let mut file = options.open(&temporary)?;
        file.write_all(&serde_json::to_vec(node)?)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    };
    write().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

pub fn load() -> Result<Node, String> {
    let path = home()?.join("node.json");
    let text = fs::read(&path).map_err(|e| {
        format!(
            "cannot read {}: {e}; run `alx login <central-url>` first",
            path.display()
        )
    })?;
    // The parser's message is left out: it can quote the content, token included.
    serde_json::from_slice(&text).map_err(|_| format!("{} is not valid", path.display()))
}
