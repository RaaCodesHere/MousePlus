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
    use std::sync::Arc;
    use std::time::Instant;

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
    use crate::{registry, report, scanner};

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
        file_checkboxes: Vec<(HWND, usize)>,
        selected_files: Vec<usize>,
        active_category: Option<ScanCategory>,
        current_page: usize,
        cancellation: Option<Arc<AtomicBool>>,
    }

    impl Default for GuiState {
        fn default() -> Self {
            Self {
                file_checkboxes: Vec::new(),
                selected_files: Vec::new(),
                active_category: Some(ScanCategory::LargeFile),
                current_page: 0,
                cancellation: None,
            }
        }
    }

    thread_local! {
        static GUI_STATE: RefCell<GuiState> = RefCell::new(GuiState::default());
    }

    static mut MAIN_WINDOW: HWND = null_mut();
    static mut PATH_EDIT: HWND = null_mut();
    static mut DEPTH_EDIT: HWND = null_mut();
    static mut REGISTRY_CHECK: HWND = null_mut();
    static mut DEBUG_CHECK: HWND = null_mut();
    static mut RESULTS_EDIT: HWND = null_mut();
    static mut PROGRESS_BAR: HWND = null_mut();
    static mut LAST_REPORT: *mut ScanReport = null_mut();
    static mut BACKGROUND_BRUSH: HBRUSH = null_mut();
    static mut EDIT_BRUSH: HBRUSH = null_mut();

    pub fn run() {
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            BACKGROUND_BRUSH = CreateSolidBrush(rgb(32, 32, 32));
            EDIT_BRUSH = CreateSolidBrush(rgb(45, 45, 48));
            if BACKGROUND_BRUSH.is_null() || EDIT_BRUSH.is_null() {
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
                hbrBackground: BACKGROUND_BRUSH,
                lpszMenuName: null_mut(),
                lpszClassName: class_name.as_ptr(),
            };

            if RegisterClassW(&window_class) == 0 {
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
                show_error("Could not create the Mouse+ window.");
                return;
            }

            MAIN_WINDOW = window;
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
            DeleteObject(BACKGROUND_BRUSH as HGDIOBJ);
            DeleteObject(EDIT_BRUSH as HGDIOBJ);
        }
    }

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
                let total = lparam.max(0) as usize;
                let position = wparam
                    .saturating_mul(1000)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(1000) as isize;
                SendMessageW(PROGRESS_BAR, PBM_SETPOS, position as usize, 0);
                let progress = format!("Scanning files... {} of {}", wparam, total);
                set_results(&progress);
                0
            }
            SCAN_COMPLETE_MESSAGE => {
                let report = Box::from_raw(lparam as *mut ScanReport);
                let mut output = format_report(&report);
                if report.cancelled {
                    output.push_str("\r\n\r\nScan cancelled; displayed results may be incomplete.");
                }
                replace_last_report(*report);
                GUI_STATE.with(|state| {
                    let mut state = state.borrow_mut();
                    state.selected_files.clear();
                    state.current_page = 0;
                    state.cancellation = None;
                });
                EnableWindow(GetDlgItem(window, SCAN_ID as i32), 1);
                EnableWindow(GetDlgItem(window, CANCEL_ID as i32), 0);
                show_current_category();
                set_results(&output);
                0
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                let device_context = wparam as HDC;
                let (control_background, brush) = if message == WM_CTLCOLOREDIT {
                    (rgb(45, 45, 48), EDIT_BRUSH)
                } else {
                    (rgb(32, 32, 32), BACKGROUND_BRUSH)
                };
                SetTextColor(device_context, rgb(235, 235, 235));
                SetBkColor(device_context, control_background);
                brush as LRESULT
            }
            WM_DESTROY => {
                if let Some(cancellation) =
                    GUI_STATE.with(|state| state.borrow_mut().cancellation.take())
                {
                    cancellation.store(true, Ordering::Relaxed);
                }
                if !LAST_REPORT.is_null() {
                    drop(Box::from_raw(LAST_REPORT));
                    LAST_REPORT = null_mut();
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }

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
        PATH_EDIT = create_control(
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
        create_button(window, "Browse...", 744, 14, 110, 28, BROWSE_ID);

        create_control(
            window,
            "STATIC",
            "Max depth (blank = unlimited):",
            WS_CHILD | WS_VISIBLE,
            (16, 56, 190, 22),
            0,
        );
        DEPTH_EDIT = create_control(
            window,
            "EDIT",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            (206, 52, 70, 26),
            DEPTH_ID,
        );
        REGISTRY_CHECK = create_control(
            window,
            "BUTTON",
            "Include Windows uninstall registry scan",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            (298, 52, 300, 24),
            REGISTRY_ID,
        );
        DEBUG_CHECK = create_control(
            window,
            "BUTTON",
            "Write debug log",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            (610, 52, 150, 24),
            DEBUG_ID,
        );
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
        RESULTS_EDIT = create_control(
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
        PROGRESS_BAR = create_control(
            window,
            "msctls_progress32",
            "",
            WS_CHILD | WS_VISIBLE,
            (16, 640, 838, 18),
            0,
        );
        SendMessageW(PROGRESS_BAR, PBM_SETRANGE32, 0, 1000);

        let settings = read_settings_or_default();
        if let Some(depth) = settings.max_depth {
            set_control_text(DEPTH_EDIT, &depth.to_string());
        }
        set_checked(
            REGISTRY_CHECK,
            settings.include_registry && !settings.no_registry,
        );
        set_checked(DEBUG_CHECK, settings.debug);
    }

    const BROWSE_ID: usize = 1013;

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

    unsafe fn scan_selected_path() {
        let path = PathBuf::from(control_text(PATH_EDIT));
        if !path.is_dir() {
            set_results(&format!(
                "The selected path is not a folder or cannot be accessed:\r\n{}",
                path.display()
            ));
            return;
        }

        let max_depth = match control_text(DEPTH_EDIT).trim() {
            "" => None,
            value => match value.parse::<usize>() {
                Ok(depth) => Some(depth),
                Err(_) => {
                    set_results("Max depth must be a non-negative whole number, or left blank.");
                    return;
                }
            },
        };
        let no_registry = !is_checked(REGISTRY_CHECK);
        let debug = is_checked(DEBUG_CHECK);

        let cancellation = Arc::new(AtomicBool::new(false));
        GUI_STATE.with(|state| state.borrow_mut().cancellation = Some(Arc::clone(&cancellation)));
        EnableWindow(GetDlgItem(MAIN_WINDOW, SCAN_ID as i32), 0);
        EnableWindow(GetDlgItem(MAIN_WINDOW, CANCEL_ID as i32), 1);
        SendMessageW(PROGRESS_BAR, PBM_SETPOS, 0, 0);
        set_results("Scanning in the background... The window remains responsive.");
        UpdateWindow(RESULTS_EDIT);

        let window = MAIN_WINDOW as usize;
        std::thread::spawn(move || {
            let started = Instant::now();
            let mut report = ScanReport::new(path.clone());
            let log_error = config::log_action("scan", &path, "started").err();
            let options = scanner::ScanOptions {
                max_depth,
                ..scanner::ScanOptions::default()
            };
            if let Err(error) = scanner::scan_directory_with_options(
                &path,
                &options,
                &cancellation,
                |done, total| {
                    if done % 32 == 0 || done == total {
                        PostMessageW(window as HWND, SCAN_PROGRESS_MESSAGE, done, total as LPARAM);
                    }
                },
                &mut report,
            ) {
                report.add_finding(crate::models::Finding::new(
                    crate::models::FindingKind::OtherIoError,
                    path.display().to_string(),
                    error.to_string(),
                ));
            }
            if !no_registry && !report.cancelled {
                registry::scan(&mut report);
            }
            report.elapsed_seconds = started.elapsed().as_secs_f64();
            if debug {
                let log_path = config::data_dir().join("mouse-plus.log");
                if let Err(error) =
                    report::write_debug_log(&log_path, &path, &report, max_depth, no_registry)
                {
                    report.add_finding(crate::models::Finding::new(
                        crate::models::FindingKind::OtherIoError,
                        log_path.display().to_string(),
                        format!("Scan completed, but the debug log could not be written: {error}"),
                    ));
                }
            }
            if let Some(error) = log_error {
                report.add_finding(crate::models::Finding::new(
                    crate::models::FindingKind::OtherIoError,
                    config::action_log_path().display().to_string(),
                    format!("Could not record the scan start: {error}"),
                ));
            }
            if let Err(error) = config::log_action("scan", &path, "completed") {
                report.add_finding(crate::models::Finding::new(
                    crate::models::FindingKind::OtherIoError,
                    config::action_log_path().display().to_string(),
                    format!("Could not record scan completion: {error}"),
                ));
            }
            let report = Box::into_raw(Box::new(report));
            if PostMessageW(window as HWND, SCAN_COMPLETE_MESSAGE, 0, report as LPARAM) == 0 {
                drop(Box::from_raw(report));
            }
        });
    }

    unsafe fn cancel_scan() {
        let cancellation = GUI_STATE.with(|state| state.borrow().cancellation.clone());
        if let Some(cancellation) = cancellation {
            cancellation.store(true, Ordering::Relaxed);
            set_results("Cancellation requested. Finishing the current file...");
        }
    }

    unsafe fn show_category(category: ScanCategory) {
        EnableWindow(
            GetDlgItem(MAIN_WINDOW, CLEAN_SELECTED_ID as i32),
            (!LAST_REPORT.is_null()) as i32,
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
        if LAST_REPORT.is_null() {
            return;
        }
        let matching: Vec<usize> = (*LAST_REPORT)
            .files
            .iter()
            .enumerate()
            .filter_map(|(index, file)| file.categories.contains(&category).then_some(index))
            .collect();
        if matching.is_empty() {
            GUI_STATE.with(|state| state.borrow_mut().current_page = 0);
            set_control_text(
                RESULTS_EDIT,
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
        for (row, index) in matching
            .iter()
            .skip(start)
            .take(MAX_VISIBLE_FILES)
            .enumerate()
        {
            let file = &(&(*LAST_REPORT).files)[*index];
            let text = format!("{}  {}", format_size(file.size_bytes), file.path.display());
            let checkbox = create_control(
                MAIN_WINDOW,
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
            GetDlgItem(MAIN_WINDOW, PREVIOUS_PAGE_ID as i32),
            (current_page > 0) as i32,
        );
        EnableWindow(
            GetDlgItem(MAIN_WINDOW, NEXT_PAGE_ID as i32),
            (current_page + 1 < page_count) as i32,
        );
        let selected_count = GUI_STATE.with(|state| state.borrow().selected_files.len());
        set_control_text(
            RESULTS_EDIT,
            &format!(
                "{} matching file(s), page {} of {}. {} file(s) selected for cleanup.",
                matching.len(),
                current_page + 1,
                page_count,
                selected_count
            ),
        );
    }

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
            RESULTS_EDIT,
            &format!("{selected_count} file(s) selected for cleanup."),
        );
    }

    unsafe fn show_current_category() {
        let category = GUI_STATE.with(|state| state.borrow().active_category);
        if let Some(category) = category {
            show_category(category);
        }
    }

    unsafe fn show_registry_findings() {
        let old_controls =
            GUI_STATE.with(|state| std::mem::take(&mut state.borrow_mut().file_checkboxes));
        for (checkbox, _) in old_controls {
            DestroyWindow(checkbox);
        }
        EnableWindow(GetDlgItem(MAIN_WINDOW, PREVIOUS_PAGE_ID as i32), 0);
        EnableWindow(GetDlgItem(MAIN_WINDOW, NEXT_PAGE_ID as i32), 0);
        EnableWindow(GetDlgItem(MAIN_WINDOW, CLEAN_SELECTED_ID as i32), 0);
        if LAST_REPORT.is_null() {
            set_results("Run a scan with registry checks enabled to view registry findings.");
            return;
        }
        let findings: Vec<String> = (*LAST_REPORT)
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
            .collect();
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

    unsafe fn clean_selected_files() {
        if LAST_REPORT.is_null() {
            set_results("Run a scan before selecting files to clean.");
            return;
        }
        let selected_indices = GUI_STATE.with(|state| state.borrow().selected_files.clone());
        let selected: Vec<PathBuf> = selected_indices
            .iter()
            .map(|index| (&(*LAST_REPORT).files)[*index].path.clone())
            .collect();
        if selected.is_empty() {
            set_results("Select one or more files in the category list first.");
            return;
        }
        let preview = match config::clean_selected(&(*LAST_REPORT).root, &selected, false) {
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
        match config::clean_selected(&(*LAST_REPORT).root, &selected, true) {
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

    unsafe fn export_report(as_json: bool) {
        export_report_format(if as_json { "json" } else { "csv" });
    }

    unsafe fn export_report_format(format: &str) {
        let report = LAST_REPORT;
        if report.is_null() {
            set_results("Run a scan before saving a report.");
            return;
        }
        let format_upper = format.to_uppercase();
        let title = format!("Save {format_upper} report");
        let default_name = format!("mouse-plus-report.{format}");
        let Some(path) = choose_save_path(&title, format, &default_name) else {
            return;
        };
        if let Err(error) = config::log_action("report-export", &path, "requested") {
            set_results(&format!("Could not record report export:\r\n{error}"));
            return;
        }
        let result = match format {
            "json" => report::write_json(&*report, &path),
            "csv" => report::write_csv(&*report, &path),
            "html" => report::write_html(&*report, &path),
            _ => {
                set_results("Unsupported report format.");
                return;
            }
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

    unsafe fn replace_last_report(report: ScanReport) {
        if !LAST_REPORT.is_null() {
            drop(Box::from_raw(LAST_REPORT));
        }
        LAST_REPORT = Box::into_raw(Box::new(report));
    }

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
            hwndOwner: MAIN_WINDOW,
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

    unsafe fn browse_for_folder() {
        let title = wide("Select a folder to scan");
        let mut display_name = vec![0_u16; 260];
        let info = BROWSEINFOW {
            hwndOwner: MAIN_WINDOW,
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
                PATH_EDIT,
                &OsString::from_wide(&selected_path[..end]).to_string_lossy(),
            );
        } else {
            set_results("Windows could not read the selected folder path.");
        }
    }

    unsafe fn save_settings() {
        let max_depth = match control_text(DEPTH_EDIT).trim() {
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
        settings.no_registry = !is_checked(REGISTRY_CHECK);
        settings.include_registry = is_checked(REGISTRY_CHECK);
        settings.debug = is_checked(DEBUG_CHECK);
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

    unsafe fn show_about() {
        let message = format!(
            "Mouse+ {}\r\nFind what's broken. Change nothing.\r\n\r\nA read-only filesystem scanner with optional Windows uninstall-registry checks.\r\n\r\nConfig: {}\r\nData: {}",
            env!("CARGO_PKG_VERSION"),
            config::default_config_path().display(),
            config::data_dir().display()
        );
        show_message(&message, "About Mouse+", MB_OK | MB_ICONINFORMATION);
    }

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
        match std::fs::read_to_string(&path) {
            Ok(content) => match toml::from_str(&content) {
                Ok(settings) => settings,
                Err(error) => {
                    unsafe {
                        show_error(&format!(
                            "Could not read settings in {}:\r\n{error}\r\n\r\nDefault settings will be used.",
                            path.display()
                        ));
                    }
                    Config::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(error) => {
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

    unsafe fn control_text(control: HWND) -> String {
        let length = GetWindowTextLengthW(control).max(0) as usize;
        let mut text = vec![0_u16; length + 1];
        GetWindowTextW(control, text.as_mut_ptr(), text.len() as i32);
        OsString::from_wide(&text[..length])
            .to_string_lossy()
            .into_owned()
    }

    unsafe fn set_control_text(control: HWND, text: &str) {
        let text = wide(text);
        SetWindowTextW(control, text.as_ptr());
    }

    unsafe fn set_results(text: &str) {
        set_control_text(RESULTS_EDIT, text);
    }

    unsafe fn set_checked(control: HWND, checked: bool) {
        SendMessageW(
            control,
            BM_SETCHECK,
            if checked { BST_CHECKED as usize } else { 0 },
            0,
        );
    }

    unsafe fn is_checked(control: HWND) -> bool {
        SendMessageW(control, BM_GETCHECK, 0, 0) == BST_CHECKED as isize
    }

    unsafe fn show_error(message: &str) {
        show_message(message, "Mouse+", MB_ICONERROR | MB_OK);
    }

    unsafe fn show_message(message: &str, title: &str, flags: MESSAGEBOX_STYLE) -> i32 {
        let message = wide(message);
        let title = wide(title);
        MessageBoxW(MAIN_WINDOW, message.as_ptr(), title.as_ptr(), flags)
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
}

/// Opens the native GUI window, or reports that this build is not on Windows.
pub fn run() {
    #[cfg(windows)]
    windows_gui::run();
    #[cfg(not(windows))]
    eprintln!("Mouse+ GUI is available on Windows only.");
}
