//! Open/save dialogs for .syx files (rfd).
//!
//! On Windows the app's thread runs COM multithreaded (WinRT MIDI needs
//! that), while the system file dialogs want a single-threaded apartment,
//! so there they run on a short-lived thread of their own.

use std::path::PathBuf;

fn on_dialog_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    #[cfg(windows)]
    return std::thread::spawn(f).join().expect("file dialog thread");
    #[cfg(not(windows))]
    f()
}

/// Ask for a .syx file to open.
pub fn pick_syx() -> Option<PathBuf> {
    on_dialog_thread(|| {
        rfd::FileDialog::new()
            .add_filter("SysEx", &["syx"])
            .pick_file()
    })
}

/// Ask where to save a .syx file, suggesting `name`.
pub fn save_syx(name: &str) -> Option<PathBuf> {
    let name = name.to_string();
    on_dialog_thread(move || {
        rfd::FileDialog::new()
            .add_filter("SysEx", &["syx"])
            .set_file_name(name)
            .save_file()
    })
}
