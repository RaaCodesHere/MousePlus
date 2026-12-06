//! Native Windows GUI for browsing scan categories and reviewing reports.

#[cfg(windows)]
mod windows_gui {
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, SetBkColor, SetTextColor, UpdateWindow, HBRUSH, HDC,
        HGDIOBJ,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows_sys::Win32::UI::Controls::{
        InitCommonControlsEx, BST_CHECKED, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, PBM_SETPOS,
        PBM_SETRANGE32,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::Shell::{
        ILFree, SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use crate::config::{self, Config};
    use crate::models::{ScanCategory, ScanReport};
    use crate::report;
    use crate::scan::{self, ScanErrorAction, ScanIssue, ScanLogStage, ScanRequest};

    const PATH_ID: usize = 1001;
    const DEPTH_ID: usize = 1002;
    const REGISTRY_ID: usize = 1003;
    const DEBUG_ID: usize = 1004;
    const SCAN_ID: usize = 1005;
    const SAVE_SETTINGS_ID: usize = 1006;
    const ABOUT_ID: usize = 1007;
    const CLEAN_ID: usize = 1008;
    const UNINSTALL_ID: usize = 1009;
    const JSON_ID: usize = 1010;
    const CSV_ID: usize = 1011;
    const RESULTS_ID: usize = 1012;
    const VIEW_SETTINGS_ID: usize = 1014;
    const LARGE_FILES_ID: usize = 1015;
    const DUPLICATES_ID: usize = 1016;
    const JUNK_TEMP_ID: usize = 1017;
    const CANCEL_ID: usize = 1018;
    const CLEAN_SELECTED_ID: usize = 1019;
    const PREVIOUS_PAGE_ID: usize = 1020;
    const NEXT_PAGE_ID: usize = 1021;
    const REGISTRY_TAB_ID: usize = 1022;
    const HTML_ID: usize = 1023;
    const FILE_ROW_FIRST_ID: usize = 2000;
    const SCAN_PROGRESS_MESSAGE: u32 = WM_APP + 1;
    const SCAN_COMPLETE_MESSAGE: u32 = WM_APP + 2;
    const CLASS_NAME: &str = "MousePlusClassicWindow";
    const MAX_VISIBLE_FILES: usize = 10;

    struct GuiState {
        main_window: HWND,
        path_edit: HWND,
        depth_edit: HWND,
        registry_check: HWND,
        debug_check: HWND,
        results_edit: HWND,
        progress_bar: HWND,
        last_report: Option<ScanReport>,
        background_brush: HBRUSH,
        edit_brush: HBRUSH,
        file_checkboxes: Vec<(HWND, usize)>,
        selected_files: Vec<usize>,
        active_category: Option<ScanCategory>,
        current_page: usize,
        cancellation: Option<Arc<AtomicBool>>,
        worker_events: Option<Receiver<GuiEvent>>,
    }

    enum GuiEvent {
        Progress { done: usize, total: usize },
        Completed(ScanReport),
    }

    impl Default for GuiState {
        fn default() -> Self {
            Self {
                main_window: null_mut(),
                path_edit: null_mut(),
                depth_edit: null_mut(),
                registry_check: null_mut(),
                debug_check: null_mut(),
                results_edit: null_mut(),
                progress_bar: null_mut(),
                last_report: None,
                background_brush: null_mut(),
                edit_brush: null_mut(),
                file_checkboxes: Vec::new(),
                selected_files: Vec::new(),
                active_category: Some(ScanCategory::LargeFile),
                current_page: 0,
                cancellation: None,
                worker_events: None,
            }
        }
    }

    thread_local! {
        static GUI_STATE: RefCell<GuiState> = RefCell::new(GuiState::default());
    }

    pub fn run() {
        // SAFETY: This function owns the GUI thread; handles are stored in that
        // thread's state and are used only while the corresponding windows live.
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            let background_brush = CreateSolidBrush(rgb(32, 32, 32));
            let edit_brush = CreateSolidBrush(rgb(45, 45, 48));
            if background_brush.is_null() || edit_brush.is_null() {
                if !background_brush.is_null() {
                    DeleteObject(background_brush as HGDIOBJ);
                }
                if !edit_brush.is_null() {
                    DeleteObject(edit_brush as HGDIOBJ);
                }
                show_error("Could not initialize the Mouse+ window theme.");
                return;
            }
            let class_name = wide(CLASS_NAME);
            let window_class = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: background_brush,
                lpszMenuName: null_mut(),
                lpszClassName: class_name.as_ptr(),
            };

            if RegisterClassW(&window_class) == 0 {
                DeleteObject(background_brush as HGDIOBJ);
                DeleteObject(edit_brush as HGDIOBJ);
                show_error("Could not register the Mouse+ window.");
                return;
            }

            let title = wide("Mouse+ - Read-only Scanner");
            let window = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1000,
                700,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if window.is_null() {
                DeleteObject(background_brush as HGDIOBJ);
                DeleteObject(edit_brush as HGDIOBJ);
                show_error("Could not create the Mouse+ window.");
                return;
            }

            GUI_STATE.with(|state| {
                let mut state = state.borrow_mut();
                state.main_window = window;
                state.background_brush = background_brush;
                state.edit_brush = edit_brush;
            });
            ShowWindow(window, SW_SHOW);
            UpdateWindow(window);

            let mut message = std::mem::zeroed();
            loop {
                let result = GetMessageW(&mut message, null_mut(), 0, 0);
                if result <= 0 {
                    break;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            DeleteObject(background_brush as HGDIOBJ);
            DeleteObject(edit_brush as HGDIOBJ);
        }
    }

    // SAFETY: Windows invokes this callback with a valid window and message
    // parameters for its lifetime; owned control handles stay on the GUI thread.
    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_CREATE => {
                create_controls(window);
                0
            }
            WM_COMMAND => {
                match wparam & 0xffff {
                    SCAN_ID => scan_selected_path(),
                    BROWSE_ID => browse_for_folder(),
                    SAVE_SETTINGS_ID => save_settings(),
                    VIEW_SETTINGS_ID => view_settings(),
                    ABOUT_ID => show_about(),
                    CLEAN_ID => clean_logs(),
                    UNINSTALL_ID => uninstall_user_data(),
                    JSON_ID => export_report(true),
                    CSV_ID => export_report(false),
                    HTML_ID => export_report_format("html"),
                    REGISTRY_TAB_ID => show_registry_findings(),
                    LARGE_FILES_ID => show_category(ScanCategory::LargeFile),
                    DUPLICATES_ID => show_category(ScanCategory::Duplicate),
                    JUNK_TEMP_ID => show_category(ScanCategory::JunkTemp),
                    CANCEL_ID => cancel_scan(),
                    CLEAN_SELECTED_ID => clean_selected_files(),
                    PREVIOUS_PAGE_ID => {
                        GUI_STATE.with(|state| {
                            let mut state = state.borrow_mut();
                            state.current_page = state.current_page.saturating_sub(1);
                        });
                        show_current_category();
                    }
                    NEXT_PAGE_ID => {
                        GUI_STATE.with(|state| state.borrow_mut().current_page += 1);
                        show_current_category();
                    }
                    _ if lparam != 0 => update_file_selection(lparam as HWND),
                    _ => {}
                }
                0
            }
            SCAN_PROGRESS_MESSAGE => {
                process_worker_events(window);
                0
            }
            SCAN_COMPLETE_MESSAGE => {
                process_worker_events(window);
                0
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                let device_context = wparam as HDC;
                let (control_background, brush) = if message == WM_CTLCOLOREDIT {
                    (rgb(45, 45, 48), edit_brush())
                } else {
                    (rgb(32, 32, 32), background_brush())
                };
                SetTextColor(device_context, rgb(235, 235, 235));
                SetBkColor(device_context, control_background);
                brush as LRESULT
            }
            WM_DESTROY => {
                let cancellation = GUI_STATE.with(|state| {
                    let mut state = state.borrow_mut();
                    state.worker_events = None;
                    state.last_report = None;
                    state.cancellation.take()
                });
                if let Some(cancellation) = cancellation {
                    cancellation.store(true, Ordering::Relaxed);
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }

    // SAFETY: Called only on the GUI thread while its controls and window are live.
    unsafe fn process_worker_events(window: HWND) {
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

    // SAFETY: Invoked during WM_CREATE on the GUI thread; each child is owned by `window`.
    unsafe fn create_controls(window: HWND) {
        let common_controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        if InitCommonControlsEx(&common_controls) == 0 {
            show_error("Could not initialize the progress indicator.");
            return;
        }
        create_control(
            window,
            "STATIC",
            "Folder to scan:",
            WS_CHILD | WS_VISIBLE,
            (16, 18, 110, 22),
            0,
        );
        let path_edit = create_control(
            window,
            "EDIT",
            &std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| PathBuf::from("."))
                .display()
                .to_string(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            (128, 14, 600, 26),
            PATH_ID,
        );
        GUI_STATE.with(|state| state.borrow_mut().path_edit = path_edit);
        create_button(window, "Browse...", 744, 14, 110, 28, BROWSE_ID);

        create_control(
            window,
            "STATIC",
            "Max depth (blank = unlimited):",
            WS_CHILD | WS_VISIBLE,
            (16, 56, 190, 22),
            0,
        );
        let depth_edit = create_control(
            window,
            "EDIT",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            (206, 52, 70, 26),
            DEPTH_ID,
        );
        GUI_STATE.with(|state| state.borrow_mut().depth_edit = depth_edit);
        let registry_check = create_control(
            window,
            "BUTTON",
            "Include Windows uninstall registry scan",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            (298, 52, 300, 24),
            REGISTRY_ID,
        );
        GUI_STATE.with(|state| state.borrow_mut().registry_check = registry_check);
        let debug_check = create_control(
            window,
            "BUTTON",
            "Write debug log",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            (610, 52, 150, 24),
            DEBUG_ID,
        );
        GUI_STATE.with(|state| state.borrow_mut().debug_check = debug_check);
        create_button(window, "Scan", 770, 50, 84, 30, SCAN_ID);

        create_button(window, "Save Settings", 16, 94, 120, 30, SAVE_SETTINGS_ID);
        create_button(window, "View Settings", 146, 94, 120, 30, VIEW_SETTINGS_ID);
        create_button(window, "About", 276, 94, 80, 30, ABOUT_ID);
        create_button(window, "Clean Logs", 366, 94, 100, 30, CLEAN_ID);
        create_button(window, "Remove User Data", 476, 94, 135, 30, UNINSTALL_ID);
        create_button(window, "Save JSON...", 621, 94, 110, 30, JSON_ID);
        create_button(window, "Save CSV...", 741, 94, 110, 30, CSV_ID);
        create_button(window, "Save HTML...", 861, 94, 100, 30, HTML_ID);

        create_button(window, "Large Files", 16, 140, 135, 30, LARGE_FILES_ID);
        create_button(window, "Duplicates", 158, 140, 135, 30, DUPLICATES_ID);
        create_button(window, "Junk and Temp", 300, 140, 145, 30, JUNK_TEMP_ID);
        create_button(window, "Registry", 454, 140, 105, 30, REGISTRY_TAB_ID);
        create_button(window, "Cancel scan", 570, 140, 135, 30, CANCEL_ID);
        create_button(
            window,
            "Clean selected",
            710,
            140,
            194,
            30,
            CLEAN_SELECTED_ID,
        );
        EnableWindow(GetDlgItem(window, CANCEL_ID as i32), 0);
        create_button(window, "Previous", 16, 422, 90, 26, PREVIOUS_PAGE_ID);
        create_button(window, "Next", 112, 422, 90, 26, NEXT_PAGE_ID);

        create_control(
            window,
            "STATIC",
            "Files in the selected category (select items to clean):",
            WS_CHILD | WS_VISIBLE,
            (16, 178, 600, 22),
            0,
        );
        let results_edit = create_control(
            window,
            "EDIT",
            "Choose a folder and click Scan. Scanned files and registry entries are never modified.",
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | ES_MULTILINE as u32
                | ES_AUTOVSCROLL as u32
                | ES_READONLY as u32
                | WS_VSCROLL,
            (16, 455, 838, 175),
            RESULTS_ID,
        );
        GUI_STATE.with(|state| state.borrow_mut().results_edit = results_edit);
        let progress_bar = create_control(
            window,
            "msctls_progress32",
            "",
            WS_CHILD | WS_VISIBLE,
            (16, 640, 838, 18),
            0,
        );
        GUI_STATE.with(|state| state.borrow_mut().progress_bar = progress_bar);
        SendMessageW(progress_bar, PBM_SETRANGE32, 0, 1000);

        let settings = read_settings_or_default();
        if let Some(depth) = settings.max_depth {
            set_control_text(depth_edit, &depth.to_string());
        }
        set_checked(
            registry_check,
            settings.include_registry && !settings.no_registry,
        );
        set_checked(debug_check, settings.debug);
    }

    const BROWSE_ID: usize = 1013;

    // SAFETY: `parent` is a live Mouse+ window and the created control is its child.
    unsafe fn create_button(
        parent: HWND,
        text: &str,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        id: usize,
    ) -> HWND {
        create_control(
            parent,
            "BUTTON",
            text,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            (x, y, width, height),
            id,
        )
    }

    // SAFETY: `parent` is a live window; all UTF-16 buffers live through CreateWindowExW.
    unsafe fn create_control(
        parent: HWND,
        class: &str,
        text: &str,
        style: u32,
        bounds: (i32, i32, i32, i32),
        id: usize,
    ) -> HWND {
        let (x, y, width, height) = bounds;
        let class = wide(class);
        let text = wide(text);
        CreateWindowExW(
            if style & WS_BORDER != 0 {
                WS_EX_CLIENTEDGE
            } else {
                0
            },
            class.as_ptr(),
            text.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            parent,
            id as _,
            GetModuleHandleW(null_mut()),
            null_mut(),
        )
    }

    // SAFETY: Invoked by the GUI thread while the edit controls and main window live.
    unsafe fn scan_selected_path() {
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
                append_action_log_finding(
                    &mut report,
                    ScanLogStage::Started,
                    &error,
                );
            }
            if let Some(error) = completion_log_error {
                append_action_log_finding(
                    &mut report,
                    ScanLogStage::Completed,
                    &error,
                );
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
    unsafe fn cancel_scan() {
        let cancellation = GUI_STATE.with(|state| state.borrow().cancellation.clone());
        if let Some(cancellation) = cancellation {
            cancellation.store(true, Ordering::Relaxed);
            set_results("Cancellation requested. Finishing the current file...");
        }
    }

    // SAFETY: Called on the GUI thread; all control handles and report access stay thread-local.
    unsafe fn show_category(category: ScanCategory) {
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
    unsafe fn update_file_selection(checkbox: HWND) {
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
    unsafe fn show_current_category() {
        let category = GUI_STATE.with(|state| state.borrow().active_category);
        if let Some(category) = category {
            show_category(category);
        }
    }

    // SAFETY: Called on the GUI thread; report data is borrowed only from its thread-local owner.
    unsafe fn show_registry_findings() {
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
            set_results(
                "No registry findings. Registry values are read-only and were not changed.",
            );
        } else {
            set_results(&format!(
                "Registry findings (read-only):\r\n\r\n{}",
                findings.join("\r\n\r\n")
            ));
        }
    }

    // SAFETY: Called on the GUI thread; selected indices and report paths are read from GUI_STATE.
    unsafe fn clean_selected_files() {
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

    fn format_size(bytes: u64) -> String {
        const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
        let mut size = bytes as f64;
        let mut unit = 0;
        while size >= 1024.0 && unit < UNITS.len() - 1 {
            size /= 1024.0;
            unit += 1;
        }
        format!("{size:.1} {}", UNITS[unit])
    }

    fn format_report(report: &ScanReport) -> String {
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

    // SAFETY: Invoked on the GUI thread while the report and controls are owned by GUI_STATE.
    unsafe fn export_report(as_json: bool) {
        export_report_format(if as_json { "json" } else { "csv" });
    }

    // SAFETY: Invoked on the GUI thread; Win32 dialog handles remain valid for the call.
    unsafe fn export_report_format(format: &str) {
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
    unsafe fn choose_save_path(
        title: &str,
        extension: &str,
        default_name: &str,
    ) -> Option<PathBuf> {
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
    unsafe fn browse_for_folder() {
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
    unsafe fn save_settings() {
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
    unsafe fn show_about() {
        let message = format!(
            "Mouse+ {}\r\nFind what's broken. Change nothing.\r\n\r\nA read-only filesystem scanner with optional Windows uninstall-registry checks.\r\n\r\nConfig: {}\r\nData: {}",
            env!("CARGO_PKG_VERSION"),
            config::default_config_path().display(),
            config::data_dir().display()
        );
        show_message(&message, "About Mouse+", MB_OK | MB_ICONINFORMATION);
    }

    // SAFETY: MessageBoxW uses the current GUI window as owner on the GUI thread.
    unsafe fn view_settings() {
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

    // SAFETY: Invoked on the GUI thread while the owner window remains valid.
    unsafe fn clean_logs() {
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
    unsafe fn uninstall_user_data() {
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

    fn read_settings_or_default() -> Config {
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

    // SAFETY: The caller passes a live edit control owned by the current window.
    unsafe fn control_text(control: HWND) -> String {
        let length = GetWindowTextLengthW(control).max(0) as usize;
        let mut text = vec![0_u16; length + 1];
        GetWindowTextW(control, text.as_mut_ptr(), text.len() as i32);
        OsString::from_wide(&text[..length])
            .to_string_lossy()
            .into_owned()
    }

    // SAFETY: The caller passes a live control owned by the current window; UTF-16 storage
    // remains alive until the synchronous SetWindowTextW call returns.
    unsafe fn set_control_text(control: HWND, text: &str) {
        let text = wide(text);
        SetWindowTextW(control, text.as_ptr());
    }

    // SAFETY: Called on the GUI thread while the results edit control is live.
    unsafe fn set_results(text: &str) {
        set_control_text(results_edit(), text);
    }

    // SAFETY: The caller passes a live button control owned by the current window.
    unsafe fn set_checked(control: HWND, checked: bool) {
        SendMessageW(
            control,
            BM_SETCHECK,
            if checked { BST_CHECKED as usize } else { 0 },
            0,
        );
    }

    // SAFETY: The caller passes a live button control owned by the current window.
    unsafe fn is_checked(control: HWND) -> bool {
        SendMessageW(control, BM_GETCHECK, 0, 0) == BST_CHECKED as isize
    }

    // SAFETY: Called on the GUI thread; MessageBoxW uses the current window as owner.
    unsafe fn show_error(message: &str) {
        show_message(message, "Mouse+", MB_ICONERROR | MB_OK);
    }

    // SAFETY: The UTF-16 buffers remain alive for the synchronous MessageBoxW call.
    unsafe fn show_message(message: &str, title: &str, flags: MESSAGEBOX_STYLE) -> i32 {
        let message = wide(message);
        let title = wide(title);
        MessageBoxW(main_window(), message.as_ptr(), title.as_ptr(), flags)
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_multi(parts: &[&str]) -> Vec<u16> {
        let mut result = Vec::new();
        for part in parts {
            result.extend(part.encode_utf16());
            result.push(0);
        }
        result.push(0);
        result
    }

    fn rgb(red: u8, green: u8, blue: u8) -> u32 {
        u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16)
    }

    fn main_window() -> HWND {
        GUI_STATE.with(|state| state.borrow().main_window)
    }

    fn path_edit() -> HWND {
        GUI_STATE.with(|state| state.borrow().path_edit)
    }

    fn depth_edit() -> HWND {
        GUI_STATE.with(|state| state.borrow().depth_edit)
    }

    fn registry_check() -> HWND {
        GUI_STATE.with(|state| state.borrow().registry_check)
    }

    fn debug_check() -> HWND {
        GUI_STATE.with(|state| state.borrow().debug_check)
    }

    fn results_edit() -> HWND {
        GUI_STATE.with(|state| state.borrow().results_edit)
    }

    fn progress_bar() -> HWND {
        GUI_STATE.with(|state| state.borrow().progress_bar)
    }

    fn background_brush() -> HBRUSH {
        GUI_STATE.with(|state| state.borrow().background_brush)
    }

    fn edit_brush() -> HBRUSH {
        GUI_STATE.with(|state| state.borrow().edit_brush)
    }
}

/// Opens the native GUI window, or reports that this build is not on Windows.
pub fn run() {
    #[cfg(windows)]
    windows_gui::run();
    #[cfg(not(windows))]
    eprintln!("Mouse+ GUI is available on Windows only.");
}
