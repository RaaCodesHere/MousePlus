use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    BrokenSymlink,
    PermissionDenied,
    NotFound,
    RegistryAccess,
    MissingInstallLocation,
    OtherIoError,
}

impl FindingKind {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub path: String,
    pub detail: String,
    pub next_step: String,
}

impl Finding {
    pub fn new(kind: FindingKind, path: String, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let next_step = match kind {
            FindingKind::BrokenSymlink => {
                "Verify that the link target exists, or remove the dangling link.".to_string()
            }
            FindingKind::PermissionDenied => {
                "Confirm that this process has permission to inspect the path.".to_string()
            }
            FindingKind::NotFound => {
                "The item disappeared during the scan; retry or verify it manually.".to_string()
            }
            FindingKind::RegistryAccess => {
                "Confirm registry permissions and verify the key exists.".to_string()
            }
            FindingKind::MissingInstallLocation => {
                "Review the program entry before changing or removing registry data.".to_string()
            }
            FindingKind::OtherIoError => {
                "Inspect the reported OS error and retry the scan.".to_string()
            }
        };
        Self {
            kind,
            path,
            detail,
            next_step,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ScanCounts {
    pub folders_scanned: u64,
    pub files_scanned: u64,
    pub symlinks_scanned: u64,
    pub inaccessible_items: u64,
    pub broken_symlinks: u64,
    pub missing_install_locations: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ScanReport {
    pub root: PathBuf,
    pub elapsed_seconds: f64,
    pub counts: ScanCounts,
    pub findings: Vec<Finding>,
}

impl ScanReport {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            elapsed_seconds: 0.0,
            counts: ScanCounts::default(),
            findings: Vec::new(),
        }
    }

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
