use anyhow::{bail, Result};
use clap::{Args, Parser, Subcommand};
use std::env;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::config::{self, Config};
use crate::models::ScanReport;
use crate::registry;
use crate::report;
use crate::scanner;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "mouse-plus",
    version,
    about = "Find what's broken. Change nothing."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    #[arg(global = true)]
    pub path: Option<PathBuf>,
    #[arg(long, global = true)]
    pub no_registry: bool,
    #[arg(long, value_name = "FILE", global = true)]
    pub json: Option<PathBuf>,
    #[arg(long, value_name = "FILE", global = true)]
    pub csv: Option<PathBuf>,
    #[arg(long, global = true)]
    pub max_depth: Option<usize>,
    #[arg(long, global = true)]
    pub quiet: bool,
    #[arg(long, value_name = "FILE", global = true)]
    pub log: Option<PathBuf>,
    #[arg(long, value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,
    #[arg(long, global = true)]
    pub debug: bool,
    #[arg(long, global = true)]
    pub save_config: bool,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Commands {
    Scan(ScanArgs),
    Version,
    Config,
    Clean,
    Uninstall,
}

#[derive(Debug, Clone, Args)]
pub struct ScanArgs {
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: Option<PathBuf>,
    #[arg(long)]
    pub no_registry: bool,
    #[arg(long, value_name = "FILE")]
    pub json: Option<PathBuf>,
    #[arg(long, value_name = "FILE")]
    pub csv: Option<PathBuf>,
    #[arg(long)]
    pub max_depth: Option<usize>,
    #[arg(long)]
    pub quiet: bool,
    #[arg(long, value_name = "FILE")]
    pub log: Option<PathBuf>,
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
    #[arg(long)]
    pub debug: bool,
    #[arg(long)]
    pub save_config: bool,
}

pub fn run_legacy(args: ScanArgs) -> Result<()> {
    run_scan(args)
}

pub fn run_scan(args: ScanArgs) -> Result<()> {
    let started = Instant::now();

    // Load persisted configuration (if any) and apply as defaults.
    let config_path = args
        .config
        .clone()
        .unwrap_or_else(config::default_config_path);
    let loaded = config::load_config(&config_path);

    let mut args = args;
    if args.max_depth.is_none() {
        args.max_depth = loaded.max_depth;
    }
    if !args.no_registry {
        if loaded.no_registry.unwrap_or(false) {
            args.no_registry = true;
        }
    }
    if !args.quiet {
        if loaded.quiet.unwrap_or(false) {
            args.quiet = true;
        }
    }
    if !args.debug {
        if loaded.debug.unwrap_or(false) {
            args.debug = true;
        }
    }

    let root = args
        .path
        .clone()
        .map(|path| normalize_path(&path))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if !root.exists() {
        bail!("scan path does not exist: {}", root.display());
    }
    if !root.is_dir() {
        bail!("scan path is not a directory: {}", root.display());
    }

    if !args.quiet {
        println!("Mouse+ - read-only scan");
        println!("Disk path: {}", root.display());
        println!(
            "Registry scan: {}",
            if args.no_registry {
                "disabled"
            } else {
                "enabled"
            }
        );
    }

    let mut report = ScanReport::new(root.clone());
    scanner::scan_directory(&root, args.max_depth, &mut report);

    if !args.no_registry {
        registry::scan(&mut report);
    }

    report.elapsed_seconds = started.elapsed().as_secs_f64();

    if !args.quiet {
        report::print_terminal(&report);
    }
    if let Some(path) = args.json.clone() {
        report::write_json(&report, &path)?;
        if !args.quiet {
            println!("JSON report: {}", path.display());
        }
    }
    if let Some(path) = args.csv.clone() {
        report::write_csv(&report, &path)?;
        if !args.quiet {
            println!("CSV report: {}", path.display());
        }
    }

    // Optional debug log that users can share when reporting bugs.
    let log_path = if let Some(path) = args.log.clone() {
        Some(path)
    } else if args.debug {
        Some(config::data_dir().join("mouse-plus.log"))
    } else {
        None
    };
    if let Some(log_path) = log_path {
        write_debug_log(&log_path, &root, &report, &args)?;
        if !args.quiet {
            println!("Debug log: {}", log_path.display());
        }
    }

    // Persist configuration if requested.
    if args.save_config {
        let to_save = Config {
            max_depth: args.max_depth,
            no_registry: Some(args.no_registry),
            quiet: Some(args.quiet),
            debug: Some(args.debug),
        };
        if let Err(error) = config::save_config(&config_path, &to_save) {
            if !args.quiet {
                eprintln!("Could not save config: {error}");
            }
        } else if !args.quiet {
            println!("Config saved: {}", config_path.display());
        }
    }

    Ok(())
}

pub fn run_config() -> Result<()> {
    let path = config::default_config_path();
    println!("Config path: {}", path.display());
    if path.exists() {
        match std::fs::read_to_string(&path) {
            Ok(content) => println!("{content}"),
            Err(error) => println!("Could not read config: {error}"),
        }
    } else {
        println!("No config file found.");
    }
    println!("Data directory: {}", config::data_dir().display());
    Ok(())
}

pub fn run_clean() -> Result<()> {
    let data_dir = config::data_dir();
    let mut removed = Vec::new();
    for name in ["mouse-plus.log", "mouse-plus-crash.log"] {
        let path = data_dir.join(name);
        if path.exists() {
            if std::fs::remove_file(&path).is_ok() {
                removed.push(path.display().to_string());
            }
        }
    }
    if removed.is_empty() {
        println!("Nothing to clean.");
    } else {
        println!("Removed:");
        for item in removed {
            println!("  {item}");
        }
    }
    Ok(())
}

pub fn run_uninstall() -> Result<()> {
    let data_dir = config::data_dir();
    if data_dir.exists() {
        match std::fs::remove_dir_all(&data_dir) {
            Ok(()) => println!("Removed user data: {}", data_dir.display()),
            Err(error) => bail!("Could not remove user data: {error}"),
        }
    } else {
        println!("No user data found at {}.", data_dir.display());
    }
    println!("Mouse+ does not install itself system-wide; remove the binary and launcher manually.");
    Ok(())
}

fn write_debug_log(
    path: &Path,
    root: &Path,
    report: &ScanReport,
    args: &ScanArgs,
) -> Result<()> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut content = String::new();
    content.push_str("Mouse+ debug log\n");
    content.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
    content.push_str(&format!("root: {}\n", root.display()));
    content.push_str(&format!("max_depth: {:?}\n", args.max_depth));
    content.push_str(&format!("no_registry: {}\n", args.no_registry));
    content.push_str(&format!("files_scanned: {}\n", report.counts.files_scanned));
    content.push_str(&format!("folders_scanned: {}\n", report.counts.folders_scanned));
    content.push_str(&format!("symlinks_scanned: {}\n", report.counts.symlinks_scanned));
    content.push_str(&format!("broken_symlinks: {}\n", report.counts.broken_symlinks));
    content.push_str(&format!(
        "inaccessible_items: {}\n",
        report.counts.inaccessible_items
    ));
    content.push_str(&format!(
        "missing_install_locations: {}\n",
        report.counts.missing_install_locations
    ));
    content.push_str(&format!("elapsed_seconds: {:.4}\n", report.elapsed_seconds));
    content.push_str(&format!("findings: {}\n", report.findings.len()));
    for finding in &report.findings {
        content.push_str(&format!(
            "  - [{}] {} | {}\n",
            finding.kind.as_str(),
            finding.path,
            finding.detail
        ));
    }
    std::fs::write(path, content)?;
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