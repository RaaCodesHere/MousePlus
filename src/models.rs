//! Shared scan findings, categories, and summary models.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Classification assigned to an actionable file finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanCategory {
    /// File size meets or exceeds the configured threshold.
    LargeFile,
    /// File content hash matches at least one other file.
    Duplicate,
    /// File extension is commonly used for temporary or backup data.
    JunkTemp,
}

impl ScanCategory {
    /// Returns the stable display name for this category.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LargeFile => "Large Files",
            Self::Duplicate => "Duplicates",
            Self::JunkTemp => "Junk and Temp",
        }
    }
}

/// A file discovered during a scan with its size and review categories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedFile {
    /// Absolute or scan-root-relative file path.
    pub path: PathBuf,
    /// File length in bytes at scan time.
    pub size_bytes: u64,
    /// Categories that apply to this file.
    pub categories: Vec<ScanCategory>,
    /// Content digest used for duplicate grouping, when calculated.
    pub content_hash: Option<String>,
}

/// Stable kind for a diagnostic finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// Symbolic link target does not exist.
    BrokenSymlink,
    /// Process cannot access the path.
    PermissionDenied,
    /// Path disappeared or does not exist.
    NotFound,
    /// Registry operation failed.
    RegistryAccess,
    /// Registry install location does not exist.
    MissingInstallLocation,
    /// Other filesystem I/O failure.
    OtherIoError,
}

impl FindingKind {
    /// Returns the stable serialized name for this kind.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BrokenSymlink => "broken_symlink",
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::RegistryAccess => "registry_access",
            Self::MissingInstallLocation => "missing_install_location",
            Self::OtherIoError => "other_io_error",
        }
    }
}

/// One actionable diagnostic finding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    /// Classification of the finding.
    pub kind: FindingKind,
    /// Affected path or registry key.
    pub path: String,
    /// Human-readable observation.
    pub detail: String,
    /// Suggested safe follow-up.
    pub next_step: String,
}

impl Finding {
    /// Creates a finding with a standard, non-destructive next step.
    pub fn new(kind: FindingKind, path: String, detail: impl Into<String>) -> Self {
        let next_step = match kind {
            FindingKind::BrokenSymlink => {
                "Verify that the link target exists; review the link before removing it."
            }
            FindingKind::PermissionDenied => {
                "Confirm that this process has permission to inspect the path."
            }
            FindingKind::NotFound => {
                "The item disappeared during the scan; retry or verify it manually."
            }
            FindingKind::RegistryAccess => {
                "Confirm registry permissions and verify the key exists."
            }
            FindingKind::MissingInstallLocation => {
                "Review the program entry; Mouse+ never changes registry data."
            }
            FindingKind::OtherIoError => "Inspect the reported OS error and retry the scan.",
        }
        .to_string();
        Self {
            kind,
            path,
            detail: detail.into(),
            next_step,
        }
    }
}

/// Aggregate item counters for one scan.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanCounts {
    /// Directories visited, excluding the root.
    pub folders_scanned: u64,
    /// Regular files visited.
    pub files_scanned: u64,
    /// Symbolic links observed without following them.
    pub symlinks_scanned: u64,
    /// Access or filesystem errors.
    pub inaccessible_items: u64,
    /// Broken symbolic links.
    pub broken_symlinks: u64,
    /// Missing registry install locations.
    pub missing_install_locations: u64,
}

/// Complete results from one filesystem and optional registry scan.
#[derive(Debug, Serialize, Deserialize)]
pub struct ScanReport {
    /// Root path selected for the scan.
    pub root: PathBuf,
    /// Scan duration in seconds.
    pub elapsed_seconds: f64,
    /// Aggregate counters.
    pub counts: ScanCounts,
    /// Diagnostic findings.
    pub findings: Vec<Finding>,
    /// True when the scan was interrupted by a cancellation request.
    #[serde(default)]
    pub cancelled: bool,
    /// Categorized regular files.
    #[serde(default)]
    pub files: Vec<ScannedFile>,
}

impl ScanReport {
    /// Creates an empty report for `root`.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            elapsed_seconds: 0.0,
            counts: ScanCounts::default(),
            findings: Vec::new(),
            cancelled: false,
            files: Vec::new(),
        }
    }

    /// Adds a finding and updates its corresponding counter.
    pub fn add_finding(&mut self, finding: Finding) {
        match finding.kind {
            FindingKind::BrokenSymlink => self.counts.broken_symlinks += 1,
            FindingKind::MissingInstallLocation => self.counts.missing_install_locations += 1,
            FindingKind::PermissionDenied
            | FindingKind::NotFound
            | FindingKind::RegistryAccess
            | FindingKind::OtherIoError => self.counts.inaccessible_items += 1,
        }
        self.findings.push(finding);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_findings_updates_only_the_matching_counter() {
        let mut report = ScanReport::new(PathBuf::from("."));
        report.add_finding(Finding::new(
            FindingKind::BrokenSymlink,
            "link".into(),
            "missing target",
        ));
        report.add_finding(Finding::new(
            FindingKind::PermissionDenied,
            "locked".into(),
            "access denied",
        ));

        assert_eq!(report.counts.broken_symlinks, 1);
        assert_eq!(report.counts.inaccessible_items, 1);
        assert_eq!(report.findings.len(), 2);
    }

    #[test]
    fn old_report_json_defaults_the_new_file_list() {
        let json = r#"{"root":".","elapsed_seconds":0.0,"counts":{},"findings":[]}"#;
        let report: ScanReport = serde_json::from_str(json).unwrap();
        assert!(report.files.is_empty());
    }
}
