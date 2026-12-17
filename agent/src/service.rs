//! `alx` as a systemd user service: starts at boot, without a login, and comes back if it dies.
//!
//! A user service, not a system one, so updating the install never needs root.

use std::{env, fs, path::PathBuf, process::Command};

use crate::{store, update};

const UNIT: &str = "alx.service";

pub fn install() -> Result<(), String> {
    let root = update::installed_root().ok_or("install ALX with install.sh first")?;
    // Without a token the service would only fail and restart.
    store::load()?;
    let path = unit_path()?;
    let directory = path.parent().ok_or("the unit path has no directory")?;
    fs::create_dir_all(directory)
        .map_err(|e| format!("cannot create {}: {e}", directory.display()))?;
    // A service does not get the shell's PATH, and updates need to find node.
    let variables: Vec<(String, String)> = ["PATH", "ALX_HOME", "ALX_BIN_DIR"]
        .iter()
        .filter_map(|name| Some((name.to_string(), env::var(name).ok()?)))
        .collect();
    let text = unit(
        &root.join("current").join("alx").to_string_lossy(),
        &variables,
    );
    fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;

    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT])?;
    systemctl(&["restart", UNIT])?;
    println!("alx runs as a service; see it with: journalctl --user -u alx -f");

    // Lingering is what starts user services at boot and keeps them after logout.
    let lingering = Command::new("loginctl").arg("enable-linger").status();
    if !lingering.is_ok_and(|status| status.success()) {
        println!(
            "it will only run while you are logged in; fix: sudo loginctl enable-linger $USER"
        );
    }
    Ok(())
}

pub fn remove() -> Result<(), String> {
    let path = unit_path()?;
    systemctl(&["disable", "--now", UNIT])?;
    fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
    systemctl(&["daemon-reload"])?;
    println!("service removed; lingering is left as it was");
    Ok(())
}

fn systemctl(arguments: &[&str]) -> Result<(), String> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .status()
        .map_err(|e| format!("cannot run systemctl: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("systemctl --user {} failed", arguments.join(" ")))
    }
}

fn unit_path() -> Result<PathBuf, String> {
    let config = match env::var_os("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?).join(".config"),
    };
    Ok(config.join("systemd/user").join(UNIT))
}

fn unit(program: &str, variables: &[(String, String)]) -> String {
    let environment: String = variables
        .iter()
        .map(|(name, value)| format!("Environment={}\n", quoted(&format!("{name}={value}"))))
        .collect();
    format!(
        "[Unit]\nDescription=ALX\n# Never give up restarting: nobody is watching a server.\nStartLimitIntervalSec=0\n\n\
         [Service]\nExecStart={} run\n{environment}Restart=always\nRestartSec=10\n\n\
         [Install]\nWantedBy=default.target\n",
        quoted(program)
    )
}

/// systemd quoting; `%` starts a specifier there, so it is doubled.
fn quoted(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_runs_alx_and_survives_spaces_and_percents() {
        let text = unit("/home/a b/alx", &[("PATH".into(), "/x%y".into())]);

        assert!(text.contains("ExecStart=\"/home/a b/alx\" run\n"));
        assert!(text.contains("Environment=\"PATH=/x%%y\"\n"));
        assert!(text.contains("Restart=always\n"));
    }
}
