use super::*;

// SAFETY: Invoked during WM_CREATE on the GUI thread; each child is owned by `window`.
pub(super) unsafe fn create_controls(window: HWND) {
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
pub(super) unsafe fn create_control(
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
