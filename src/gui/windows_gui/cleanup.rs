use super::*;

// SAFETY: Invoked on the GUI thread while the owner window remains valid.
pub(super) unsafe fn clean_selected_files() {
    let selection = GUI_STATE.with(|state| {
        let state = state.borrow();
        state.last_report.as_ref().map(|report| {
            let selected = state
                .selected_files
                .iter()
                .filter_map(|index| report.files.get(*index))
                .map(|file| file.path.clone())
                .collect::<Vec<_>>();
            (report.root.clone(), selected)
        })
    });
    let Some((root, selected)) = selection else {
        set_results("Run a scan before selecting files to clean.");
        return;
    };
    if selected.is_empty() {
        set_results("Select one or more files in the category list first.");
        return;
    }
    let preview = match config::clean_selected(&root, &selected, false) {
        Ok(preview) => preview,
        Err(error) => {
            set_results(&format!("Cleanup preview failed:\r\n{error}"));
            return;
        }
    };
    let total_bytes = preview.iter().map(|action| action.size_bytes).sum::<u64>();
    let paths = preview
        .iter()
        .map(|action| action.path.display().to_string())
        .collect::<Vec<_>>()
        .join("\r\n");
    let prompt = format!(
        "Review cleanup preview: {} file(s), {}.\r\n\r\n{}\r\n\r\nDelete these files?",
        preview.len(),
        format_size(total_bytes),
        paths
    );
    if show_message(
        &prompt,
        "Confirm file cleanup",
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    ) != IDYES
    {
        return;
    }
    match config::clean_selected(&root, &selected, true) {
        Ok(actions) => {
            let count = actions.len();
            GUI_STATE.with(|state| state.borrow_mut().selected_files.clear());
            show_current_category();
            set_results(&format!("Removed {count} selected file(s)."));
        }
        Err(error) => set_results(&format!("Cleanup failed:\r\n{error}")),
    }
}

// SAFETY: Invoked on the GUI thread while the owner window remains valid.
pub(super) unsafe fn clean_logs() {
    let response = show_message(
        "Remove Mouse+ debug and crash logs?",
        "Confirm log cleanup",
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    );
    if response != IDYES {
        return;
    }
    match config::clean_logs() {
        Ok(removed) if removed.is_empty() => set_results("No Mouse+ log files were found."),
        Ok(removed) => set_results(&format!(
            "Removed log files:\r\n{}",
            removed
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("\r\n")
        )),
        Err(error) => set_results(&format!("Could not clean Mouse+ logs:\r\n{error}")),
    }
}

// SAFETY: Invoked on the GUI thread while the owner window remains valid.
pub(super) unsafe fn uninstall_user_data() {
    let data_dir = config::data_dir();
    let response = show_message(
        &format!(
            "This removes Mouse+ configuration and application data from:\r\n{}\r\n{}\r\n\r\nThe action log and application executable will remain. Continue?",
            config::config_dir().display(),
            data_dir.display()
        ),
        "Confirm user-data removal",
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    );
    if response != IDYES {
        return;
    }
    match config::remove_user_data() {
        Ok(true) => set_results(&format!(
            "Removed Mouse+ configuration and application data from:\r\n{}\r\n{}",
            config::config_dir().display(),
            data_dir.display()
        )),
        Ok(false) => set_results(&format!(
            "No Mouse+ configuration or user data found at:\r\n{}\r\n{}",
            config::config_dir().display(),
            data_dir.display()
        )),
        Err(error) => set_results(&format!("Could not remove Mouse+ user data:\r\n{error}")),
    }
}
