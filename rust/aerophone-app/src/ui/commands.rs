//! Everything the menus can do, in one place, so the native macOS menu bar
//! and the in-window menu (Windows, Linux) offer the same commands.

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

use super::{App, Tab};
use crate::i18n::{mark, tr};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [(ThemeChoice, &'static str); 3] = [
        (ThemeChoice::System, mark("Match System")),
        (ThemeChoice::Light, mark("Light")),
        (ThemeChoice::Dark, mark("Dark")),
    ];

    pub fn key(self) -> &'static str {
        match self {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    /// Apply to egui and to the native window (title bar, dialogs, scroll bars).
    pub fn apply(self, ctx: &egui::Context) {
        let (pref, sys) = match self {
            ThemeChoice::System => (
                egui::ThemePreference::System,
                egui::SystemTheme::SystemDefault,
            ),
            ThemeChoice::Light => (egui::ThemePreference::Light, egui::SystemTheme::Light),
            ThemeChoice::Dark => (egui::ThemePreference::Dark, egui::SystemTheme::Dark),
        };
        ctx.set_theme(pref);
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    About,
    SaveScene,
    Import,
    Export,
    Backup,
    Restore,
    /// Add a setlist from a file / save the current one to a file.
    ImportSetlist,
    ExportSetlist,
    PrintSetlist,
    /// User tones from the instrument / from a backup file, as a ZENOLOGY bank.
    ExportZenology,
    ConvertZenology,
    Undo,
    Redo,
    /// A/B: flip between the edits and the original (see `editor::compare`).
    Compare,
    /// Make the scene as it is now the original (B).
    CompareSnapshot,
    CompareScenes,
    PrevScene,
    NextScene,
    Reload,
    Reconnect,
    Disconnect,
    /// Connect to a simulated AE-30 (nothing is sent over MIDI).
    Demo,
    Tab(Tab),
    Theme(ThemeChoice),
    Preferences,
    RolandSupport,
    /// Look for a new version (macOS, Windows).
    CheckUpdates,
}

/// Tab labels are English; show them with `tr`.
pub const TABS: [(Tab, &str, Key); 7] = [
    (Tab::Live, mark("Live"), Key::Num1),
    (Tab::Scene, mark("Scene"), Key::Num2),
    (Tab::Part, mark("Parts"), Key::Num3),
    (Tab::Effects, mark("Effects"), Key::Num4),
    (Tab::Controllers, mark("Controllers"), Key::Num5),
    (Tab::Tone, mark("Tone"), Key::Num6),
    (Tab::System, mark("System"), Key::Num7),
];

/// Keyboard shortcuts (⌘ on macOS, Ctrl elsewhere). On macOS the menu bar
/// usually sees them first; these cover Windows and Linux.
pub fn shortcuts(ctx: &egui::Context) -> Vec<Command> {
    let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
    let shift = |k| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k);
    let mut list = vec![
        (shift(Key::Z), Command::Redo),
        (cmd(Key::Y), Command::Redo),
        (cmd(Key::Z), Command::Undo),
        (cmd(Key::B), Command::Compare),
        (cmd(Key::S), Command::SaveScene),
        (cmd(Key::O), Command::Import),
        (cmd(Key::E), Command::Export),
        (cmd(Key::R), Command::Reload),
        (cmd(Key::Comma), Command::Preferences),
        (cmd(Key::OpenBracket), Command::PrevScene),
        (cmd(Key::CloseBracket), Command::NextScene),
    ];
    list.extend(TABS.iter().map(|&(t, _, k)| (cmd(k), Command::Tab(t))));
    ctx.input_mut(|i| {
        list.into_iter()
            .filter(|(s, _)| i.consume_shortcut(s))
            .map(|(_, c)| c)
            .collect()
    })
}

/// What the menus need to know to enable items and place checkmarks.
#[derive(Clone, PartialEq, Debug)]
pub struct MenuState {
    pub online: bool,
    pub loaded: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// A/B compare is possible / B (the original) plays.
    pub can_compare: bool,
    pub comparing: bool,
    pub backing_up: bool,
    /// The current setlist has entries.
    pub setlist: bool,
    pub theme: ThemeChoice,
    pub tab: Tab,
}

impl App {
    pub fn menu_state(&self) -> MenuState {
        MenuState {
            online: self.ed.is_online(),
            loaded: self.ed.scene.is_loaded(),
            can_undo: !self.ed.undo.is_empty(),
            can_redo: !self.ed.redo.is_empty(),
            can_compare: self.ed.can_compare(),
            comparing: self.ed.comparing(),
            backing_up: self.ed.backup.is_some() || self.ed.restore.is_some(),
            setlist: !self.ed.playlist.entries().is_empty(),
            theme: self.prefs.theme,
            tab: self.view.tab,
        }
    }

    pub fn run_command(&mut self, ctx: &egui::Context, c: Command) {
        let loaded = self.ed.scene.is_loaded();
        match c {
            Command::About => self.view.about = true,
            Command::SaveScene => self.open_save(),
            Command::Import if self.ed.is_online() => {
                super::files::open(super::files::Open::Import);
            }
            Command::Export if loaded => {
                let name = format!("{}.syx", super::safe_file_name(&self.ed.scene_name()));
                if let Some(path) = super::files::save_syx(&name) {
                    self.ed.export_scene(&path);
                }
            }
            Command::Backup if self.ed.is_online() && !self.ed.library_busy() => {
                self.view.backup_choice = true;
                // The tone count in the dialog comes from the names.
                if self.ed.user_tones.is_none() {
                    self.ed.load_user_tones();
                }
            }
            Command::Restore if self.ed.is_online() && !self.ed.library_busy() => {
                super::files::open(super::files::Open::Restore);
            }
            Command::ImportSetlist => super::files::open(super::files::Open::Setlist),
            Command::ExportSetlist if !self.ed.playlist.entries().is_empty() => {
                let name = format!(
                    "{}.{}",
                    super::safe_file_name(self.ed.playlist.list_name()),
                    aerophone_core::setlist::EXT
                );
                if let Some(path) = super::files::save_setlist(&name) {
                    self.ed.setlist_export(&path);
                }
            }
            Command::PrintSetlist if !self.ed.playlist.entries().is_empty() => {
                if let Some(path) = self.ed.print_setlist() {
                    super::files::show_in_browser(ctx, &path);
                }
            }
            Command::ExportZenology if self.ed.is_online() && !self.ed.library_busy() => {
                // The dialog picks tones by their names.
                if self.ed.user_tones.is_none() {
                    self.ed.load_user_tones();
                }
                self.view.zenology = Some(super::ZenologyUi::new(None));
            }
            Command::ConvertZenology => {
                super::files::open(super::files::Open::ToneBackup);
            }
            Command::Undo => self.ed.undo(),
            Command::Redo => self.ed.redo(),
            Command::Compare if loaded => self.ed.compare_toggle(),
            Command::CompareSnapshot if loaded => self.ed.compare_snapshot(),
            Command::CompareScenes if loaded => {
                self.view.diff = Some(super::diff::DiffUi::new(
                    crate::editor::DiffSource::Current,
                    if self.ed.original_scene().is_some() {
                        crate::editor::DiffSource::Original
                    } else {
                        crate::editor::DiffSource::User(0)
                    },
                ));
            }
            Command::PrevScene if loaded => self.ed.step_scene(-1),
            Command::NextScene if loaded => self.ed.step_scene(1),
            Command::Reload if self.ed.is_online() => self.ed.load_scene(),
            Command::Reconnect => self.connect(ctx),
            Command::Disconnect => self.ed.disconnect(),
            Command::Demo => self.connect_demo(ctx),
            Command::Tab(t) => self.view.tab = t,
            Command::Theme(t) => {
                self.prefs.theme = t;
                t.apply(ctx);
                self.prefs.save();
            }
            Command::Preferences => self.view.prefs = true,
            Command::CheckUpdates => self.check_updates(ctx, true),
            Command::RolandSupport => ctx.open_url(egui::OpenUrl::new_tab(
                "https://www.roland.com/us/support/by_product/aerophone_pro/owners_manuals/",
            )),
            _ => {}
        }
    }

    /// The in-window menu, for platforms without a native menu bar, opened
    /// from a button whose row ends at `below`. Where the window is too low
    /// for it, the menu scrolls (otherwise egui would push it up over the
    /// button and the top of the window).
    pub fn menu_contents(&mut self, ui: &mut egui::Ui, below: f32) {
        // The popup's gap and frame margins.
        const SLACK: f32 = 24.0;
        let room = (menu_space(ui.ctx()).bottom() - below - SLACK).max(120.0);
        egui::ScrollArea::vertical()
            .max_height(room)
            .show(ui, |ui| self.menu_items(ui));
    }

    fn menu_items(&mut self, ui: &mut egui::Ui) {
        let s = self.menu_state();
        let ctx = ui.ctx().clone();
        let mut run = None;
        let key = |k: &str| Some(format!("Ctrl+{k}"));
        let item = |ui: &mut egui::Ui, enabled: bool, text: &str, short: Option<String>| {
            let mut b = egui::Button::new(text);
            if let Some(s) = short {
                b = b.shortcut_text(s);
            }
            let clicked = ui.add_enabled(enabled, b).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        let entries: [(bool, &str, Option<String>, Command); 18] = [
            (
                s.loaded,
                tr("Save to User Scene…"),
                key("S"),
                Command::SaveScene,
            ),
            (s.online, tr("Import Scene…"), key("O"), Command::Import),
            (s.loaded, tr("Export Scene…"), key("E"), Command::Export),
            (
                s.online && !s.backing_up,
                tr("Back Up…"),
                None,
                Command::Backup,
            ),
            (
                s.online && !s.backing_up,
                tr("Restore Backup…"),
                None,
                Command::Restore,
            ),
            (true, tr("Import Setlist…"), None, Command::ImportSetlist),
            (
                s.setlist,
                tr("Export Setlist…"),
                None,
                Command::ExportSetlist,
            ),
            (s.setlist, tr("Print Setlist…"), None, Command::PrintSetlist),
            (
                s.online && !s.backing_up,
                tr("Export Tones to ZENOLOGY…"),
                None,
                Command::ExportZenology,
            ),
            (
                true,
                tr("Convert Backup Tones to ZENOLOGY…"),
                None,
                Command::ConvertZenology,
            ),
            (s.can_undo, tr("Undo"), key("Z"), Command::Undo),
            (s.can_redo, tr("Redo"), key("Y"), Command::Redo),
            (
                s.can_compare,
                if s.comparing {
                    tr("Back to Your Edits (A)")
                } else {
                    tr("Compare with Original")
                },
                key("B"),
                Command::Compare,
            ),
            (
                s.loaded && !s.comparing,
                tr("Use Current as Original"),
                None,
                Command::CompareSnapshot,
            ),
            (
                s.loaded,
                tr("Compare Scenes…"),
                None,
                Command::CompareScenes,
            ),
            (s.loaded, tr("Previous Scene"), key("["), Command::PrevScene),
            (s.loaded, tr("Next Scene"), key("]"), Command::NextScene),
            (
                s.online,
                tr("Reload from Aerophone"),
                key("R"),
                Command::Reload,
            ),
        ];
        for (i, (enabled, text, short, c)) in entries.into_iter().enumerate() {
            if [5, 8, 10, 12, 15].contains(&i) {
                ui.separator();
            }
            if item(ui, enabled, text, short) {
                run = Some(c);
            }
        }
        ui.separator();
        ui.menu_button(tr("Appearance"), |ui| {
            for (t, label) in ThemeChoice::ALL {
                if ui.radio(s.theme == t, tr(label)).clicked() {
                    run = Some(Command::Theme(t));
                    ui.close();
                }
            }
        });
        if item(ui, true, tr("Preferences…"), key(",")) {
            run = Some(Command::Preferences);
        }
        let connect = if s.online {
            tr("Reconnect")
        } else {
            tr("Connect")
        };
        if item(ui, true, connect, None) {
            run = Some(Command::Reconnect);
        }
        if item(ui, s.online, tr("Disconnect"), None) {
            run = Some(Command::Disconnect);
        }
        if item(ui, true, tr("Demo Mode"), None) {
            run = Some(Command::Demo);
        }
        ui.separator();
        if item(ui, true, tr("Roland AE-30 Manuals"), None) {
            run = Some(Command::RolandSupport);
        }
        if crate::update::SUPPORTED && item(ui, true, tr("Check for Updates…"), None) {
            run = Some(Command::CheckUpdates);
        }
        if item(ui, true, tr("About"), None) {
            run = Some(Command::About);
        }
        if let Some(c) = run {
            self.run_command(&ctx, c);
        }
    }
}

/// Where a menu may go: the window.
fn menu_space(ctx: &egui::Context) -> egui::Rect {
    ctx.content_rect()
}
