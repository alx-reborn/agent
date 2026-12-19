//! Runs one agent process with one account and waits for it.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{account, providers, report};

/// `alx agent run <account> [-- <agent arguments>]`: the account and the arguments.
pub fn parse<'a>(words: &[&'a str]) -> Option<(&'a str, Vec<&'a str>)> {
    match words {
        [account] => Some((account, vec![])),
        [account, "--", rest @ ..] => Some((account, rest.to_vec())),
        _ => None,
    }
}

/// `ALX_AGENT_BIN`, else `alxa` next to this program.
pub fn binary(configured: Option<OsString>, own_path: &Path) -> PathBuf {
    match configured.filter(|b| !b.is_empty()) {
        Some(bin) => bin.into(),
        None => own_path.with_file_name("alxa"),
    }
}

/// The agent keeps its credentials in `auth.json` of its agent folder and has no
/// separate setting for it, so its agent folder is the account folder. The key
/// variables of every provider are removed so only the account is used. Nothing else is added.
pub fn command(bin: &Path, account_dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(bin);
    // Both names: `ALXA_*` wins over `PI_*`, so a value the user has set cannot replace it.
    command
        .env("PI_CODING_AGENT_DIR", account_dir)
        .env("ALXA_CODING_AGENT_DIR", account_dir)
        .args(args);
    for variable in providers::key_variables() {
        command.env_remove(variable);
    }
    command
}

fn start(dir: &Path, args: &[&str]) -> Result<ExitStatus, String> {
    let own = env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let bin = binary(env::var_os("ALX_AGENT_BIN"), &own);
    command(&bin, dir, args)
        .status()
        .map_err(|e| format!("cannot start {}: {e}", bin.display()))
}

fn exit_code(status: ExitStatus) -> ExitCode {
    match status.code() {
        Some(code) => ExitCode::from(code as u8),
        None => ExitCode::FAILURE, // ended by a signal
    }
}

pub fn run(name: &str, args: &[&str]) -> Result<ExitCode, String> {
    start(&account::dir(name)?, args).map(exit_code)
}

/// The agent has no login command, only `/login` in its interactive screen, so start
/// it and report what is in the account afterwards.
pub fn login(name: &str) -> Result<ExitCode, String> {
    let (dir, created) = account::ensure(name)?;
    let before = account::read(&dir);
    println!("Type /login in the agent and choose the provider.");
    let status = start(&dir, &[])?;
    let after = account::read(&dir);
    let changes = report::changes(&before, &after);
    if changes.is_empty() {
        println!("nothing new was saved");
        if created && report::entries(&after).is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    changes.iter().for_each(|line| println!("{line}"));
    println!("{name}: {}", report::summary(&after));
    Ok(exit_code(status))
}

/// One line per provider of the account: ok, expired or missing. The agent's own
/// `auth check` says whether a credential is there; no credential is printed.
pub fn check(name: &str) -> Result<(), String> {
    let dir = account::dir(name)?;
    let own = env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let bin = binary(env::var_os("ALX_AGENT_BIN"), &own);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    for (id, entry) in report::entries(&account::read(&dir)) {
        let args = ["auth", "check", "--provider", &id, "--no-refresh", "--json"];
        let output = command(&bin, &dir, &args)
            .output()
            .map_err(|e| format!("cannot start {}: {e}", bin.display()))?;
        let text = String::from_utf8_lossy(&output.stdout);
        println!("{id}: {}", report::verdict(&text, &entry, now));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_account_and_what_follows_the_double_dash() {
        assert_eq!(parse(&["a"]), Some(("a", vec![])));
        assert_eq!(
            parse(&["a", "--", "-p", "hi"]),
            Some(("a", vec!["-p", "hi"]))
        );
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&["a", "-p"]), None);
    }

    #[test]
    fn binary_is_the_variable_or_alxa_next_to_alx() {
        let own = Path::new("/opt/alx/alx");
        assert_eq!(binary(Some("/x/agent".into()), own), Path::new("/x/agent"));
        assert_eq!(binary(Some("".into()), own), Path::new("/opt/alx/alxa"));
        assert_eq!(binary(None, own), Path::new("/opt/alx/alxa"));
    }

    #[test]
    fn the_agent_gets_the_account_folder_and_no_key_variables() {
        let c = command(Path::new("alxa"), Path::new("/a/work"), &["-p"]);
        let envs: Vec<_> = c.get_envs().collect();
        assert!(envs.contains(&(
            "PI_CODING_AGENT_DIR".as_ref(),
            Some(Path::new("/a/work").as_os_str())
        )));
        assert!(envs.contains(&(
            "ALXA_CODING_AGENT_DIR".as_ref(),
            Some(Path::new("/a/work").as_os_str())
        )));
        for variable in ["ANTHROPIC_API_KEY", "MINIMAX_API_KEY", "OPENAI_API_KEY"] {
            assert!(envs.contains(&(variable.as_ref(), None)), "{variable}");
        }
    }
}
