use mouse_plus::models::ScanReport;
use mouse_plus::report;
use mouse_plus::scanner::{scan_directory_with_options, ScanOptions};
use std::process::Command;
use std::sync::atomic::AtomicBool;

#[test]
fn scans_temp_directory_and_writes_readable_json_report() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("large.bin");
    std::fs::write(&file, b"scan integration").unwrap();

    let options = ScanOptions {
        large_file_threshold_bytes: 1,
        ..ScanOptions::default()
    };
    let mut scan = ScanReport::new(directory.path().to_path_buf());
    let cancelled = scan_directory_with_options(
        directory.path(),
        &options,
        &AtomicBool::new(false),
        |_, _| {},
        &mut scan,
    )
    .unwrap();
    assert!(!cancelled);
    assert!(scan.files.iter().any(|finding| finding.path == file));

    let report_path = directory.path().join("report.json");
    report::write_json(&scan, &report_path).unwrap();
    let contents = std::fs::read_to_string(report_path).unwrap();
    let restored: ScanReport = serde_json::from_str(&contents).unwrap();
    assert_eq!(restored.counts.files_scanned, 1);
    assert_eq!(restored.files.len(), 1);
    assert_eq!(restored.root, directory.path());
}

#[test]
fn clean_command_defaults_to_preview() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("scan-root");
    let local_app_data = directory.path().join("local-app-data");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("keep.txt"), b"keep").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_mouse-plus"))
        .args(["clean", "--path"])
        .arg(&root)
        .arg("keep.txt")
        .env("LOCALAPPDATA", &local_app_data)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("in preview"));
    assert_eq!(std::fs::read(root.join("keep.txt")).unwrap(), b"keep");
    assert!(local_app_data.join("mouse-plus-actions.log").is_file());
}
