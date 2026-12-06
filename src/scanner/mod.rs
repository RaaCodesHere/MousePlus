//! Cancellable filesystem traversal and parallel file categorization.

use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::config::{Config, DEFAULT_LARGE_FILE_THRESHOLD_MB};
use crate::models::{Finding, FindingKind, ScanCategory, ScanReport, ScannedFile};

/// Options controlling a filesystem scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanOptions {
    /// Optional maximum depth from the root directory.
    pub max_depth: Option<usize>,
    /// Minimum byte size for the Large Files category.
    pub large_file_threshold_bytes: u64,
    /// Calculate hashes for same-size files to identify duplicates.
    pub detect_duplicates: bool,
}

impl ScanOptions {
    /// Builds scan options from settings and the effective directory depth.
    pub fn from_config(config: &Config, max_depth: Option<usize>) -> Self {
        Self {
            max_depth,
            large_file_threshold_bytes: config.large_file_threshold_mb * 1024 * 1024,
            detect_duplicates: true,
        }
    }
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_depth: None,
            large_file_threshold_bytes: DEFAULT_LARGE_FILE_THRESHOLD_MB * 1024 * 1024,
            detect_duplicates: true,
        }
    }
}

/// Errors validating a requested scan root.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// The requested root is not an existing directory.
    #[error("scan root is not an accessible directory: {0}")]
    InvalidRoot(PathBuf),
    /// The requested root could not be made absolute.
    #[error("could not resolve scan root {path}: {source}")]
    PathResolution {
        /// Requested scan root.
        path: PathBuf,
        /// Underlying path resolution error.
        #[source]
        source: io::Error,
    },
    /// Parallel traversal could not deliver its results.
    #[error("parallel traversal could not collect all directory results")]
    TraversalCommunication,
}

#[derive(Default)]
struct DirectoryResult {
    folders_scanned: u64,
    files_scanned: u64,
    symlinks_scanned: u64,
    files: Vec<(PathBuf, u64)>,
    findings: Vec<Finding>,
}

/// Scans a directory using default categorization options.
pub fn scan_directory(
    root: &Path,
    max_depth: Option<usize>,
    report: &mut ScanReport,
) -> Result<bool, ScanError> {
    let options = ScanOptions {
        max_depth,
        ..ScanOptions::default()
    };
    let cancellation = AtomicBool::new(false);
    scan_directory_with_options(root, &options, &cancellation, |_, _| {}, report)
}

/// Scans in parallel, reporting progress and periodically checking cancellation.
///
/// Returns `true` if the caller cancelled the scan. Progress callbacks may run
/// concurrently on Rayon workers and should be thread-safe and inexpensive.
pub fn scan_directory_with_options<F>(
    root: &Path,
    options: &ScanOptions,
    cancellation: &AtomicBool,
    progress: F,
    report: &mut ScanReport,
) -> Result<bool, ScanError>
where
    F: Fn(usize, usize) + Sync,
{
    let scan_root = scan_root_path(root).map_err(|source| ScanError::PathResolution {
        path: root.to_path_buf(),
        source,
    })?;
    if !scan_root.is_dir() {
        return Err(ScanError::InvalidRoot(root.to_path_buf()));
    }

    let (sender, receiver) = mpsc::channel();
    let communication_failed = AtomicBool::new(false);
    rayon::scope(|scope| {
        walk_directory(
            scope,
            scan_root,
            0,
            options.max_depth,
            cancellation,
            sender.clone(),
            &communication_failed,
        );
    });
    drop(sender);
    if communication_failed.load(Ordering::Relaxed) {
        return Err(ScanError::TraversalCommunication);
    }

    let mut files = Vec::new();
    for mut result in receiver {
        report.counts.folders_scanned += result.folders_scanned;
        report.counts.files_scanned += result.files_scanned;
        report.counts.symlinks_scanned += result.symlinks_scanned;
        files.append(&mut result.files);
        for finding in result.findings {
            report.add_finding(finding);
        }
    }
    if cancellation.load(Ordering::Relaxed) {
        report.cancelled = true;
    }

    let mut size_counts = HashMap::new();
    for (_, size) in &files {
        *size_counts.entry(*size).or_insert(0usize) += 1;
    }

    fn walk_directory<'scope>(
        scope: &rayon::Scope<'scope>,
        directory: PathBuf,
        depth: usize,
        max_depth: Option<usize>,
        cancellation: &'scope AtomicBool,
        sender: mpsc::Sender<DirectoryResult>,
        communication_failed: &'scope AtomicBool,
    ) {
        if cancellation.load(Ordering::Relaxed) || (depth == 0 && max_depth == Some(0)) {
            return;
        }

        let mut result = DirectoryResult::default();
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                result.findings.push(io_finding(&directory, error));
                send_directory_result(&sender, result, communication_failed);
                return;
            }
        };
        let mut child_directories = Vec::new();
        for entry in entries {
            if cancellation.load(Ordering::Relaxed) {
                break;
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    result.findings.push(io_finding(&directory, error));
                    continue;
                }
            };
            let path = entry.path();
            let metadata = match std::fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    result.findings.push(io_finding(&path, error));
                    continue;
                }
            };

            if metadata.file_type().is_symlink() {
                result.symlinks_scanned += 1;
                if let Err(error) = std::fs::metadata(&path) {
                    if error.kind() == ErrorKind::NotFound {
                        result.findings.push(Finding::new(
                            FindingKind::BrokenSymlink,
                            display_path(&path).display().to_string(),
                            "The symbolic link exists, but its target cannot be found.",
                        ));
                    } else {
                        result.findings.push(io_finding(&path, error));
                    }
                }
            } else if is_reparse_point(&metadata) {
                result.symlinks_scanned += 1;
            } else if metadata.is_dir() {
                result.folders_scanned += 1;
                if max_depth.is_none_or(|limit| depth + 1 < limit) {
                    child_directories.push(path);
                }
            } else if metadata.is_file() {
                result.files_scanned += 1;
                result.files.push((path, metadata.len()));
            }
        }

        if !send_directory_result(&sender, result, communication_failed) {
            return;
        }
        for child in child_directories {
            let sender = sender.clone();
            scope.spawn(move |scope| {
                walk_directory(
                    scope,
                    child,
                    depth + 1,
                    max_depth,
                    cancellation,
                    sender,
                    communication_failed,
                )
            });
        }
    }

    fn send_directory_result(
        sender: &mpsc::Sender<DirectoryResult>,
        result: DirectoryResult,
        communication_failed: &AtomicBool,
    ) -> bool {
        if sender.send(result).is_err() {
            communication_failed.store(true, Ordering::Relaxed);
            false
        } else {
            true
        }
    }
    let total = files.len();
    let completed = AtomicUsize::new(0);
    let mut scanned: Vec<(PathBuf, u64, Option<String>, Option<io::Error>)> = files
        .par_iter()
        .map(|(path, size)| {
            let result = if cancellation.load(Ordering::Relaxed) {
                Err(io::Error::new(ErrorKind::Interrupted, "scan cancelled"))
            } else {
                read_probe(path).and_then(|()| {
                    if options.detect_duplicates && size_counts.get(size).copied().unwrap_or(0) > 1
                    {
                        hash_file(path, cancellation).map(Some)
                    } else {
                        Ok(None)
                    }
                })
            };
            let current = completed.fetch_add(1, Ordering::Relaxed) + 1;
            progress(current, total);
            match result {
                Ok(hash) => (path.clone(), *size, hash, None),
                Err(error) if error.kind() == ErrorKind::Interrupted => {
                    (path.clone(), *size, None, None)
                }
                Err(error) => (path.clone(), *size, None, Some(error)),
            }
        })
        .collect();

    let mut hashes = HashMap::new();
    for (_, _, hash, _) in &scanned {
        if let Some(hash) = hash {
            *hashes.entry(hash.clone()).or_insert(0usize) += 1;
        }
    }
    scanned.sort_by(|left, right| left.0.cmp(&right.0));

    for (path, size, hash, error) in scanned {
        if cancellation.load(Ordering::Relaxed) {
            report.cancelled = true;
        }
        if let Some(error) = error {
            report.add_finding(io_finding(&path, error));
            continue;
        }
        if cancellation.load(Ordering::Relaxed) && hash.is_none() {
            continue;
        }

        let mut categories = Vec::new();
        if size >= options.large_file_threshold_bytes {
            categories.push(ScanCategory::LargeFile);
        }
        if is_temporary_file(&path) {
            categories.push(ScanCategory::JunkTemp);
        }
        if hash
            .as_ref()
            .and_then(|value| hashes.get(value))
            .copied()
            .unwrap_or(0)
            > 1
        {
            categories.push(ScanCategory::Duplicate);
        }
        if !categories.is_empty() {
            report.files.push(ScannedFile {
                path: display_path(&path),
                size_bytes: size,
                categories,
                content_hash: hash,
            });
        }
    }

    report.cancelled |= cancellation.load(Ordering::Relaxed);
    Ok(report.cancelled)
}

fn read_probe(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let mut byte = [0_u8; 1];
    let _ = file.read(&mut byte)?;
    Ok(())
}

#[cfg(windows)]
fn scan_root_path(path: &Path) -> io::Result<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::Component;

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }

    let encoded = normalized.as_os_str().encode_wide().collect::<Vec<_>>();
    let extended_prefix = r"\\?\".encode_utf16().collect::<Vec<_>>();
    let device_prefix = r"\\.\".encode_utf16().collect::<Vec<_>>();
    if encoded.starts_with(&extended_prefix) || encoded.starts_with(&device_prefix) {
        return Ok(normalized);
    }

    let unc_prefix = r"\\".encode_utf16().collect::<Vec<_>>();
    let (mut output, suffix) = if encoded.starts_with(&unc_prefix) {
        (
            r"\\?\UNC\".encode_utf16().collect::<Vec<_>>(),
            &encoded[2..],
        )
    } else {
        (extended_prefix, encoded.as_slice())
    };
    output.extend_from_slice(suffix);
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&output)))
}

#[cfg(windows)]
fn display_path(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    let encoded = path.as_os_str().encode_wide().collect::<Vec<_>>();
    let verbatim_unc = r"\\?\UNC\".encode_utf16().collect::<Vec<_>>();
    let verbatim = r"\\?\".encode_utf16().collect::<Vec<_>>();
    if encoded.starts_with(&verbatim_unc) {
        let mut output = r"\\".encode_utf16().collect::<Vec<_>>();
        output.extend_from_slice(&encoded[verbatim_unc.len()..]);
        PathBuf::from(std::ffi::OsString::from_wide(&output))
    } else if encoded.starts_with(&verbatim) {
        PathBuf::from(std::ffi::OsString::from_wide(&encoded[verbatim.len()..]))
    } else {
        path.to_path_buf()
    }
}

#[cfg(not(windows))]
fn scan_root_path(path: &Path) -> io::Result<PathBuf> {
    Ok(path.to_path_buf())
}

#[cfg(not(windows))]
fn display_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

fn hash_file(path: &Path, cancellation: &AtomicBool) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        if cancellation.load(Ordering::Relaxed) {
            return Err(io::Error::new(ErrorKind::Interrupted, "scan cancelled"));
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn is_temporary_file(path: &Path) -> bool {
    let extension_is_temporary = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "tmp" | "temp" | "bak" | "old" | "cache" | "log"
            )
        })
        .unwrap_or(false);
    extension_is_temporary
        || path.components().any(|component| {
            component
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case("temp")
                || component
                    .as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("tmp")
        })
}

fn io_finding(path: &Path, error: io::Error) -> Finding {
    Finding::new(
        io_error_kind(Some(&error)),
        display_path(path).display().to_string(),
        error.to_string(),
    )
}

fn io_error_kind(error: Option<&io::Error>) -> FindingKind {
    match error.map(|source| source.kind()) {
        Some(ErrorKind::PermissionDenied) => FindingKind::PermissionDenied,
        Some(ErrorKind::NotFound) => FindingKind::NotFound,
        _ => FindingKind::OtherIoError,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_and_gui_config_mapping_produces_the_same_scan_options() {
        let config = Config {
            max_depth: Some(4),
            large_file_threshold_mb: 12,
            ..Config::default()
        };

        let cli_options = ScanOptions::from_config(&config, config.max_depth);
        let gui_options = ScanOptions::from_config(&config, config.max_depth);

        assert_eq!(cli_options, gui_options);
        assert_eq!(cli_options.max_depth, Some(4));
        assert_eq!(cli_options.large_file_threshold_bytes, 12 * 1024 * 1024);
        assert_eq!(gui_options.large_file_threshold_bytes, 12 * 1024 * 1024);
        assert!(cli_options.detect_duplicates);
    }

    #[test]
    fn scans_large_temp_and_duplicate_files() {
        let directory = tempfile::tempdir().unwrap();
        let one = directory.path().join("one.bin");
        let two = directory.path().join("two.bin");
        let temporary = directory.path().join("temp").join("cache.tmp");
        std::fs::create_dir_all(temporary.parent().unwrap()).unwrap();
        std::fs::write(&one, b"same content").unwrap();
        std::fs::write(&two, b"same content").unwrap();
        std::fs::write(&temporary, b"temp").unwrap();

        let options = ScanOptions {
            large_file_threshold_bytes: 4,
            ..ScanOptions::default()
        };
        let mut report = ScanReport::new(directory.path().to_path_buf());
        let cancelled = scan_directory_with_options(
            directory.path(),
            &options,
            &AtomicBool::new(false),
            |_, _| {},
            &mut report,
        )
        .unwrap();

        assert!(!cancelled);
        assert!(report.files.iter().any(|file| {
            file.path == one
                && file.categories.contains(&ScanCategory::Duplicate)
                && file.categories.contains(&ScanCategory::LargeFile)
        }));
        assert!(report.files.iter().any(
            |file| file.path == temporary && file.categories.contains(&ScanCategory::JunkTemp)
        ));
    }

    #[test]
    fn cancellation_stops_walking() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("file"), b"x").unwrap();
        let cancellation = AtomicBool::new(true);
        let mut report = ScanReport::new(directory.path().to_path_buf());
        assert!(scan_directory_with_options(
            directory.path(),
            &ScanOptions::default(),
            &cancellation,
            |_, _| {},
            &mut report,
        )
        .unwrap());
        assert!(report.cancelled);
    }

    #[test]
    fn compatibility_wrapper_returns_scan_errors() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("not-a-directory");
        std::fs::write(&file, b"file").unwrap();
        let mut report = ScanReport::new(file.clone());

        assert!(matches!(
            scan_directory(&file, None, &mut report),
            Err(ScanError::InvalidRoot(_))
        ));
    }

    #[test]
    fn maximum_depth_limits_parallel_child_directory_visits() {
        let directory = tempfile::tempdir().unwrap();
        let child = directory.path().join("child");
        std::fs::create_dir(&child).unwrap();
        std::fs::write(child.join("nested.bin"), b"content").unwrap();

        let mut shallow = ScanReport::new(directory.path().to_path_buf());
        scan_directory_with_options(
            directory.path(),
            &ScanOptions {
                max_depth: Some(1),
                ..ScanOptions::default()
            },
            &AtomicBool::new(false),
            |_, _| {},
            &mut shallow,
        )
        .unwrap();
        assert_eq!(shallow.counts.files_scanned, 0);

        let mut deep = ScanReport::new(directory.path().to_path_buf());
        scan_directory_with_options(
            directory.path(),
            &ScanOptions {
                max_depth: Some(2),
                ..ScanOptions::default()
            },
            &AtomicBool::new(false),
            |_, _| {},
            &mut deep,
        )
        .unwrap();
        assert_eq!(deep.counts.files_scanned, 1);
    }

    #[test]
    fn symlinks_are_not_followed() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let directory = tempfile::tempdir().unwrap();
            let nested = tempfile::tempdir().unwrap();
            std::fs::write(nested.path().join("outside"), b"x").unwrap();
            symlink(nested.path(), directory.path().join("link")).unwrap();
            let mut report = ScanReport::new(directory.path().to_path_buf());
            scan_directory(directory.path(), None, &mut report).unwrap();
            assert_eq!(report.counts.files_scanned, 0);
            assert_eq!(report.counts.symlinks_scanned, 1);
        }
    }

    #[cfg(windows)]
    #[test]
    fn scans_extended_long_paths() {
        use std::os::windows::ffi::OsStrExt;

        let directory = tempfile::tempdir().unwrap();
        let mut root = scan_root_path(directory.path()).unwrap();
        for index in 0..9 {
            root.push(format!("long-directory-{index}-abcdefghijklmnop"));
            std::fs::create_dir(&root).unwrap();
        }
        let file = root.join("long-file.txt");
        std::fs::write(&file, b"long path").unwrap();
        assert!(root.as_os_str().encode_wide().count() > 260);

        let mut report = ScanReport::new(directory.path().to_path_buf());
        scan_directory_with_options(
            &root,
            &ScanOptions {
                large_file_threshold_bytes: 1,
                ..ScanOptions::default()
            },
            &AtomicBool::new(false),
            |_, _| {},
            &mut report,
        )
        .unwrap();

        assert_eq!(report.counts.files_scanned, 1);
        assert_eq!(report.files[0].path, display_path(&file));
    }

    #[cfg(windows)]
    #[test]
    fn normalizes_drive_and_unc_scan_roots() {
        assert_eq!(
            scan_root_path(Path::new(r"C:\Users\..\Windows")).unwrap(),
            PathBuf::from(r"\\?\C:\Windows")
        );
        assert_eq!(
            scan_root_path(Path::new(r"\\server\share\folder")).unwrap(),
            PathBuf::from(r"\\?\UNC\server\share\folder")
        );
        let extended = Path::new(r"\\?\C:\Windows");
        assert_eq!(scan_root_path(extended).unwrap(), extended);
    }

    #[cfg(windows)]
    #[test]
    fn junction_loops_are_not_followed() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let nested = root.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join("inside.txt"), b"content").unwrap();
        junction::create(&root, nested.join("loop")).unwrap();

        let mut report = ScanReport::new(root.clone());
        scan_directory_with_options(
            &root,
            &ScanOptions::default(),
            &AtomicBool::new(false),
            |_, _| {},
            &mut report,
        )
        .unwrap();

        assert_eq!(report.counts.files_scanned, 1);
        assert_eq!(report.counts.symlinks_scanned, 1);
    }
}
