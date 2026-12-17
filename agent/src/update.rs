//! Updating: the installer downloads and switches versions; a running `alx` restarts into the new one.

use std::{
    env, fs,
    io::{self, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

// The installer is the updater, so there is one place that downloads, checks and switches versions.
const INSTALLER: &str = include_str!("../../install.sh");
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// GitHub allows 60 anonymous requests an hour per address, shared by every PC at home.
const INTERVAL: Duration = Duration::from_secs(60 * 60);

/// `alx update`.
pub fn update() -> Result<(), String> {
    let status = spawn(installed_root().as_deref(), Stdio::inherit())
        .and_then(|mut installer| installer.wait())
        .map_err(|e| format!("cannot run the installer: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("update failed, the installed version is unchanged".into())
    }
}

/// Automatic updates for a long running `alx`. Does nothing for a build that was not installed.
pub struct Updater {
    root: Option<PathBuf>,
    installer: Option<Child>,
    checked: Option<Instant>,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            root: installed_root(),
            installer: None,
            checked: None,
        }
    }

    /// Call often; never blocks. Does not return if it restarts into a new version.
    pub fn poll(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if let Some(installer) = &mut self.installer {
            match installer.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    if !status.success() {
                        println!("update check failed; trying again in an hour");
                    }
                    self.installer = None;
                    restart_if_replaced(&root);
                }
                Err(e) => {
                    println!("update check lost: {e}");
                    self.installer = None;
                }
            }
        } else if due(self.checked.map(|at| at.elapsed())) {
            self.checked = Some(Instant::now());
            match spawn(Some(&root), Stdio::null()) {
                Ok(installer) => self.installer = Some(installer),
                Err(e) => println!("cannot check for updates: {e}"),
            }
        }
    }

    /// Whether a newer release can reach this process by itself.
    pub fn is_active(&self) -> bool {
        self.root.is_some()
    }

    /// Checks now and waits, for when this version can no longer talk to the Central.
    pub fn check_now(&mut self) {
        self.checked = None;
        self.poll();
        if let (Some(mut installer), Some(root)) = (self.installer.take(), &self.root) {
            let _ = installer.wait();
            restart_if_replaced(root);
        }
    }
}

fn spawn(root: Option<&Path>, stdout: Stdio) -> io::Result<Child> {
    let mut shell = Command::new("sh");
    shell.arg("-s").stdin(Stdio::piped()).stdout(stdout);
    if let Some(root) = root {
        shell.env("ALX_APP_DIR", root);
    }
    let mut child = shell.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(INSTALLER.as_bytes())?;
    }
    Ok(child)
}

/// The install directory, if this binary is `<root>/<version>/alx` as the installer lays it out.
pub fn installed_root() -> Option<PathBuf> {
    let binary = env::current_exe().ok()?;
    let version = binary.parent()?;
    let root = version.parent()?;
    let installed = version.file_name()? == VERSION && root.join("current").is_symlink();
    installed.then(|| root.to_path_buf())
}

/// Replaces this process with the current version, if that is no longer the one running.
fn restart_if_replaced(root: &Path) {
    let current = fs::read_link(root.join("current")).ok();
    let Some(current) = current.as_deref().and_then(Path::to_str) else {
        return;
    };
    if replaced(current) {
        println!("updated from {VERSION} to {current}; restarting");
        // Returns only if it could not start: keep running the old version then.
        let error = Command::new(root.join("current").join("alx"))
            .args(env::args_os().skip(1))
            .exec();
        println!("cannot restart: {error}");
    }
}

fn replaced(current: &str) -> bool {
    current != VERSION
}

fn due(since_last_check: Option<Duration>) -> bool {
    since_last_check.is_none_or(|elapsed| elapsed >= INTERVAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_at_start_and_then_every_interval() {
        assert!(due(None));
        assert!(!due(Some(INTERVAL - Duration::from_secs(1))));
        assert!(due(Some(INTERVAL)));
    }

    #[test]
    fn restarts_only_when_current_names_another_version() {
        assert!(!replaced(VERSION));
        assert!(replaced("99.0.0"));
    }

    #[test]
    fn a_build_that_was_not_installed_never_updates() {
        assert!(installed_root().is_none());
    }
}
