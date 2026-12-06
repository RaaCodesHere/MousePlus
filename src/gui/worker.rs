use super::*;

// SAFETY: Called only on the GUI thread while its controls and window are live.
pub(super) unsafe fn process_worker_events(window: HWND) {
    let events = GUI_STATE.with(|state| {
        state
            .borrow()
            .worker_events
            .as_ref()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default()
    });
    for event in events {
        match event {
            GuiEvent::Progress { done, total } => {
                let position = done
                    .saturating_mul(1000)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(1000) as isize;
                SendMessageW(progress_bar(), PBM_SETPOS, position as usize, 0);
                set_results(&format!("Scanning files... {done} of {total}"));
            }
            GuiEvent::Completed(report) => {
                let mut output = format_report(&report);
                if report.cancelled {
                    output.push_str(
                        "\r\n\r\nScan cancelled; displayed results may be incomplete.",
                    );
                }
                GUI_STATE.with(|state| {
                    let mut state = state.borrow_mut();
                    state.last_report = Some(report);
                    state.selected_files.clear();
                    state.current_page = 0;
                    state.cancellation = None;
                    state.worker_events = None;
                });
                EnableWindow(GetDlgItem(window, SCAN_ID as i32), 1);
                EnableWindow(GetDlgItem(window, CANCEL_ID as i32), 0);
                show_current_category();
                set_results(&output);
            }
        }
    }
}

// SAFETY: Invoked by the GUI thread while the edit controls and main window live.
pub(super) unsafe fn scan_selected_path() {
    let path = PathBuf::from(control_text(path_edit()));
    if !path.is_dir() {
        set_results(&format!(
            "The selected path is not a folder or cannot be accessed:\r\n{}",
            path.display()
        ));
        return;
    }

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
    let no_registry = !is_checked(registry_check());
    let debug = is_checked(debug_check());
    let settings = read_settings_or_default();

    let cancellation = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    GUI_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.cancellation = Some(Arc::clone(&cancellation));
        state.worker_events = Some(receiver);
    });
    EnableWindow(GetDlgItem(main_window(), SCAN_ID as i32), 0);
    EnableWindow(GetDlgItem(main_window(), CANCEL_ID as i32), 1);
    SendMessageW(progress_bar(), PBM_SETPOS, 0, 0);
    set_results("Scanning in the background... The window remains responsive.");
    UpdateWindow(results_edit());

    let window = main_window() as usize;
    std::thread::spawn(move || {
        let mut start_log_error = None;
        let mut completion_log_error = None;
        let mut outcome = scan::run(
            ScanRequest {
                root: &path,
                config: &settings,
                max_depth,
                no_registry,
                log_cancellation: false,
            },
            &cancellation,
            |done, total| {
                if (done % 32 == 0 || done == total)
                    && sender.send(GuiEvent::Progress { done, total }).is_ok()
                {
                    // SAFETY: HWND is an opaque system handle and this async message
                    // carries no pointers or borrowed data across threads.
                    unsafe {
                        PostMessageW(window as HWND, SCAN_PROGRESS_MESSAGE, 0, 0);
                    }
                }
            },
            |report, issue| {
                match issue {
                    ScanIssue::Scanner(_) => append_scan_issue(report, &path, issue),
                    ScanIssue::ActionLog { stage, source } => match stage {
                        ScanLogStage::Started => {
                            start_log_error = Some(source.to_string());
                        }
                        ScanLogStage::Completed => {
                            completion_log_error = Some(source.to_string());
                        }
                    },
                }
                ScanErrorAction::Continue
            },
            |report| {
                if debug {
                    let log_path = config::data_dir().join("mouse-plus.log");
                    if let Err(error) =
                        report::write_debug_log(&log_path, &path, report, max_depth, no_registry)
                    {
                        report.add_finding(crate::models::Finding::new(
                            crate::models::FindingKind::OtherIoError,
                            log_path.display().to_string(),
                            format!(
                                "Scan completed, but the debug log could not be written: {error}"
                            ),
                        ));
                    }
                }
            },
        );
        let mut report = outcome.report;
        if let Some(issue) = outcome.error.take() {
            append_scan_issue(&mut report, &path, &issue);
        }
        if let Some(error) = start_log_error {
            append_action_log_finding(&mut report, ScanLogStage::Started, &error);
        }
        if let Some(error) = completion_log_error {
            append_action_log_finding(&mut report, ScanLogStage::Completed, &error);
        }
        if sender.send(GuiEvent::Completed(report)).is_ok() {
            // SAFETY: HWND is an opaque system handle and this async message
            // carries no pointers or borrowed data across threads.
            unsafe {
                PostMessageW(window as HWND, SCAN_COMPLETE_MESSAGE, 0, 0);
            }
        }
    });
}

fn append_action_log_finding(report: &mut ScanReport, stage: ScanLogStage, error: &str) {
    let action = match stage {
        ScanLogStage::Started => "scan start",
        ScanLogStage::Completed => "scan completion",
    };
    report.add_finding(crate::models::Finding::new(
        crate::models::FindingKind::OtherIoError,
        config::action_log_path().display().to_string(),
        format!("Could not record the {action}: {error}"),
    ));
}

fn append_scan_issue(report: &mut ScanReport, root: &std::path::Path, issue: &ScanIssue) {
    let (path, detail) = match issue {
        ScanIssue::Scanner(error) => (root.display().to_string(), error.to_string()),
        ScanIssue::ActionLog { stage, source } => {
            let action = match stage {
                ScanLogStage::Started => "scan start",
                ScanLogStage::Completed => "scan completion",
            };
            (
                config::action_log_path().display().to_string(),
                format!("Could not record the {action}: {source}"),
            )
        }
    };
    report.add_finding(crate::models::Finding::new(
        crate::models::FindingKind::OtherIoError,
        path,
        detail,
    ));
}

// SAFETY: Invoked on the GUI thread; cancellation is shared atomically with the worker.
pub(super) unsafe fn cancel_scan() {
    let cancellation = GUI_STATE.with(|state| state.borrow().cancellation.clone());
    if let Some(cancellation) = cancellation {
        cancellation.store(true, Ordering::Relaxed);
        set_results("Cancellation requested. Finishing the current file...");
    }
}
