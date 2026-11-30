fn main() -> anyhow::Result<()> {
    mouse_plus::install_crash_log_hook();
    mouse_plus::cli::run()
}
