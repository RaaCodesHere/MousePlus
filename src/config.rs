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
/// `perform` to true. Read-only attributes do not block an explicitly
/// confirmed removal; filesystem errors are returned if the OS denies it.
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
        let metadata = match std::fs::symlink_metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(CleanError::Io {
                    path: candidate.clone(),
                    source,
                });
            }
        };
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

    #[test]
    fn cleanup_rejects_files_outside_scan_root() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside.txt");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&outside, b"keep").unwrap();

        assert!(matches!(
            clean_selected(&root, std::slice::from_ref(&outside), true),
            Err(CleanError::UnsafePath(_))
        ));
        assert!(outside.is_file());
    }

    #[test]
    fn cleanup_rejects_parent_directory_traversal() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside.txt");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&outside, b"keep").unwrap();
        let traversal = PathBuf::from("..").join("outside.txt");

        assert!(matches!(
            clean_selected(&root, &[traversal], true),
            Err(CleanError::UnsafePath(_))
        ));
        assert!(outside.is_file());
    }

    #[test]
    fn cleanup_rejects_symlink_to_outside_root_without_removing_target() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside.txt");
        let link = root.join("outside-link.txt");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&outside, b"keep").unwrap();

        #[cfg(windows)]
        let link_result = std::os::windows::fs::symlink_file(&outside, &link);
        #[cfg(unix)]
        let link_result = std::os::unix::fs::symlink(&outside, &link);
        #[cfg(not(any(windows, unix)))]
        let link_result: std::io::Result<()> = Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "file symlinks are unsupported on this platform",
        ));

        if let Err(error) = link_result {
            if matches!(
                error.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
            ) || error.raw_os_error() == Some(1314)
            {
                eprintln!("skipping symlink cleanup test: {error}");
                return;
            }
            panic!("could not create test symlink: {error}");
        }

        assert!(matches!(
            clean_selected(&root, &[PathBuf::from("outside-link.txt")], true),
            Err(CleanError::UnsafePath(_))
        ));
        assert!(outside.is_file());
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    }

    #[cfg(windows)]
    #[test]
    fn cleanup_rejects_junction_to_outside_root_without_removing_target() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let target_file = outside.join("keep.txt");
        std::fs::write(&target_file, b"keep").unwrap();
        let link = root.join("outside-junction");
        junction::create(&outside, &link).unwrap();

        assert!(matches!(
            clean_selected(&root, &[PathBuf::from("outside-junction")], true),
            Err(CleanError::UnsafePath(_))
        ));
        assert!(target_file.is_file());
        assert!(link.exists());
    }

    #[test]
    fn cleanup_skips_missing_files_and_continues_batch() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let existing = root.join("existing.txt");
        std::fs::write(&existing, b"remove").unwrap();
        let missing = PathBuf::from("missing.txt");

        let actions =
            clean_selected(&root, &[missing, PathBuf::from("existing.txt")], true).unwrap();

        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].path.file_name(),
            Some(std::ffi::OsStr::new("existing.txt"))
        );
        assert!(actions[0].deleted);
        assert!(!existing.exists());
    }

    #[cfg(windows)]
    // This project is Windows-only; clearing readonly is appropriate for test cleanup.
    #[allow(clippy::permissions_set_readonly_false)]
    #[test]
    fn cleanup_attempts_confirmed_removal_of_read_only_file() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let file = root.join("readonly.txt");
        std::fs::write(&file, b"keep").unwrap();
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).unwrap();

        match clean_selected(&root, &[PathBuf::from("readonly.txt")], true) {
            Ok(actions) => {
                assert_eq!(actions.len(), 1);
                assert!(actions[0].deleted);
                assert!(!file.exists());
            }
            Err(CleanError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                assert!(file.is_file());
                let mut permissions = std::fs::metadata(&file).unwrap().permissions();
                permissions.set_readonly(false);
                std::fs::set_permissions(&file, permissions).unwrap();
            }
            other => panic!("expected removal or a permission error, got {other:?}"),
        }
    }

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
