//! Open/save dialogs for .syx scene files, .svz tone files, setlist files
//! and ZENOLOGY tone banks (rfd).
//!
//! Opening goes through a small queue ([`open`], then [`take_opened`] each
//! frame), so the app handles a picked file the same way whether the
//! dialog answered at once or later.
//!
//! On Windows the app's thread runs COM multithreaded (WinRT MIDI needs
//! that), while the system file dialogs want a single-threaded apartment,
//! so there they run on a short-lived thread of their own.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::i18n::{mark, tr};

/// What a file is being opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    /// A .syx scene into the Temporary Scene.
    Import,
    /// A .syx backup into user scenes.
    Restore,
    /// A .svz tone onto this part.
    Tone(u8),
    /// A setlist file, added as a new setlist.
    Setlist,
    /// A .syx backup whose user tones go into a ZENOLOGY tone bank.
    ToneBackup,
    /// A .syx scene or backup to compare scenes with.
    DiffFile,
}

impl Open {
    fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Open::Tone(_) => TONE_IN,
            Open::Setlist => SETLIST,
            Open::Import | Open::Restore | Open::ToneBackup | Open::DiffFile => SYX,
        }
    }
}

const SYX: (&str, &[&str]) = ("SysEx", &["syx"]);
/// Filter names are English; dialogs show them with `tr`.
const SVZ: (&str, &[&str]) = (mark("ZEN-Core tone"), &["svz"]);
/// Tones to import: .svz, or a ZENOLOGY .bin export.
const TONE_IN: (&str, &[&str]) = (mark("ZEN-Core tone"), &["svz", "bin"]);
const SETLIST: (&str, &[&str]) = (mark("Setlist"), &[aerophone_core::setlist::EXT]);
const ZENOLOGY: (&str, &[&str]) = (mark("ZENOLOGY tone bank"), &["bin"]);

/// Files picked to open, waiting for the app.
static OPENED: Mutex<Vec<(Open, PathBuf)>> = Mutex::new(Vec::new());

fn on_dialog_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    #[cfg(windows)]
    return std::thread::spawn(f).join().expect("file dialog thread");
    #[cfg(not(windows))]
    f()
}

/// Ask for a file to open for `why`; the answer comes from [`take_opened`].
pub fn open(why: Open) {
    let (label, exts) = why.filter();
    let label = tr(label);
    let picked =
        on_dialog_thread(move || rfd::FileDialog::new().add_filter(label, exts).pick_file());
    if let Some(p) = picked {
        OPENED.lock().unwrap().push((why, p));
    }
}

/// A file picked by [`open`], if one is waiting.
pub fn take_opened() -> Option<(Open, PathBuf)> {
    let mut q = OPENED.lock().unwrap();
    (!q.is_empty()).then(|| q.remove(0))
}

fn save_as(name: &str, (label, exts): (&'static str, &'static [&'static str])) -> Option<PathBuf> {
    let name = name.to_string();
    let label = tr(label);
    on_dialog_thread(move || {
        rfd::FileDialog::new()
            .add_filter(label, exts)
            .set_file_name(name)
            .save_file()
    })
}

/// Ask where to save a .syx file, suggesting `name`.
pub fn save_syx(name: &str) -> Option<PathBuf> {
    save_as(name, SYX)
}

/// Ask where to save a .svz tone file, suggesting `name`.
pub fn save_svz(name: &str) -> Option<PathBuf> {
    save_as(name, SVZ)
}

/// Ask where to save a setlist file, suggesting `name`.
pub fn save_setlist(name: &str) -> Option<PathBuf> {
    save_as(name, SETLIST)
}

/// Ask where to save a ZENOLOGY tone bank (.bin), suggesting `name`.
pub fn save_zenology(name: &str) -> Option<PathBuf> {
    save_as(name, ZENOLOGY)
}

/// Open a local file (a page to print) in the web browser.
pub fn show_in_browser(ctx: &eframe::egui::Context, path: &std::path::Path) {
    let p = path.to_string_lossy().replace('\\', "/");
    let url = if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    };
    ctx.open_url(eframe::egui::OpenUrl::new_tab(url.replace(' ', "%20")));
}
