use anyhow::{Context, Result};
use std::path::Path;

use crate::models::ScanReport;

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
    println!("Elapsed: {:.2} seconds", report.elapsed_seconds);

    if report.findings.is_empty() {
        println!("\nNo diagnostic findings.");
    } else {
        println!("\nFindings ({}):", report.findings.len());
        for finding in &report.findings {
            println!(
                "[{:?}] {}\n  {}\n  Next step: {}",
                finding.kind, finding.path, finding.detail, finding.next_step
            );
        }
    }
    println!("\nNo files or registry entries were changed.");
}

pub fn write_json(report: &ScanReport, path: &Path) -> Result<()> {
    let file = std::fs::File::create(path)
        .with_context(|| format!("cannot create JSON report {}", path.display()))?;
    serde_json::to_writer_pretty(file, report)
        .with_context(|| format!("cannot write JSON report {}", path.display()))
}

pub fn write_csv(report: &ScanReport, path: &Path) -> Result<()> {
    let mut writer = csv::Writer::from_path(path)
        .with_context(|| format!("cannot create CSV report {}", path.display()))?;
    writer.write_record(["kind", "path", "detail", "next_step"])?;
    for finding in &report.findings {
        writer.write_record([
            finding.kind.as_str().to_string(),
            finding.path.clone(),
            finding.detail.clone(),
            finding.next_step.clone(),
        ])?;
    }
    writer.flush()?;
    Ok(())
}
