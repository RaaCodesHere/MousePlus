//! Configuration, application data paths, and confirmed cleanup operations.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Default threshold, in mebibytes, for large-file findings.
pub const DEFAULT_LARGE_FILE_THRESHOLD_MB: u64 = 500;

/// User settings loaded from `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Optional maximum directory depth for scans.
    pub max_depth: Option<usize>,
    /// Disable Windows uninstall registry inspection.
    pub no_registry: bool,
    /// Suppress CLI scan summaries.
    pub quiet: bool,
    /// Write diagnostic logs after scans.
    pub debug: bool,
    /// Minimum file size, in MB, for the Large Files category.
    pub large_file_threshold_mb: u64,
    /// Include read-only Windows uninstall registry inspection.
    pub include_registry: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_depth: None,
            no_registry: false,
            quiet: false,
            debug: false,
            large_file_threshold_mb: DEFAULT_LARGE_FILE_THRESHOLD_MB,
            include_registry: true,
        }
    }
}

/// Errors reading or writing configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The configuration file could not be read or written.
    #[error("configuration I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// The configuration file is not valid TOML.
    #[error("invalid configuration TOML: {0}")]
    Toml(#[from] toml::de::Error),
    /// Settings could not be serialized as TOML.
    #[error("could not serialize configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// Returns the per-user application data directory.
pub fn data_dir() -> PathBuf {
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("MousePlus");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".local/share/mouse-plus");
    }
    std::env::temp_dir().join("mouse-plus")
}

/// Returns the path to the user's `config.toml`.
pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}

/// Returns the per-user settings directory.
pub fn config_dir() -> PathBuf {
    if let Some(app_data) = std::env::var_os("APPDATA") {
        return PathBuf::from(app_data).join("MousePlus");
    }
    data_dir()
}

/// Returns the persistent action log path, outside the removable app-data folder.
pub fn action_log_path() -> PathBuf {
    data_dir()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("mouse-plus-actions.log")
}

/// Loads TOML settings, returning defaults only when the file is absent.
pub fn load_config(path: &Path) -> Result<Config, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(contents) => Ok(toml::from_str(&contents)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(ConfigError::Io(error)),
    }
}

/// Saves settings as a readable TOML file.
pub fn save_config(path: &Path, config: &Config) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, toml::to_string_pretty(config)?)?;
    Ok(())
}

/// Appends a timestamped record before or after a user-visible action.
pub fn log_action(action: &str, path: &Path, result: &str) -> std::io::Result<()> {
    use std::io::Write;

    let log_path = action_log_path();
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    writeln!(
        log,
        "{}\t{}\t{}\t{}",
        chrono_timestamp(),
        action,
        result,
        path.display()
    )
}

fn chrono_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs().to_string())
        .unwrap_or_else(|_| "unknown-time".to_string())
}

/// Removes only the named application log files and reports filesystem errors.
pub fn clean_logs() -> std::io::Result<Vec<PathBuf>> {
    let data_dir = data_dir();
    let mut removed = Vec::new();
    for name in ["mouse-plus.log", "mouse-plus-crash.log"] {
        let path = data_dir.join(name);
        match std::fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                log_action("clean-log", &path, "failed")?;
                return Err(error);
            }
        }
    }
    for path in &removed {
        log_action("clean-log", path, "removed")?;
    }
    Ok(removed)
}

/// Removes application data only when explicitly requested by the caller.
pub fn remove_user_data() -> std::io::Result<bool> {
    let mut directories = vec![config_dir(), data_dir()];
    directories.sort();
    directories.dedup();
    let mut existing = Vec::new();
    for path in directories {
        match std::fs::symlink_metadata(&path) {
            Ok(_) => existing.push(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    if existing.is_empty() {
        return Ok(false);
    }
    for path in existing {
        log_action("remove-user-data", &path, "confirmed")?;
        std::fs::remove_dir_all(&path)?;
    }
    Ok(true)
}

/// Outcome for one file considered by a cleanup preview.
#[derive(Debug, Clone)]
pub struct CleanAction {
    /// File selected for cleanup.
    pub path: PathBuf,
    /// Size observed before cleanup.
    pub size_bytes: u64,
    /// Whether this call actually removed the file.
    pub deleted: bool,
}

/// Errors while validating or performing cleanup.
#[derive(Debug, thiserror::Error)]
pub enum CleanError {
    /// A selected path is outside the root, protected, or not a regular file.
    #[error("refusing unsafe cleanup path {0}")]
    UnsafePath(PathBuf),
    /// Filesystem operation failed.
    #[error("cleanup failed for {path}: {source}")]
    Io {
        /// Affected path.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Previews or deletes only selected regular files contained by `root`.
///
/// The caller must display the preview and obtain confirmation before setting
/// `perform` to true.
pub fn clean_selected(
    root: &Path,
    selected: &[PathBuf],
    perform: bool,
) -> Result<Vec<CleanAction>, CleanError> {
    let canonical_root = root.canonicalize().map_err(|source| CleanError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if is_protected_path(&canonical_root) {
        return Err(CleanError::UnsafePath(canonical_root));
    }

    let mut actions = Vec::with_capacity(selected.len());
    for selected_path in selected {
        let candidate = if selected_path.is_absolute() {
            selected_path.clone()
        } else {
            canonical_root.join(selected_path)
        };
        let metadata = std::fs::symlink_metadata(&candidate).map_err(|source| CleanError::Io {
            path: candidate.clone(),
            source,
        })?;
        if !metadata.file_type().is_file() {
            return Err(CleanError::UnsafePath(candidate));
        }
        let canonical_path = candidate.canonicalize().map_err(|source| CleanError::Io {
            path: candidate.clone(),
            source,
        })?;
        if !path_starts_with(&canonical_path, &canonical_root) || is_protected_path(&canonical_path)
        {
            return Err(CleanError::UnsafePath(candidate));
        }

        log_action(
            if perform {
                "clean-requested"
            } else {
                "clean-preview"
            },
            &canonical_path,
            "selected",
        )
        .map_err(|source| CleanError::Io {
            path: action_log_path(),
            source,
        })?;

        if perform {
            std::fs::remove_file(&candidate).map_err(|source| CleanError::Io {
                path: candidate.clone(),
                source,
            })?;
            log_action("clean-file", &canonical_path, "deleted").map_err(|source| {
                CleanError::Io {
                    path: action_log_path(),
                    source,
                }
            })?;
        }
        actions.push(CleanAction {
            path: candidate,
            size_bytes: metadata.len(),
            deleted: perform,
        });
    }
    Ok(actions)
}

fn is_protected_path(path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    #[cfg(windows)]
    {
        let protected = [
            std::env::var_os("WINDIR").map(PathBuf::from),
            std::env::var_os("ProgramFiles").map(PathBuf::from),
            std::env::var_os("ProgramFiles(x86)").map(PathBuf::from),
            std::env::var_os("ProgramData").map(PathBuf::from),
        ];
        protected
            .into_iter()
            .flatten()
            .filter_map(|path| path.canonicalize().ok())
            .any(|protected| windows_path_starts_with(path, &protected))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn path_starts_with(path: &Path, base: &Path) -> bool {
    windows_path_starts_with(path, base)
}

#[cfg(not(windows))]
fn path_starts_with(path: &Path, base: &Path) -> bool {
    path.starts_with(base)
}

#[cfg(windows)]
fn windows_path_starts_with(path: &Path, base: &Path) -> bool {
    let mut path_components = path.components();
    base.components().all(|base_component| {
        path_components.next().is_some_and(|path_component| {
            path_component
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&base_component.as_os_str().to_string_lossy())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn protected_path_comparison_ignores_case() {
        assert!(windows_path_starts_with(
            Path::new(r"c:\windows\system32\drivers"),
            Path::new(r"C:\Windows")
        ));
        assert!(!windows_path_starts_with(
            Path::new(r"C:\Windows.old\file"),
            Path::new(r"C:\Windows")
        ));
    }

    #[cfg(windows)]
    #[test]
    fn cleanup_refuses_protected_system_roots() {
        for variable in ["WINDIR", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
            if let Some(root) = std::env::var_os(variable).map(PathBuf::from) {
                if root.is_dir() {
                    assert!(
                        matches!(
                            clean_selected(&root, &[], false),
                            Err(CleanError::UnsafePath(_))
                        ),
                        "cleanup should reject {}",
                        root.display()
                    );
                }
            }
        }
    }
}
