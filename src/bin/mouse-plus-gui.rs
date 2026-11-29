#![cfg_attr(windows, windows_subsystem = "windows")]

#[path = "../models.rs"]
mod models;
#[path = "../registry/mod.rs"]
mod registry;
#[path = "../scanner/mod.rs"]
mod scanner;

#[cfg(windows)]
mod windows_gui {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr::null_mut;
    use std::time::Instant;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{UpdateWindow, COLOR_WINDOW};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::BST_CHECKED;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use crate::models::ScanReport;

    const PATH_ID: usize = 1001;
    const REGISTRY_ID: usize = 1002;
    const SCAN_ID: usize = 1003;
    const RESULTS_ID: usize = 1004;
    const CLASS_NAME: &str = "MousePlusClassicWindow";

    static mut PATH_EDIT: HWND = null_mut();
    static mut REGISTRY_CHECK: HWND = null_mut();
    static mut RESULTS_EDIT: HWND = null_mut();

    pub fn run() {
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            let class_name = wide(CLASS_NAME);
            let window_class = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as _,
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
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                760,
                560,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if window.is_null() {
                show_error("Could not create the Mouse+ window.");
                return;
            }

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
            WM_COMMAND if (wparam & 0xffff) as usize == SCAN_ID => {
                scan_selected_path();
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }

    unsafe fn create_controls(window: HWND) {
        create_control(
            window,
            "STATIC",
            "Folder to scan:",
            WS_CHILD | WS_VISIBLE,
            16,
            18,
            110,
            22,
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
            128,
            14,
            460,
            26,
            PATH_ID,
        );
        create_control(
            window,
            "BUTTON",
            "Scan",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            604,
            14,
            120,
            28,
            SCAN_ID,
        );
        REGISTRY_CHECK = create_control(
            window,
            "BUTTON",
            "Include Windows uninstall registry scan",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            128,
            50,
            360,
            24,
            REGISTRY_ID,
        );
        SendMessageW(REGISTRY_CHECK, BM_SETCHECK, BST_CHECKED as usize, 0);
        create_control(
            window,
            "STATIC",
            "Results:",
            WS_CHILD | WS_VISIBLE,
            16,
            88,
            100,
            22,
            0,
        );
        RESULTS_EDIT = create_control(
            window,
            "EDIT",
            "Choose a folder and click Scan. Mouse+ only reads file metadata and probes files; it does not change files or registry entries.",
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | ES_MULTILINE as u32
                | ES_AUTOVSCROLL as u32
                | ES_READONLY as u32
                | WS_VSCROLL,
            16,
            112,
            708,
            392,
            RESULTS_ID,
        );
    }

    unsafe fn create_control(
        parent: HWND,
        class: &str,
        text: &str,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        id: usize,
    ) -> HWND {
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
        let length = GetWindowTextLengthW(PATH_EDIT);
        let mut path_text = vec![0_u16; length as usize + 1];
        GetWindowTextW(PATH_EDIT, path_text.as_mut_ptr(), path_text.len() as i32);
        let path = PathBuf::from(OsString::from_wide(&path_text[..length as usize]));

        if !path.is_dir() {
            set_results(&format!(
                "The selected path is not a folder or cannot be accessed:\r\n{}",
                path.display()
            ));
            return;
        }

        set_results("Scanning... Please wait.");
        let started = Instant::now();
        let mut report = ScanReport::new(path.clone());
        crate::scanner::scan_directory(&path, None, &mut report);
        if SendMessageW(REGISTRY_CHECK, BM_GETCHECK, 0, 0) == BST_CHECKED as isize {
            crate::registry::scan(&mut report);
        }
        report.elapsed_seconds = started.elapsed().as_secs_f64();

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
        output.push_str("\r\n\r\nNo files or registry entries were changed.");
        set_results(&output);
    }

    unsafe fn set_results(text: &str) {
        let text = wide(text);
        SetWindowTextW(RESULTS_EDIT, text.as_ptr());
    }

    unsafe fn show_error(message: &str) {
        let message = wide(message);
        let title = wide("Mouse+");
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR | MB_OK,
        );
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(windows)]
fn main() {
    windows_gui::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Mouse+ GUI is available on Windows only.");
}
