//! `piConfig` rebranding. Upstream reads `name` and `configDir` from `package.json`;
//! a Rust fork sets `PI_CONFIG_NAME` and `PI_CONFIG_DIR` when it builds the binary.

use std::path::{Path, PathBuf};

/// The CLI name, `alxa` unless the build sets `PI_CONFIG_NAME`.
pub const APP_NAME: &str = match option_env!("PI_CONFIG_NAME") {
    Some(name) => name,
    None => "alxa",
};

/// The project and home configuration directory name, `.alx` unless the build sets `PI_CONFIG_DIR`.
pub const CONFIG_DIR_NAME: &str = match option_env!("PI_CONFIG_DIR") {
    Some(dir) => dir,
    None => ".alx",
};

/// `PI_CODING_AGENT_DIR`. ALX keeps the `PI_` prefix like every other environment variable
/// (`PI_OFFLINE`, ...), so the name does not follow [`APP_NAME`].
pub fn agent_dir_env_var() -> String {
    "PI_CODING_AGENT_DIR".to_string()
}

/// `PI_CODING_AGENT_SESSION_DIR`.
pub fn session_dir_env_var() -> String {
    "PI_CODING_AGENT_SESSION_DIR".to_string()
}

/// `<home>/<configDir>/agent`, the agent directory when the environment does not override it.
pub fn default_agent_dir(home: &Path) -> PathBuf {
    home.join(CONFIG_DIR_NAME).join("agent")
}

/// `<cwd>/<configDir>`, the project configuration directory.
pub fn project_config_dir(cwd: &Path) -> PathBuf {
    cwd.join(CONFIG_DIR_NAME)
}

/// `<cwd>/<configDir>/<entry>`. In a linked git worktree without that entry, the main checkout's
/// copy when it exists, so untracked project settings apply in every worktree of a repository.
pub fn project_config_path(cwd: &Path, entry: impl AsRef<Path>) -> PathBuf {
    let entry = Path::new(CONFIG_DIR_NAME).join(entry);
    let local = cwd.join(&entry);
    if local.exists() {
        return local;
    }
    super::context::main_checkout_dir(cwd).map(|main| main.join(&entry)).filter(|path| path.exists()).unwrap_or(local)
}

/// The directory of the project `settings.json` that applies: relative entries, overrides, and
/// project package installs resolve from it.
pub fn project_settings_dir(cwd: &Path) -> PathBuf {
    let settings = project_config_path(cwd, "settings.json");
    settings.parent().map_or_else(|| project_config_dir(cwd), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_brand_is_alx() {
        if option_env!("PI_CONFIG_NAME").is_none() {
            assert_eq!(APP_NAME, "alxa");
        }
        if option_env!("PI_CONFIG_DIR").is_none() {
            assert_eq!(default_agent_dir(Path::new("/home/u")), Path::new("/home/u/.alx/agent"));
        }
    }
}
