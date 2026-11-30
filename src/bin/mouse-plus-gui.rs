#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    mouse_plus::install_crash_log_hook();
    mouse_plus::gui::run();
}
