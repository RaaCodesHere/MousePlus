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

    #[path = "../results.rs"]
    mod results;
    #[path = "../controls.rs"]
    mod controls;
    #[path = "../cleanup.rs"]
    mod cleanup;
    #[path = "../dialogs.rs"]
    mod dialogs;
    use cleanup::{clean_logs, clean_selected_files, uninstall_user_data};
    use controls::{create_control, create_controls};
    use dialogs::{
        browse_for_folder, export_report, export_report_format, read_settings_or_default,
        save_settings, show_about, view_settings,
    };
    use results::{
        format_report, format_size, show_category, show_current_category, show_registry_findings,
        update_file_selection,
    };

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

    const BROWSE_ID: usize = 1013;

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
