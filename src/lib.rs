//! Mouse+ scanner library shared by the CLI and Windows GUI applications.

/// Command-line interface and orchestration.
pub mod cli;
/// User settings and guarded application-data operations.
pub mod config;
/// Native Windows GUI.
pub mod gui;
/// Scan results and diagnostic models.
pub mod models;
/// Read-only platform registry inspection.
pub mod registry;
/// Report rendering and serialization.
pub mod report;
/// Shared scan orchestration for front ends.
pub mod scan;
/// Cancellable filesystem scanning with parallel file analysis.
pub mod scanner;

/// Installs a panic hook that writes a diagnostic log for users.
pub fn install_crash_log_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let crash_path = config::data_dir().join("mouse-plus-crash.log");
        let _ = std::fs::create_dir_all(config::data_dir());
        let mut content = String::new();
        content.push_str("Mouse+ crash log\n");
        content.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
        content.push_str(&format!("panic: {info}\n"));
        if let Some(location) = info.location() {
            content.push_str(&format!("location: {}\n", location));
        }
        let _ = std::fs::write(&crash_path, content);
        default_hook(info);
    }));
}
