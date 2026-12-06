use super::*;

// SAFETY: Invoked on the GUI thread while the report and controls are owned by GUI_STATE.
pub(super) unsafe fn export_report(as_json: bool) {
    export_report_format(if as_json { "json" } else { "csv" });
}

// SAFETY: Invoked on the GUI thread; Win32 dialog handles remain valid for the call.
pub(super) unsafe fn export_report_format(format: &str) {
    if GUI_STATE.with(|state| state.borrow().last_report.is_none()) {
        set_results("Run a scan before saving a report.");
        return;
    }
    let format_upper = format.to_uppercase();
    let title = format!("Save {format_upper} report");
    let default_name = format!("mouse-plus-report.{format}");
    let Some(path) = choose_save_path(&title, format, &default_name) else {
        return;
    };
    let writer: fn(&ScanReport, &std::path::Path) -> Result<(), report::ReportError> =
        match format {
            "json" => report::write_json,
            "csv" => report::write_csv,
            "html" => report::write_html,
            _ => {
                set_results("Unsupported report format.");
                return;
            }
        };
    if let Err(error) = config::log_action("report-export", &path, "requested") {
        set_results(&format!("Could not record report export:\r\n{error}"));
        return;
    }
    let result = GUI_STATE.with(|state| {
        let state = state.borrow();
        state
            .last_report
            .as_ref()
            .map(|report| writer(report, &path))
    });
    let Some(result) = result else {
        set_results("The scan report is no longer available.");
        return;
    };
    match result {
        Ok(()) => match config::log_action("report-export", &path, "written") {
            Ok(()) => set_results(&format!("Report saved to:\r\n{}", path.display())),
            Err(error) => set_results(&format!(
                "Report saved to {}, but action logging failed:\r\n{error}",
                path.display()
            )),
        },
        Err(error) => set_results(&format!("Could not save report:\r\n{error}")),
    }
}

// SAFETY: The save dialog is called on the GUI thread with a valid owner window and buffers
// that remain alive until the synchronous Windows API call returns.
unsafe fn choose_save_path(title: &str, extension: &str, default_name: &str) -> Option<PathBuf> {
    let filter = wide_multi(&[
        &format!("{} files", extension.to_uppercase()),
        &format!("*.{extension}"),
        "All files",
        "*.*",
    ]);
    let title = wide(title);
    let default_extension = wide(extension);
    let mut file_name = wide(default_name);
    file_name.resize(32_768, 0);
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: main_window(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file_name.as_mut_ptr(),
        nMaxFile: file_name.len() as u32,
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        lpstrDefExt: default_extension.as_ptr(),
        ..Default::default()
    };
    if GetSaveFileNameW(&mut dialog) != 0 {
        let end = file_name.iter().position(|&unit| unit == 0).unwrap_or(0);
        Some(PathBuf::from(OsString::from_wide(&file_name[..end])))
    } else {
        let error = CommDlgExtendedError();
        if error != 0 {
            set_results(&format!(
                "The Save dialog failed (Windows dialog error {error})."
            ));
        }
        None
    }
}

// SAFETY: The shell dialog buffers and owner window remain valid for each synchronous call.
pub(super) unsafe fn browse_for_folder() {
    let title = wide("Select a folder to scan");
    let mut display_name = vec![0_u16; 260];
    let info = BROWSEINFOW {
        hwndOwner: main_window(),
        pidlRoot: null_mut(),
        pszDisplayName: display_name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: None,
        lParam: 0,
        iImage: 0,
    };
    let item = SHBrowseForFolderW(&info);
    if item.is_null() {
        return;
    }
    let mut selected_path = vec![0_u16; 32_768];
    let found = SHGetPathFromIDListW(item, selected_path.as_mut_ptr()) != 0;
    ILFree(item);
    if found {
        let end = selected_path
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(0);
        set_control_text(
            path_edit(),
            &OsString::from_wide(&selected_path[..end]).to_string_lossy(),
        );
    } else {
        set_results("Windows could not read the selected folder path.");
    }
}

// SAFETY: Invoked on the GUI thread; settings controls are alive and owned by this window.
pub(super) unsafe fn save_settings() {
    let max_depth = match control_text(depth_edit()).trim() {
        "" => None,
        value => match value.parse::<usize>() {
            Ok(depth) => Some(depth),
            Err(_) => {
                set_results("Max depth must be a non-negative whole number, or left blank.");
                return;
            }
        },
    };
    let mut settings = read_settings_or_default();
    settings.max_depth = max_depth;
    settings.no_registry = !is_checked(registry_check());
    settings.include_registry = is_checked(registry_check());
    settings.debug = is_checked(debug_check());
    let path = config::default_config_path();
    if let Err(error) = config::log_action("save-config", &path, "requested") {
        set_results(&format!("Could not record settings change:\r\n{error}"));
        return;
    }
    match config::save_config(&path, &settings) {
        Ok(()) => set_results(&format!("Settings saved to:\r\n{}", path.display())),
        Err(error) => set_results(&format!("Could not save settings:\r\n{error}")),
    }
}

// SAFETY: MessageBoxW uses the current GUI window as owner on the GUI thread.
pub(super) unsafe fn show_about() {
    let message = format!(
        "Mouse+ {}\r\nFind what's broken. Change nothing.\r\n\r\nA read-only filesystem scanner with optional Windows uninstall-registry checks.\r\n\r\nConfig: {}\r\nData: {}",
        env!("CARGO_PKG_VERSION"),
        config::default_config_path().display(),
        config::data_dir().display()
    );
    show_message(&message, "About Mouse+", MB_OK | MB_ICONINFORMATION);
}

// SAFETY: MessageBoxW uses the current GUI window as owner on the GUI thread.
pub(super) unsafe fn view_settings() {
    let path = config::default_config_path();
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            "No saved settings file exists yet.".to_string()
        }
        Err(error) => {
            set_results(&format!("Could not read settings:\r\n{error}"));
            return;
        }
    };
    let message = format!(
        "Settings file:\r\n{}\r\n\r\nData folder:\r\n{}\r\n\r\nSaved values:\r\n{}",
        path.display(),
        config::data_dir().display(),
        contents
    );
    show_message(&message, "Mouse+ Settings", MB_OK | MB_ICONINFORMATION);
}

pub(super) fn read_settings_or_default() -> Config {
    let path = config::default_config_path();
    match config::load_config(&path) {
        Ok(settings) => settings,
        Err(error) => {
            // SAFETY: Called on the GUI thread.
            unsafe {
                show_error(&format!(
                    "Could not read settings in {}:\r\n{error}\r\n\r\nDefault settings will be used.",
                    path.display()
                ));
            }
            Config::default()
        }
    }
}
