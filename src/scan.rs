//! Shared scan orchestration for the CLI and Windows GUI.

use std::io;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::config::{self, Config};
use crate::models::ScanReport;
use crate::registry;
use crate::scanner::{self, ScanOptions};

/// Stage of an action-log write that failed during a scan.
#[derive(Debug, Clone, Copy)]
pub enum ScanLogStage {
    Started,
    Completed,
}

/// An error encountered while running a scan.
#[derive(Debug, thiserror::Error)]
pub enum ScanIssue {
    #[error("{source}")]
    ActionLog {
        stage: ScanLogStage,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Scanner(#[from] scanner::ScanError),
}

/// Whether a front end should continue after presenting a scan issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanErrorAction {
    Abort,
    Continue,
}

/// A report and an optional issue that caused execution to abort.
pub struct ScanOutcome {
    pub report: ScanReport,
    pub error: Option<ScanIssue>,
}

/// Inputs shared by a front end for one scan.
pub struct ScanRequest<'a> {
    pub root: &'a Path,
    pub config: &'a Config,
    pub max_depth: Option<usize>,
    pub no_registry: bool,
    pub log_cancellation: bool,
}

/// Runs a configured scan, leaving issue presentation and progress to the caller.
pub fn run<F, H, B>(
    request: ScanRequest<'_>,
    cancellation: &AtomicBool,
    progress: F,
    mut handle_issue: H,
    before_completion: B,
) -> ScanOutcome
where
    F: Fn(usize, usize) + Sync,
    H: FnMut(&mut ScanReport, &ScanIssue) -> ScanErrorAction,
    B: FnOnce(&mut ScanReport),
{
    let ScanRequest {
        root,
        config,
        max_depth,
        no_registry,
        log_cancellation,
    } = request;
    let started = Instant::now();
    let mut report = ScanReport::new(root.to_path_buf());

    if let Err(source) = config::log_action("scan", root, "started") {
        let issue = ScanIssue::ActionLog {
            stage: ScanLogStage::Started,
            source,
        };
        if handle_issue(&mut report, &issue) == ScanErrorAction::Abort {
            return ScanOutcome {
                report,
                error: Some(issue),
            };
        }
    }

    let options = ScanOptions::from_config(config, max_depth);
    if let Err(error) =
        scanner::scan_directory_with_options(root, &options, cancellation, progress, &mut report)
    {
        let issue = ScanIssue::Scanner(error);
        if handle_issue(&mut report, &issue) == ScanErrorAction::Abort {
            return ScanOutcome {
                report,
                error: Some(issue),
            };
        }
    }

    if !no_registry && !report.cancelled {
        registry::scan(&mut report);
    }
    report.elapsed_seconds = started.elapsed().as_secs_f64();
    before_completion(&mut report);

    let status = if log_cancellation && report.cancelled {
        "cancelled"
    } else {
        "completed"
    };
    if let Err(source) = config::log_action("scan", root, status) {
        let issue = ScanIssue::ActionLog {
            stage: ScanLogStage::Completed,
            source,
        };
        if handle_issue(&mut report, &issue) == ScanErrorAction::Abort {
            return ScanOutcome {
                report,
                error: Some(issue),
            };
        }
    }

    ScanOutcome {
        report,
        error: None,
    }
}
