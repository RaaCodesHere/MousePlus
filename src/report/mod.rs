//! Terminal output and JSON, CSV, HTML, and debug-log writers.

use std::io::{self, Write};
use std::path::Path;

use crate::models::ScanReport;

/// Errors while producing a report file.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    /// File creation or writing failed.
    #[error("could not write report {path}: {source}")]
    Io {
        /// Target file path.
        path: String,
        /// Underlying filesystem error.
        #[source]
        source: io::Error,
    },
    /// JSON serialization failed.
    #[error("could not serialize JSON report: {0}")]
    Json(#[from] serde_json::Error),
    /// CSV encoding failed.
    #[error("could not serialize CSV report: {0}")]
    Csv(#[from] csv::Error),
}

/// Prints a concise scan summary to standard output.
pub fn print_terminal(report: &ScanReport) {
    println!("\nMouse+ Scan Summary");
    println!("Files scanned: {}", report.counts.files_scanned);
    println!("Folders scanned: {}", report.counts.folders_scanned);
    println!("Symlinks scanned: {}", report.counts.symlinks_scanned);
    println!("Broken symlinks: {}", report.counts.broken_symlinks);
    println!("Inaccessible items: {}", report.counts.inaccessible_items);
    println!(
        "Missing install locations: {}",
        report.counts.missing_install_locations
    );
    println!("Categorized files: {}", report.files.len());
    println!("Elapsed: {:.2} seconds", report.elapsed_seconds);
    if report.cancelled {
        println!("Scan cancelled.");
    }

    if report.findings.is_empty() {
        println!("\nNo diagnostic findings.");
    } else {
        println!("\nFindings ({}):", report.findings.len());
        for finding in &report.findings {
            println!(
                "[{}] {}\n  {}\n  Next step: {}",
                finding.kind.as_str(),
                finding.path,
                finding.detail,
                finding.next_step
            );
        }
    }
}

/// Writes a structured JSON report.
pub fn write_json(report: &ScanReport, path: &Path) -> Result<(), ReportError> {
    let file = std::fs::File::create(path).map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })?;
    serde_json::to_writer_pretty(file, report)?;
    Ok(())
}

/// Writes findings as CSV rows.
pub fn write_csv(report: &ScanReport, path: &Path) -> Result<(), ReportError> {
    let file = std::fs::File::create(path).map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut writer = csv::Writer::from_writer(file);
    writer.write_record(["kind", "path", "size_bytes", "detail", "next_step"])?;
    for finding in &report.findings {
        writer.write_record([
            finding.kind.as_str(),
            finding.path.as_str(),
            "",
            finding.detail.as_str(),
            finding.next_step.as_str(),
        ])?;
    }
    for file in &report.files {
        let categories = file
            .categories
            .iter()
            .map(|category| category.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        writer.write_record([
            "file",
            &file.path.display().to_string(),
            &file.size_bytes.to_string(),
            &categories,
            "Review before cleanup",
        ])?;
    }
    writer.flush().map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })
}

/// Writes a self-contained HTML report with escaped untrusted text.
pub fn write_html(report: &ScanReport, path: &Path) -> Result<(), ReportError> {
    let file = std::fs::File::create(path).map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut output = io::BufWriter::new(file);
    write!(
        output,
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Mouse+ report</title><style>body{{font:16px system-ui;max-width:1100px;margin:2rem auto;padding:0 1rem;color:#222}}table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #bbb;padding:.5rem;text-align:left;overflow-wrap:anywhere}}th{{background:#eee}}.summary{{display:flex;gap:1.5rem;flex-wrap:wrap}}</style><h1>Mouse+ Scan Report</h1><p>Root: {}</p><div class=\"summary\"><span>Files: {}</span><span>Folders: {}</span><span>Symlinks: {}</span><span>Findings: {}</span><span>Elapsed: {:.2}s</span></div><h2>Findings</h2><table><thead><tr><th>Kind</th><th>Path</th><th>Details</th><th>Suggested next step</th></tr></thead><tbody>",
        escape_html(&report.root.display().to_string()),
        report.counts.files_scanned,
        report.counts.folders_scanned,
        report.counts.symlinks_scanned,
        report.findings.len(),
        report.elapsed_seconds
    )
    .map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })?;
    for finding in &report.findings {
        writeln!(
            output,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(finding.kind.as_str()),
            escape_html(&finding.path),
            escape_html(&finding.detail),
            escape_html(&finding.next_step)
        )
        .map_err(|source| ReportError::Io {
            path: path.display().to_string(),
            source,
        })?;
    }
    write!(output, "</tbody></table><h2>Categorized files</h2><table><thead><tr><th>Path</th><th>Size (bytes)</th><th>Categories</th></tr></thead><tbody>")
        .map_err(|source| ReportError::Io {
            path: path.display().to_string(),
            source,
        })?;
    for file in &report.files {
        let categories = file
            .categories
            .iter()
            .map(|category| category.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            output,
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&file.path.display().to_string()),
            file.size_bytes,
            escape_html(&categories)
        )
        .map_err(|source| ReportError::Io {
            path: path.display().to_string(),
            source,
        })?;
    }
    write!(output, "</tbody></table></html>").map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })?;
    output.flush().map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })
}

/// Writes a diagnostic log suitable for attaching to a bug report.
pub fn write_debug_log(
    path: &Path,
    root: &Path,
    report: &ScanReport,
    max_depth: Option<usize>,
    no_registry: bool,
) -> Result<(), ReportError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ReportError::Io {
            path: parent.display().to_string(),
            source,
        })?;
    }
    let mut content = String::new();
    content.push_str("Mouse+ debug log\n");
    content.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
    content.push_str(&format!("root: {}\n", root.display()));
    content.push_str(&format!("max_depth: {max_depth:?}\n"));
    content.push_str(&format!("no_registry: {no_registry}\n"));
    content.push_str(&format!("files_scanned: {}\n", report.counts.files_scanned));
    content.push_str(&format!(
        "folders_scanned: {}\n",
        report.counts.folders_scanned
    ));
    content.push_str(&format!(
        "symlinks_scanned: {}\n",
        report.counts.symlinks_scanned
    ));
    content.push_str(&format!("findings: {}\n", report.findings.len()));
    std::fs::write(path, content).map_err(|source| ReportError::Io {
        path: path.display().to_string(),
        source,
    })
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Finding, FindingKind, ScanCategory, ScannedFile};

    #[test]
    fn exports_json_csv_and_escaped_html() {
        let directory = tempfile::tempdir().unwrap();
        let mut report = ScanReport::new(Path::new("root").to_path_buf());
        report.add_finding(Finding::new(
            FindingKind::OtherIoError,
            "<unsafe&path>".into(),
            "read failed",
        ));
        report.files.push(ScannedFile {
            path: Path::new("large.bin").to_path_buf(),
            size_bytes: 4096,
            categories: vec![ScanCategory::LargeFile],
            content_hash: None,
        });
        let json = directory.path().join("report.json");
        let csv = directory.path().join("report.csv");
        let html = directory.path().join("report.html");

        write_json(&report, &json).unwrap();
        write_csv(&report, &csv).unwrap();
        write_html(&report, &html).unwrap();

        assert!(serde_json::from_slice::<ScanReport>(&std::fs::read(json).unwrap()).is_ok());
        assert!(std::fs::read_to_string(csv)
            .unwrap()
            .contains("Large Files"));
        let html = std::fs::read_to_string(html).unwrap();
        assert!(html.contains("&lt;unsafe&amp;path&gt;"));
        assert!(!html.contains("<unsafe&path>"));
        assert!(html.contains("large.bin"));
        assert!(html.contains("Large Files"));
    }
}
