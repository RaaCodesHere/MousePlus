use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Debug)]
struct Finding {
    category: &'static str,
    path: String,
    detail: String,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("mouse+: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut scan_path = None;
    let mut check_registry = true;

    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            "--no-registry" => check_registry = false,
            _ if arg.starts_with('-') => return Err(format!("unknown option: {arg}")),
            _ if scan_path.is_none() => scan_path = Some(PathBuf::from(arg)),
            _ => return Err("only one scan path may be provided".to_string()),
        }
    }

    let root = match scan_path {
        Some(path) => path,
        None => {
            env::current_dir().map_err(|error| format!("cannot get current directory: {error}"))?
        }
    };
    if !root.exists() {
        return Err(format!("scan path does not exist: {}", root.display()));
    }
    if !root.is_dir() {
        return Err(format!("scan path is not a directory: {}", root.display()));
    }

    println!("Mouse+ read-only scan");
    println!("Disk path: {}", root.display());
    println!(
        "Registry scan: {}",
        if check_registry { "enabled" } else { "disabled" }
    );

    let mut findings = Vec::new();
    scan_directory(&root, &mut findings);

    if check_registry {
        #[cfg(windows)]
        scan_registry(&mut findings);
        #[cfg(not(windows))]
        println!("Registry scan is available only on Windows.");
    }

    if findings.is_empty() {
        println!("\nNo scan issues found.");
    } else {
        println!("\nFindings ({}):", findings.len());
        for finding in &findings {
            println!(
                "[{}] {}\n  {}",
                finding.category, finding.path, finding.detail
            );
        }
    }

    println!("\nNo files or registry entries were changed.");
    Ok(())
}

fn scan_directory(root: &Path, findings: &mut Vec<Finding>) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            findings.push(io_finding("directory access", root, error));
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                findings.push(Finding {
                    category: "directory entry",
                    path: root.display().to_string(),
                    detail: error.to_string(),
                });
                continue;
            }
        };
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) => {
                findings.push(io_finding("file metadata", &path, error));
                continue;
            }
        };

        if file_type.is_symlink() {
            if let Err(error) = fs::metadata(&path) {
                findings.push(io_finding("broken symlink", &path, error));
            }
        } else if file_type.is_dir() {
            scan_directory(&path, findings);
        } else if file_type.is_file() {
            if let Err(error) = read_probe(&path) {
                findings.push(io_finding("file access", &path, error));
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

fn io_finding(category: &'static str, path: &Path, error: io::Error) -> Finding {
    Finding {
        category,
        path: path.display().to_string(),
        detail: error.to_string(),
    }
}

#[cfg(windows)]
fn scan_registry(findings: &mut Vec<Finding>) {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    let uninstall_paths = [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for (hive, key_path) in uninstall_paths {
        let hive_name = if hive == HKEY_CURRENT_USER {
            "HKCU"
        } else {
            "HKLM"
        };
        let root = RegKey::predef(hive);
        let uninstall_key = match root.open_subkey_with_flags(key_path, KEY_READ) {
            Ok(key) => key,
            Err(error) => {
                findings.push(Finding {
                    category: "registry access",
                    path: format!("{hive_name}\\{key_path}"),
                    detail: error.to_string(),
                });
                continue;
            }
        };

        for name in uninstall_key.enum_keys() {
            let name = match name {
                Ok(name) => name,
                Err(error) => {
                    findings.push(Finding {
                        category: "registry entry",
                        path: format!("{hive_name}\\{key_path}"),
                        detail: error.to_string(),
                    });
                    continue;
                }
            };
            let app_key = match uninstall_key.open_subkey_with_flags(&name, KEY_READ) {
                Ok(key) => key,
                Err(error) => {
                    findings.push(Finding {
                        category: "registry entry",
                        path: format!("{hive_name}\\{key_path}\\{name}"),
                        detail: error.to_string(),
                    });
                    continue;
                }
            };

            let install_location: String = match app_key.get_value("InstallLocation") {
                Ok(value) => value,
                Err(_) => continue,
            };
            let install_location = install_location.trim();
            if install_location.is_empty() || install_location.contains('%') {
                continue;
            }

            let location = Path::new(install_location);
            if !location.exists() {
                let display_name: String = app_key
                    .get_value("DisplayName")
                    .unwrap_or_else(|_| name.clone());
                findings.push(Finding {
                    category: "possible orphaned uninstall entry",
                    path: format!("{hive_name}\\{key_path}\\{name}"),
                    detail: format!(
                        "{display_name}: install location does not exist: {install_location}"
                    ),
                });
            }
        }
    }
}

fn print_help() {
    println!(
        "Mouse+ - read-only disk and registry scanner\n\
         \n\
         Usage: mouse-plus [PATH] [--no-registry]\n\
         \n\
         PATH            Directory to scan (default: current directory)\n\
         --no-registry   Skip Windows uninstall-registry checks\n\
         -h, --help      Show this help"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn scan_accepts_an_empty_file_without_reporting_it_as_broken() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after Unix epoch")
            .as_nanos();
        let directory = env::temp_dir().join(format!("mouse-plus-test-{unique}"));
        fs::create_dir(&directory).expect("temporary directory should be created");
        File::create(directory.join("empty.txt")).expect("test file should be created");

        let mut findings = Vec::new();
        scan_directory(&directory, &mut findings);

        fs::remove_dir_all(&directory).expect("temporary directory should be removed");
        assert!(findings.is_empty(), "unexpected findings: {findings:?}");
    }
}
