//! The native macOS menu bar (via muda). Clicks arrive on AppKit's side and
//! are forwarded as [`Command`]s through a channel; the window is woken to
//! handle them. Each frame [`NativeMenu::sync`] updates enabled items and
//! checkmarks.
//!
//! ⌘C/⌘V/⌘X are deliberately not bound: a menu item would take those keys
//! from the text fields. ⌘Z is bound to the editor's own undo, which also
//! covers renaming.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};

use super::commands::{Command, MenuState, ThemeChoice, TABS};
use super::APP_NAME;
use crate::i18n::{self, tr, Lang};
use crate::tr;

pub struct NativeMenu {
    _menu: Menu,
    commands: HashMap<MenuId, Command>,
    received: Receiver<MenuId>,
    needs_online: Vec<MenuItem>,
    needs_scene: Vec<MenuItem>,
    undo: MenuItem,
    redo: MenuItem,
    compare: CheckMenuItem,
    snapshot: MenuItem,
    compare_scenes: MenuItem,
    backup: MenuItem,
    restore: MenuItem,
    export_setlist: MenuItem,
    print_setlist: MenuItem,
    zenology: MenuItem,
    connect: MenuItem,
    themes: Vec<(ThemeChoice, CheckMenuItem)>,
    tabs: Vec<(super::Tab, CheckMenuItem)>,
    shown: Option<MenuState>,
    /// The language the labels are in (the app rebuilds the menu on a switch).
    pub lang: Lang,
}

fn key(code: Code) -> Option<Accelerator> {
    Some(Accelerator::new(Modifiers::META, code))
}

fn shift_key(code: Code) -> Option<Accelerator> {
    Some(Accelerator::new(Modifiers::META | Modifiers::SHIFT, code))
}

impl NativeMenu {
    /// Build and install the menu bar. Call on the main thread once the
    /// app has started (eframe's creation callback).
    pub fn install(ctx: &egui::Context) -> Self {
        let mut commands = HashMap::new();
        let mut item = |text: &str, cmd: Command, accel: Option<Accelerator>| {
            let i = MenuItem::new(text, true, accel);
            commands.insert(i.id().clone(), cmd);
            i
        };
        let about = item(&tr!("About {app}", app = APP_NAME), Command::About, None);
        let updates = item(tr("Check for Updates…"), Command::CheckUpdates, None);
        let settings = item(tr("Settings…"), Command::Preferences, key(Code::Comma));

        let save = item(
            tr("Save to User Scene…"),
            Command::SaveScene,
            key(Code::KeyS),
        );
        let import = item(tr("Import Scene…"), Command::Import, key(Code::KeyO));
        let export = item(tr("Export Scene…"), Command::Export, key(Code::KeyE));
        let backup = item(tr("Back Up…"), Command::Backup, None);
        let restore = item(tr("Restore Backup…"), Command::Restore, None);
        let import_setlist = item(tr("Import Setlist…"), Command::ImportSetlist, None);
        let export_setlist = item(tr("Export Setlist…"), Command::ExportSetlist, None);
        let print_setlist = item(tr("Print Setlist…"), Command::PrintSetlist, None);
        let zenology = item(
            tr("Export Tones to ZENOLOGY…"),
            Command::ExportZenology,
            None,
        );
        let convert = item(
            tr("Convert Backup Tones to ZENOLOGY…"),
            Command::ConvertZenology,
            None,
        );

        let undo = item(tr("Undo"), Command::Undo, key(Code::KeyZ));
        let redo = item(tr("Redo"), Command::Redo, shift_key(Code::KeyZ));
        let compare_scenes = item(tr("Compare Scenes…"), Command::CompareScenes, None);
        let snapshot = item(
            tr("Use Current as Original"),
            Command::CompareSnapshot,
            None,
        );

        let prev = item(
            tr("Previous Scene"),
            Command::PrevScene,
            key(Code::BracketLeft),
        );
        let next = item(
            tr("Next Scene"),
            Command::NextScene,
            key(Code::BracketRight),
        );
        let reload = item(
            tr("Reload from Aerophone"),
            Command::Reload,
            key(Code::KeyR),
        );
        let connect = item(tr("Connect"), Command::Reconnect, None);
        let disconnect = item(tr("Disconnect"), Command::Disconnect, None);
        let demo = item(tr("Demo Mode"), Command::Demo, None);

        let support = item(tr("Roland AE-30 Manuals"), Command::RolandSupport, None);
        // Checked while the original (B) plays.
        let compare =
            CheckMenuItem::new(tr("Compare with Original"), false, false, key(Code::KeyB));
        commands.insert(compare.id().clone(), Command::Compare);

        let digit = [
            Code::Digit1,
            Code::Digit2,
            Code::Digit3,
            Code::Digit4,
            Code::Digit5,
            Code::Digit6,
            Code::Digit7,
        ];
        let mut tabs = Vec::new();
        let view_menu = Submenu::new(tr("View"), true);
        for (i, &(t, label, _)) in TABS.iter().enumerate() {
            let c = CheckMenuItem::new(tr(label), true, false, key(digit[i]));
            commands.insert(c.id().clone(), Command::Tab(t));
            let _ = view_menu.append(&c);
            tabs.push((t, c));
        }
        let theme_menu = Submenu::new(tr("Appearance"), true);
        let mut themes = Vec::new();
        for (t, label) in ThemeChoice::ALL {
            let c = CheckMenuItem::new(tr(label), true, false, None);
            commands.insert(c.id().clone(), Command::Theme(t));
            let _ = theme_menu.append(&c);
            themes.push((t, c));
        }

        let sep = PredefinedMenuItem::separator;
        let app_menu = Submenu::new(APP_NAME, true);
        let _ = app_menu.append_items(&[
            &about,
            &updates,
            &sep(),
            &settings,
            &sep(),
            &PredefinedMenuItem::services(Some(tr("Services"))),
            &sep(),
            &PredefinedMenuItem::hide(Some(&tr!("Hide {app}", app = APP_NAME))),
            &PredefinedMenuItem::hide_others(Some(tr("Hide Others"))),
            &PredefinedMenuItem::show_all(Some(tr("Show All"))),
            &sep(),
            &PredefinedMenuItem::quit(Some(&tr!("Quit {app}", app = APP_NAME))),
        ]);
        let file_menu = Submenu::new(tr("File"), true);
        let _ = file_menu.append_items(&[
            &save,
            &sep(),
            &import,
            &export,
            &sep(),
            &backup,
            &restore,
            &sep(),
            &import_setlist,
            &export_setlist,
            &print_setlist,
            &sep(),
            &zenology,
            &convert,
            &sep(),
            &PredefinedMenuItem::close_window(Some(tr("Close Window"))),
        ]);
        let edit_menu = Submenu::new(tr("Edit"), true);
        let _ =
            edit_menu.append_items(&[&undo, &redo, &sep(), &compare, &snapshot, &compare_scenes]);
        let _ = view_menu.append_items(&[
            &sep(),
            &theme_menu,
            &sep(),
            &PredefinedMenuItem::fullscreen(Some(tr("Enter Full Screen"))),
        ]);
        let scene_menu = Submenu::new(tr("Scene"), true);
        let _ = scene_menu.append_items(&[&prev, &next, &sep(), &reload]);
        let device_menu = Submenu::new("Aerophone", true);
        let _ = device_menu.append_items(&[
            &connect,
            &disconnect,
            &PredefinedMenuItem::separator(),
            &demo,
        ]);
        let window_menu = Submenu::new(tr("Window"), true);
        let _ = window_menu.append_items(&[
            &PredefinedMenuItem::minimize(Some(tr("Minimize"))),
            &PredefinedMenuItem::maximize(Some(tr("Zoom"))),
            &sep(),
            &PredefinedMenuItem::bring_all_to_front(Some(tr("Bring All to Front"))),
        ]);
        let help_menu = Submenu::new(tr("Help"), true);
        let _ = help_menu.append(&support);

        let menu = Menu::new();
        let _ = menu.append_items(&[
            &app_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &scene_menu,
            &device_menu,
            &window_menu,
            &help_menu,
        ]);
        menu.init_for_nsapp();
        window_menu.set_as_windows_menu_for_nsapp();
        help_menu.set_as_help_menu_for_nsapp();

        let (tx, received) = mpsc::channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = tx.send(event.id);
            ctx.request_repaint();
        }));

        NativeMenu {
            _menu: menu,
            commands,
            received,
            needs_online: vec![import, reload, disconnect],
            needs_scene: vec![save, export, prev, next],
            undo,
            redo,
            compare,
            snapshot,
            compare_scenes,
            backup,
            restore,
            export_setlist,
            print_setlist,
            zenology,
            connect,
            themes,
            tabs,
            shown: None,
            lang: i18n::current(),
        }
    }

    /// Menu clicks since the last call.
    pub fn take_commands(&mut self) -> Vec<Command> {
        let cmds: Vec<Command> = self
            .received
            .try_iter()
            .filter_map(|id| self.commands.get(&id).copied())
            .collect();
        if !cmds.is_empty() {
            // Clicking a check item flips it; put the checkmarks right.
            self.shown = None;
        }
        cmds
    }

    pub fn sync(&mut self, s: &MenuState) {
        if self.shown.as_ref() == Some(s) {
            return;
        }
        for i in &self.needs_online {
            i.set_enabled(s.online);
        }
        for i in &self.needs_scene {
            i.set_enabled(s.loaded);
        }
        self.undo.set_enabled(s.can_undo);
        self.redo.set_enabled(s.can_redo);
        // Checked while B (the original) plays.
        self.compare.set_enabled(s.can_compare);
        self.compare.set_checked(s.comparing);
        self.snapshot.set_enabled(s.loaded && !s.comparing);
        self.compare_scenes.set_enabled(s.loaded);
        self.backup.set_enabled(s.online && !s.backing_up);
        self.restore.set_enabled(s.online && !s.backing_up);
        self.export_setlist.set_enabled(s.setlist);
        self.print_setlist.set_enabled(s.setlist);
        self.zenology.set_enabled(s.online && !s.backing_up);
        self.connect.set_text(if s.online {
            tr("Reconnect")
        } else {
            tr("Connect")
        });
        for (t, c) in &self.themes {
            c.set_checked(*t == s.theme);
        }
        for (t, c) in &self.tabs {
            c.set_checked(*t == s.tab);
        }
        self.shown = Some(s.clone());
    }
}
