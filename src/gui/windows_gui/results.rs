use super::*;

// SAFETY: Called on the GUI thread; all control handles and report access stay thread-local.
pub(super) unsafe fn show_category(category: ScanCategory) {
    EnableWindow(
        GetDlgItem(main_window(), CLEAN_SELECTED_ID as i32),
        GUI_STATE.with(|state| state.borrow().last_report.is_some()) as i32,
    );
    let old_controls = GUI_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.active_category != Some(category) {
            state.current_page = 0;
        }
        state.active_category = Some(category);
        std::mem::take(&mut state.file_checkboxes)
    });
    for (checkbox, _) in old_controls {
        DestroyWindow(checkbox);
    }
    let matching = GUI_STATE.with(|state| {
        state.borrow().last_report.as_ref().map(|report| {
            report
                .files
                .iter()
                .enumerate()
                .filter(|(_, file)| file.categories.contains(&category))
                .map(|(index, file)| (index, file.size_bytes, file.path.clone()))
                .collect::<Vec<_>>()
        })
    });
    let Some(matching) = matching else {
        return;
    };
    if matching.is_empty() {
        GUI_STATE.with(|state| state.borrow_mut().current_page = 0);
        set_control_text(
            results_edit(),
            &format!("No {} were found.", category.as_str().to_lowercase()),
        );
        return;
    }
    let page_count = matching.len().div_ceil(MAX_VISIBLE_FILES);
    let current_page = GUI_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.current_page = state.current_page.min(page_count.saturating_sub(1));
        state.current_page
    });
    let start = current_page * MAX_VISIBLE_FILES;
    for (row, (index, size_bytes, path)) in matching
        .iter()
        .skip(start)
        .take(MAX_VISIBLE_FILES)
        .enumerate()
    {
        let text = format!("{}  {}", format_size(*size_bytes), path.display());
        let checkbox = create_control(
            main_window(),
            "BUTTON",
            &text,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            (20, 202 + row as i32 * 24, 820, 22),
            FILE_ROW_FIRST_ID + row,
        );
        let is_selected = GUI_STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.file_checkboxes.push((checkbox, *index));
            state.selected_files.contains(index)
        });
        set_checked(checkbox, is_selected);
    }
    EnableWindow(
        GetDlgItem(main_window(), PREVIOUS_PAGE_ID as i32),
        (current_page > 0) as i32,
    );
    EnableWindow(
        GetDlgItem(main_window(), NEXT_PAGE_ID as i32),
        (current_page + 1 < page_count) as i32,
    );
    let selected_count = GUI_STATE.with(|state| state.borrow().selected_files.len());
    set_control_text(
        results_edit(),
        &format!(
            "{} matching file(s), page {} of {}. {} file(s) selected for cleanup.",
            matching.len(),
            current_page + 1,
            page_count,
            selected_count
        ),
    );
}

// SAFETY: The control handle originates from this window's current checkbox list.
pub(super) unsafe fn update_file_selection(checkbox: HWND) {
    let selected_count = GUI_STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some((_, index)) = state
            .file_checkboxes
            .iter()
            .find(|(control, _)| *control == checkbox)
        else {
            return state.selected_files.len();
        };
        let index = *index;
        if is_checked(checkbox) {
            if !state.selected_files.contains(&index) {
                state.selected_files.push(index);
            }
        } else {
            state.selected_files.retain(|selected| *selected != index);
        }
        state.selected_files.len()
    });
    set_control_text(
        results_edit(),
        &format!("{selected_count} file(s) selected for cleanup."),
    );
}

// SAFETY: Called on the GUI thread while its controls remain valid.
pub(super) unsafe fn show_current_category() {
    let category = GUI_STATE.with(|state| state.borrow().active_category);
    if let Some(category) = category {
        show_category(category);
    }
}

// SAFETY: Called on the GUI thread; report data is borrowed only from its thread-local owner.
pub(super) unsafe fn show_registry_findings() {
    let old_controls =
        GUI_STATE.with(|state| std::mem::take(&mut state.borrow_mut().file_checkboxes));
    for (checkbox, _) in old_controls {
        DestroyWindow(checkbox);
    }
    EnableWindow(GetDlgItem(main_window(), PREVIOUS_PAGE_ID as i32), 0);
    EnableWindow(GetDlgItem(main_window(), NEXT_PAGE_ID as i32), 0);
    EnableWindow(GetDlgItem(main_window(), CLEAN_SELECTED_ID as i32), 0);
    let findings = GUI_STATE.with(|state| {
        state.borrow().last_report.as_ref().map(|report| {
            report
                .findings
                .iter()
                .filter(|finding| {
                    matches!(
                        finding.kind,
                        crate::models::FindingKind::MissingInstallLocation
                            | crate::models::FindingKind::RegistryAccess
                    )
                })
                .map(|finding| {
                    format!(
                        "[{}] {}\r\n{}",
                        finding.kind.as_str(),
                        finding.path,
                        finding.detail
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    let Some(findings) = findings else {
        set_results("Run a scan with registry checks enabled to view registry findings.");
        return;
    };
    if findings.is_empty() {
        set_results("No registry findings. Registry values are read-only and were not changed.");
    } else {
        set_results(&format!(
            "Registry findings (read-only):\r\n\r\n{}",
            findings.join("\r\n\r\n")
        ));
    }
}

pub(super) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

pub(super) fn format_report(report: &ScanReport) -> String {
    let mut output = format!(
        "Mouse+ Scan Summary\r\nFolder: {}\r\n\r\nFiles scanned: {}\r\nFolders scanned: {}\r\nSymlinks scanned: {}\r\nBroken symlinks: {}\r\nInaccessible items: {}\r\nMissing install locations: {}\r\nElapsed: {:.2} seconds\r\n\r\n",
        report.root.display(),
        report.counts.files_scanned,
        report.counts.folders_scanned,
        report.counts.symlinks_scanned,
        report.counts.broken_symlinks,
        report.counts.inaccessible_items,
        report.counts.missing_install_locations,
        report.elapsed_seconds,
    );

    if report.findings.is_empty() {
        output.push_str("No findings.");
    } else {
        output.push_str(&format!("Findings ({}):\r\n", report.findings.len()));
        for finding in &report.findings {
            output.push_str(&format!(
                "\r\n[{}] {}\r\n  {}\r\n  Next step: {}\r\n",
                finding.kind.as_str(),
                finding.path,
                finding.detail,
                finding.next_step
            ));
        }
    }
    output.push_str("\r\n\r\nScanned files and registry entries were not modified.");
    output
}
