use std::fs::File;
use std::io::ErrorKind;
use std::io::{self, Read};
use std::path::Path;
use walkdir::WalkDir;

use crate::models::{Finding, FindingKind, ScanReport};

pub fn scan_directory(root: &Path, max_depth: Option<usize>, report: &mut ScanReport) {
    let mut walker = WalkDir::new(root).follow_links(false);
    if let Some(depth) = max_depth {
        walker = walker.max_depth(depth);
    }

    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                let path = error
                    .path()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| root.display().to_string());
                let kind = io_error_kind(error.io_error());
                report.add_finding(Finding::new(
                    kind,
                    path,
                    error
                        .io_error()
                        .map(|source| source.to_string())
                        .unwrap_or_else(|| error.to_string()),
                ));
                continue;
            }
        };

        let path = entry.path();
        let file_type = entry.file_type();

        if file_type.is_dir() {
            if path != root {
                report.counts.folders_scanned += 1;
            }
        } else if file_type.is_symlink() {
            report.counts.symlinks_scanned += 1;
            if let Err(error) = std::fs::metadata(path) {
                if error.kind() == ErrorKind::NotFound {
                    report.add_finding(Finding::new(
                        FindingKind::BrokenSymlink,
                        path.display().to_string(),
                        "The symbolic link exists, but its target cannot be found.",
                    ));
                } else {
                    report.add_finding(io_finding(path, error));
                }
            }
        } else if file_type.is_file() {
            report.counts.files_scanned += 1;
            if let Err(error) = read_probe(path) {
                report.add_finding(io_finding(path, error));
            }
        }
    }
}

fn read_probe(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let mut byte = [0_u8; 1];
    let _ = file.read(&mut byte)?;
    Ok(())
}

fn io_finding(path: &Path, error: io::Error) -> Finding {
    Finding::new(
        io_error_kind(Some(&error)),
        path.display().to_string(),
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
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn empty_file_is_scanned_without_a_finding() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("mouse-plus-empty-file-test-{unique}"));
        std::fs::create_dir(&directory).unwrap();
        File::create(directory.join("empty.txt")).unwrap();

        let mut report = ScanReport::new(directory.clone());
        scan_directory(&directory, None, &mut report);

        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(report.counts.files_scanned, 1);
        assert!(report.findings.is_empty());
    }

    #[test]
    fn max_depth_limits_nested_folders() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("mouse-plus-depth-test-{unique}"));
        std::fs::create_dir_all(directory.join("a/b")).unwrap();

        let mut report = ScanReport::new(directory.clone());
        scan_directory(&directory, Some(1), &mut report);

        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(report.counts.folders_scanned, 1);
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_is_reported() {
        use std::os::unix::fs::symlink;

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("mouse-plus-symlink-test-{unique}"));
        std::fs::create_dir(&directory).unwrap();
        symlink(directory.join("missing-target"), directory.join("dangling")).unwrap();

        let mut report = ScanReport::new(directory.clone());
        scan_directory(&directory, None, &mut report);

        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(report.counts.symlinks_scanned, 1);
        assert_eq!(report.counts.broken_symlinks, 1);
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKind::BrokenSymlink));
    }

    #[test]
    fn io_errors_keep_permission_and_missing_categories_distinct() {
        assert_eq!(
            io_error_kind(Some(&io::Error::from(ErrorKind::PermissionDenied))),
            FindingKind::PermissionDenied
        );
        assert_eq!(
            io_error_kind(Some(&io::Error::from(ErrorKind::NotFound))),
            FindingKind::NotFound
        );
    }
}
