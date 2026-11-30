//! Read-only inspection of Windows uninstall registry entries.

use crate::models::ScanReport;

/// Adds missing uninstall install-location findings to the scan report.
pub fn scan(report: &mut ScanReport) {
    #[cfg(windows)]
    windows::scan(report);

    #[cfg(not(windows))]
    {
        let _ = report;
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::models::{Finding, FindingKind};
    use std::path::Path;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    pub fn scan(report: &mut ScanReport) {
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
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    report.add_finding(Finding::new(
                        FindingKind::RegistryAccess,
                        format!("{hive_name}\\{key_path}"),
                        error.to_string(),
                    ));
                    continue;
                }
            };

            for name in uninstall_key.enum_keys() {
                let name = match name {
                    Ok(name) => name,
                    Err(error) => {
                        report.add_finding(Finding::new(
                            FindingKind::RegistryAccess,
                            format!("{hive_name}\\{key_path}"),
                            error.to_string(),
                        ));
                        continue;
                    }
                };
                let app_key = match uninstall_key.open_subkey_with_flags(&name, KEY_READ) {
                    Ok(key) => key,
                    Err(error) => {
                        report.add_finding(Finding::new(
                            FindingKind::RegistryAccess,
                            format!("{hive_name}\\{key_path}\\{name}"),
                            error.to_string(),
                        ));
                        continue;
                    }
                };

                let install_location: String = match app_key.get_value("InstallLocation") {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        report.add_finding(Finding::new(
                            FindingKind::RegistryAccess,
                            format!("{hive_name}\\{key_path}\\{name}"),
                            format!("Could not read InstallLocation: {error}"),
                        ));
                        continue;
                    }
                };
                let install_location = install_location.trim();
                if install_location.is_empty()
                    || install_location.contains('%')
                    || install_location.contains('$')
                {
                    continue;
                }

                match Path::new(install_location).try_exists() {
                    Ok(false) => {
                        let display_name: String = app_key
                            .get_value("DisplayName")
                            .unwrap_or_else(|_| name.clone());
                        report.add_finding(Finding::new(
                            FindingKind::MissingInstallLocation,
                            format!("{hive_name}\\{key_path}\\{name}"),
                            format!(
                                "{display_name}: install location does not exist: {install_location}"
                            ),
                        ));
                    }
                    Ok(true) => {}
                    Err(error) => report.add_finding(Finding::new(
                        match error.kind() {
                            std::io::ErrorKind::PermissionDenied => FindingKind::PermissionDenied,
                            std::io::ErrorKind::NotFound => FindingKind::NotFound,
                            _ => FindingKind::OtherIoError,
                        },
                        install_location.to_string(),
                        format!("Could not inspect uninstall install location: {error}"),
                    )),
                }
            }
        }
    }
}
