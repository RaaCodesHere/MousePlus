//! Clap-based CLI commands and scan orchestration.

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use indicatif::{ProgressBar, ProgressStyle};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::config;
use crate::models::ScanReport;
use crate::registry;
use crate::report;
use crate::scanner::{self, ScanOptions};

/// Command-line options for Mouse+.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "mouse-plus",
    version,
    about = "A safe, read-only Windows disk scanner."
)]
pub struct Cli {
    /// Optional command; omitting it scans the current directory.
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Legacy scan root used when no subcommand is supplied.
    pub path: Option<PathBuf>,
    /// Skip uninstall registry inspection.
    #[arg(long, global = true)]
    pub no_registry: bool,
    /// Save a JSON report during a scan.
    #[arg(long, value_name = "FILE", global = true)]
    pub json: Option<PathBuf>,
    /// Save a CSV report during a scan.
    #[arg(long, value_name = "FILE", global = true)]
    pub csv: Option<PathBuf>,
    /// Maximum directory depth.
    #[arg(long, global = true)]
    pub max_depth: Option<usize>,
    /// Suppress CLI scan summaries.
    #[arg(long, global = true)]
    pub quiet: bool,
    /// Write a debug log to this path.
    #[arg(long, value_name = "FILE", global = true)]
    pub log: Option<PathBuf>,
    /// Read settings from this file.
    #[arg(long, value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,
    /// Write a standard debug log after the scan.
    #[arg(long, global = true)]
    pub debug: bool,
    /// Save current scan defaults.
    #[arg(long, global = true)]
    pub save_config: bool,
}

/// Supported CLI subcommands.
#[derive(Debug, Clone, Subcommand)]
pub enum Commands {
    /// Scan a directory and categorize reviewable files.
    Scan(ScanArgs),
    /// Show Mouse+ version.
    Version,
    /// Print the active configuration.
    Config,
    /// Preview or confirm cleanup of selected scan files or application logs.
    Clean(CleanArgs),
    /// Convert a JSON scan report to JSON, CSV, or HTML.
    Report(ReportArgs),
    /// Scan uninstall registry entries without changing them.
    Registry,
    /// Preview or confirm removal of Mouse+ user data.
    Uninstall(ConfirmArgs),
}

/// Arguments for a disk scan.
#[derive(Debug, Clone, Args)]
pub struct ScanArgs {
    /// Directory to scan.
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: PathBuf,
    /// Skip uninstall registry checks.
    #[arg(long)]
    pub no_registry: bool,
    /// Save a JSON report.
    #[arg(long, value_name = "FILE")]
    pub json: Option<PathBuf>,
    /// Save a CSV report.
    #[arg(long, value_name = "FILE")]
    pub csv: Option<PathBuf>,
    /// Save an HTML report.
    #[arg(long, value_name = "FILE")]
    pub html: Option<PathBuf>,
    /// Maximum directory depth.
    #[arg(long)]
    pub max_depth: Option<usize>,
    /// Suppress summary output.
    #[arg(long)]
    pub quiet: bool,
    /// Write a debug log to this path.
    #[arg(long, value_name = "FILE")]
    pub log: Option<PathBuf>,
    /// Load settings from a custom TOML file.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Write a debug log to the application data directory.
    #[arg(long)]
    pub debug: bool,
    /// Save current scan settings.
    #[arg(long)]
    pub save_config: bool,
}

/// Arguments for a preview-first cleanup.
#[derive(Debug, Clone, Args)]
pub struct CleanArgs {
    /// Scan root that contains the selected files.
    #[arg(long, value_name = "PATH")]
    pub path: Option<PathBuf>,
    /// Explicit files to preview or remove, relative to `--path` or absolute.
    #[arg(value_name = "FILE")]
    pub files: Vec<PathBuf>,
    /// Print the preview without performing cleanup.
    #[arg(long, conflicts_with = "yes")]
    pub dry_run: bool,
    /// Confirm the displayed cleanup; only regular files inside the root can be removed.
    #[arg(long, requires = "path")]
    pub yes: bool,
}

/// Format used to serialize a saved scan report.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ReportFormat {
    /// JSON data.
    Json,
    /// Comma-separated rows.
    Csv,
    /// Self-contained HTML page.
    Html,
}

/// Arguments for report conversion.
#[derive(Debug, Clone, Args)]
pub struct ReportArgs {
    /// Input JSON scan report.
    #[arg(long, value_name = "FILE")]
    pub input: PathBuf,
    /// Output format.
    #[arg(long, value_enum)]
    pub format: ReportFormat,
    /// Output report path.
    #[arg(long, value_name = "FILE")]
    pub output: PathBuf,
}

/// Confirmation switch for user-data removal.
#[derive(Debug, Clone, Args)]
pub struct ConfirmArgs {
    /// Remove config and application data after displaying the target.
    #[arg(long)]
    pub yes: bool,
    /// Show the target and do not remove it.
    #[arg(long, conflicts_with = "yes")]
    pub dry_run: bool,
}

/// Parses and executes the CLI.
pub fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command.clone() {
        Some(Commands::Scan(args)) => run_scan(args),
        Some(Commands::Version) => {
            println!("mouse-plus {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(Commands::Config) => run_config(),
        Some(Commands::Clean(args)) => run_clean(args),
        Some(Commands::Report(args)) => run_report(args),
        Some(Commands::Registry) => run_registry(),
        Some(Commands::Uninstall(args)) => run_uninstall(args),
        None => run_scan(ScanArgs {
            path: cli.path.unwrap_or_else(|| PathBuf::from(".")),
            no_registry: cli.no_registry,
            json: cli.json,
            csv: cli.csv,
            html: None,
            max_depth: cli.max_depth,
            quiet: cli.quiet,
            log: cli.log,
            config: cli.config,
            debug: cli.debug,
            save_config: cli.save_config,
        }),
    }
}

/// Runs a filesystem scan with parallel file analysis, progress, and cancellation.
pub fn run_scan(args: ScanArgs) -> Result<()> {
    let config_path = args
        .config
        .clone()
        .unwrap_or_else(config::default_config_path);
    let loaded = config::load_config(&config_path)?;
    let max_depth = args.max_depth.or(loaded.max_depth);
    let no_registry = args.no_registry || loaded.no_registry || !loaded.include_registry;
    let debug = args.debug || loaded.debug;
    let quiet = args.quiet || loaded.quiet;
    let root = normalize_path(&args.path);
    if !root.is_dir() {
        bail!(
            "scan path is not an accessible directory: {}",
            root.display()
        );
    }

    let options = ScanOptions {
        max_depth,
        large_file_threshold_bytes: loaded.large_file_threshold_mb * 1024 * 1024,
        ..ScanOptions::default()
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let interrupt = Arc::clone(&cancelled);
    ctrlc::set_handler(move || interrupt.store(true, Ordering::Relaxed))
        .context("could not install Ctrl+C cancellation handler")?;

    let progress = ProgressBar::new_spinner();
    progress.set_style(
        ProgressStyle::with_template("{spinner:.green} {msg} [{wide_bar:.cyan/blue}] {pos}/{len}")
            .context("invalid progress display template")?,
    );
    progress.set_message(format!("Scanning {}", root.display()));
    let mut report = ScanReport::new(root.clone());
    let started = Instant::now();
    config::log_action("scan", &root, "started")?;
    scanner::scan_directory_with_options(
        &root,
        &options,
        &cancelled,
        |done, total| {
            progress.set_length(total as u64);
            progress.set_position(done as u64);
        },
        &mut report,
    )?;
    if !no_registry {
        registry::scan(&mut report);
    }
    report.elapsed_seconds = started.elapsed().as_secs_f64();
    config::log_action(
        "scan",
        &root,
        if report.cancelled {
            "cancelled"
        } else {
            "completed"
        },
    )?;
    if report.cancelled {
        progress.abandon_with_message("Scan cancelled");
    } else {
        progress.finish_with_message(format!("Scanned {} files", report.counts.files_scanned));
    }

    if !quiet {
        report::print_terminal(&report);
    }
    if let Some(path) = args.json {
        export_report(&report, &path, ReportFormat::Json)?;
    }
    if let Some(path) = args.csv {
        export_report(&report, &path, ReportFormat::Csv)?;
    }
    if let Some(path) = args.html {
        export_report(&report, &path, ReportFormat::Html)?;
    }
    let log_path = args
        .log
        .or_else(|| debug.then(|| config::data_dir().join("mouse-plus.log")));
    if let Some(path) = log_path {
        report::write_debug_log(&path, &root, &report, max_depth, no_registry)?;
        config::log_action("debug-log", &path, "written")?;
    }
    if args.save_config {
        let mut to_save = loaded;
        to_save.max_depth = max_depth;
        to_save.no_registry = no_registry;
        to_save.include_registry = !no_registry;
        to_save.debug = debug;
        config::log_action("save-config-requested", &config_path, "writing")?;
        config::save_config(&config_path, &to_save)?;
        println!("Saved settings: {}", config_path.display());
    }
    Ok(())
}

fn export_report(report: &ScanReport, path: &Path, format: ReportFormat) -> Result<()> {
    config::log_action("report-export-requested", path, "writing")?;
    match format {
        ReportFormat::Json => report::write_json(report, path)?,
        ReportFormat::Csv => report::write_csv(report, path)?,
        ReportFormat::Html => report::write_html(report, path)?,
    }
    config::log_action("report-export", path, "written")?;
    println!("Report saved: {}", path.display());
    Ok(())
}

fn run_report(args: ReportArgs) -> Result<()> {
    let input = std::fs::File::open(&args.input)
        .with_context(|| format!("could not open {}", args.input.display()))?;
    let report: ScanReport = serde_json::from_reader(input)
        .with_context(|| format!("invalid JSON report {}", args.input.display()))?;
    export_report(&report, &args.output, args.format)
}

fn run_registry() -> Result<()> {
    let mut report = ScanReport::new(PathBuf::from("Windows uninstall registry"));
    config::log_action("registry-scan", &report.root, "started")?;
    registry::scan(&mut report);
    config::log_action("registry-scan", &report.root, "completed")?;
    report::print_terminal(&report);
    Ok(())
}

fn run_config() -> Result<()> {
    let path = config::default_config_path();
    let settings = config::load_config(&path)?;
    println!("Config: {}", path.display());
    println!("{}", toml::to_string_pretty(&settings)?);
    println!("Data: {}", config::data_dir().display());
    Ok(())
}

fn run_clean(args: CleanArgs) -> Result<()> {
    let perform = args.yes && !args.dry_run;
    match (args.path, args.files.is_empty()) {
        (Some(path), false) => {
            let root = normalize_path(&path);
            let actions = config::clean_selected(&root, &args.files, perform)?;
            println!(
                "{} file(s), {} bytes{}",
                actions.len(),
                actions.iter().map(|action| action.size_bytes).sum::<u64>(),
                if perform { " removed" } else { " in preview" }
            );
            for action in actions {
                println!("{}  {}", action.size_bytes, action.path.display());
            }
        }
        (None, true) => {
            let logs = ["mouse-plus.log", "mouse-plus-crash.log"]
                .map(|name| config::data_dir().join(name));
            let existing: Vec<_> = logs.iter().filter(|path| path.exists()).collect();
            if perform {
                let removed = config::clean_logs()?;
                println!("Removed {} application log(s).", removed.len());
            } else {
                println!("Preview only. Use --yes to remove:");
                for path in existing {
                    println!("{}", path.display());
                }
                if logs.iter().all(|path| !path.exists()) {
                    println!("No application logs found.");
                }
            }
        }
        _ => bail!(
            "provide both --path and at least one selected file, or neither to clean app logs"
        ),
    }
    Ok(())
}

fn run_uninstall(args: ConfirmArgs) -> Result<()> {
    let config_path = config::config_dir();
    let data_path = config::data_dir();
    if args.yes {
        if config::remove_user_data()? {
            println!(
                "Removed Mouse+ configuration and user data:\n{}\n{}",
                config_path.display(),
                data_path.display()
            );
        } else {
            println!("No Mouse+ configuration or user data was found.");
        }
    } else {
        println!("Preview only. Mouse+ data would be removed from:");
        println!("{}\n{}", config_path.display(), data_path.display());
        println!("Use --yes to confirm.");
    }
    Ok(())
}

fn normalize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_command_arguments_are_unambiguous() {
        Cli::command().debug_assert();
    }
}
