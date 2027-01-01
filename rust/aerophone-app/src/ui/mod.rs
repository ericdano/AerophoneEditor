//! The editor window.

mod breath;
mod commands;
mod diff;
mod files;
#[cfg(target_os = "macos")]
mod native_menu;
mod organize;
mod pages;
mod pedals;
pub mod prefs;
pub mod theme;
mod updates;
mod widgets;

pub use commands::{Command, ThemeChoice};

use std::time::Duration;

use eframe::egui::{self, vec2, Align, Color32, Layout, RichText, Sense, Ui};

use aerophone_core::params::data;
use aerophone_core::scene::SceneRef;

use crate::control::Action;
use crate::editor::{Conn, Editor, Item, Mark, Target};
use crate::i18n::{mark, tr, trn, Lang};
use crate::tr;
use pedals::flash_over;
use theme::palette;

pub const APP_NAME: &str = "Aerophone Editor";

/// The app icon (window, Dock, About box); made by `scripts/make-icons.py`.
pub const ICON_PNG: &[u8] = include_bytes!("../../assets/icons/logo.png");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Scene,
    Part,
    Effects,
    Controllers,
    Tone,
    System,
    Live,
}

impl Tab {
    const KEYS: [(Tab, &'static str); 7] = [
        (Tab::Scene, "scene"),
        (Tab::Part, "part"),
        (Tab::Effects, "effects"),
        (Tab::Controllers, "controllers"),
        (Tab::Tone, "tone"),
        (Tab::System, "system"),
        (Tab::Live, "live"),
    ];

    /// Name in prefs.txt and `AE30_TAB`.
    pub fn key(self) -> &'static str {
        Self::KEYS.iter().find(|(t, _)| *t == self).unwrap().1
    }

    pub fn from_key(k: &str) -> Option<Tab> {
        Self::KEYS.iter().find(|(_, n)| *n == k).map(|(t, _)| *t)
    }
}

/// What fills a compact window instead of the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sheet {
    Scenes,
    Setlist,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FxSel {
    Mfx(u8),
    Ifx,
    Chorus,
    Delay,
    Reverb,
}

pub struct SaveScene {
    pub slot: u16,
    pub name: String,
}

/// The Restore window: what a chosen `.syx` file holds and where it goes.
pub struct RestoreUi {
    pub file: String,
    pub scenes: Vec<(aerophone_core::Area, aerophone_core::Image)>,
    pub selected: Vec<bool>,
    /// User tones (slot, tone) and System settings in the file.
    pub tones: Vec<(u16, aerophone_core::Image)>,
    pub system: Option<aerophone_core::Image>,
    pub model: Option<aerophone_core::sysex::Model>,
    /// What to restore.
    pub do_scenes: bool,
    pub do_tones: bool,
    pub do_system: bool,
    /// Asking to confirm the System settings.
    pub confirm: bool,
    /// Put backed-up user scenes back in their own slots.
    pub original: bool,
    /// Otherwise, the first slot (0-based).
    pub start: u16,
}

/// The Export Tones to ZENOLOGY dialog.
pub struct ZenologyUi {
    /// Tones from a backup file (its name, the tones), or None: the
    /// instrument's user tones.
    pub file: Option<(String, Vec<(u16, aerophone_core::Image)>)>,
    /// User tones to export, first and last (0-based); None until the names
    /// are known.
    pub range: Option<(u16, u16)>,
}

impl ZenologyUi {
    pub fn new(file: Option<(String, Vec<(u16, aerophone_core::Image)>)>) -> Self {
        ZenologyUi { file, range: None }
    }
}

pub struct SaveTone {
    pub part: u8,
    pub slot: u16,
    pub name: String,
}

/// Editing the tags of a scene or tone.
pub struct TagEdit {
    pub item: Item,
    /// What the slot holds (user slots), for the mark's key.
    pub name: String,
    /// What the dialog calls it.
    pub title: String,
    pub text: String,
}

/// Everything about what the window shows (not the instrument's data).
pub struct View {
    pub tab: Tab,
    pub part: u8,
    pub tone_part: u8,
    pub partial: u8,
    pub fx: FxSel,
    pub ctl: usize,
    pub ctl_midi: bool,
    pub tone_picker: Option<u8>,
    pub picker_bank: usize,
    pub picker_search: String,
    /// Tone picker: only favorites / one tag (across all banks).
    pub picker_fav: bool,
    pub picker_tag: Option<String>,
    pub save_scene: Option<SaveScene>,
    pub save_tone: Option<SaveTone>,
    pub lib_user: bool,
    pub lib_search: String,
    /// Scene list: only favorites / one tag.
    pub lib_fav: bool,
    pub lib_tag: Option<String>,
    /// The Tags… dialog.
    pub tag_edit: Option<TagEdit>,
    pub port: Option<String>,
    pub backup_choice: bool,
    /// Backup dialog: what to include.
    pub backup_scenes: bool,
    pub backup_all_scenes: bool,
    pub backup_tones: bool,
    pub backup_system: bool,
    pub restore: Option<RestoreUi>,
    pub zenology: Option<ZenologyUi>,
    pub about: bool,
    pub prefs: bool,
    /// The Software Update dialog.
    pub update: bool,
    /// The playlist entry last scrolled into view.
    pub playlist_shown: Option<usize>,
    /// Setlist select mode, the entries ticked, and the setlist they're in.
    pub pl_select: bool,
    pub pl_selected: std::collections::BTreeSet<usize>,
    pub pl_list: usize,
    /// Naming a setlist: (which, or None for a new one; the name).
    pub pl_name: Option<(Option<usize>, String)>,
    /// Naming the song of setlist entry (index, name).
    pub pl_song: Option<(usize, String)>,
    /// Editing the notes of setlist entry (index, notes).
    pub pl_note: Option<(usize, String)>,
    pub pl_confirm: Option<PlConfirm>,
    /// Small window: one column, the scene
    /// list and setlist as full-window sheets instead of side panels.
    pub compact: bool,
    pub sheet: Option<Sheet>,
    /// Preferences: waiting for a key (false) or a MIDI message (true)
    /// to bind to an action.
    pub learn: Option<(Action, bool)>,
    /// A pedal, page turner or MIDI message just did this (feedback).
    pub flash: Option<(Action, std::time::Instant)>,
    /// Scroll Preferences to Pedals & Page Turners (`AE30_DIALOG=pedals`).
    pub prefs_to_pedals: bool,
    /// The Move / Swap / Copy dialog for a user scene.
    pub organize: Option<organize::OrganizeUi>,
    /// The Compare Scenes window.
    pub diff: Option<diff::DiffUi>,
    /// Tone variations: how far (0 subtle, 1 medium, 2 bold), which groups.
    pub vary_amount: usize,
    pub vary_groups: [bool; 5],
    pub vary_rng: crate::editor::Rng,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlConfirm {
    Clear,
    Delete(usize),
}

impl Default for View {
    fn default() -> Self {
        View {
            tab: Tab::Live,
            part: 1,
            tone_part: 1,
            partial: 1,
            fx: FxSel::Mfx(1),
            ctl: 0,
            ctl_midi: false,
            tone_picker: None,
            picker_bank: 0,
            picker_search: String::new(),
            picker_fav: false,
            picker_tag: None,
            save_scene: None,
            save_tone: None,
            lib_user: true,
            lib_search: String::new(),
            lib_fav: false,
            lib_tag: None,
            tag_edit: None,
            port: None,
            backup_choice: false,
            backup_scenes: true,
            backup_all_scenes: false,
            backup_tones: true,
            backup_system: true,
            restore: None,
            zenology: None,
            about: false,
            prefs: false,
            update: false,
            playlist_shown: None,
            pl_select: false,
            pl_selected: Default::default(),
            pl_list: 0,
            pl_name: None,
            pl_song: None,
            pl_note: None,
            pl_confirm: None,
            compact: false,
            sheet: None,
            learn: None,
            flash: None,
            prefs_to_pedals: false,
            organize: None,
            diff: None,
            vary_amount: 0,
            vary_groups: [true, true, true, true, false],
            vary_rng: crate::editor::Rng::from_time(),
        }
    }
}

pub struct App {
    pub ed: Editor,
    pub view: View,
    started: bool,
    /// When we last looked for the AE-30 while offline.
    last_scan: Option<std::time::Instant>,
    started_sheet: bool,
    launched: std::time::Instant,
    pub prefs: prefs::Prefs,
    #[cfg(target_os = "macos")]
    native_menu: Option<native_menu::NativeMenu>,
    /// The icon as a texture, loaded on first use (About box).
    icon: Option<egui::TextureHandle>,
    /// Developer aid: `AE30_SCREENSHOT=file.png` saves the window once loaded.
    shot: Option<(String, std::time::Instant, bool)>,
    updater: crate::update::Updater,
    /// An update is in: the window is closing.
    quitting: bool,
    /// Pedal/MIDI control: presses from MIDI, and the control input port.
    control: crate::control::Matcher,
    control_port: crate::control::ControlPort,
    /// `AE30_PEDAL` has pressed its key.
    dev_pedal_done: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        let prefs = prefs::Prefs::load();
        apply_language(prefs.lang);
        App {
            ed: Editor::new(),
            view: View {
                // Developer aid: `AE30_TAB=live|scene|…` picks the first tab.
                tab: std::env::var("AE30_TAB")
                    .ok()
                    .and_then(|t| Tab::from_key(&t))
                    .unwrap_or(prefs.tab),
                ..View::default()
            },
            started: false,
            last_scan: None,
            started_sheet: false,
            launched: std::time::Instant::now(),
            icon: None,
            prefs,
            #[cfg(target_os = "macos")]
            native_menu: None,
            shot: std::env::var("AE30_SCREENSHOT")
                .ok()
                .map(|p| (p, std::time::Instant::now(), false)),
            updater: crate::update::Updater::new(),
            quitting: false,
            control: Default::default(),
            control_port: Default::default(),
            dev_pedal_done: false,
        }
    }

    /// Open or fold the Live tab's scene list and setlist panels.
    fn set_live_panels(&mut self, library: bool, setlist: bool) {
        self.prefs.live_library = library;
        self.prefs.live_setlist = setlist;
        self.prefs.save();
    }

    fn connect_demo(&mut self, ctx: &egui::Context) {
        let c = ctx.clone();
        self.ed
            .connect_demo(Some(Box::new(move || c.request_repaint())));
    }

    fn connect(&mut self, ctx: &egui::Context) {
        let c = ctx.clone();
        self.ed.connect(
            self.view.port.as_deref(),
            Some(Box::new(move || c.request_repaint())),
        );
    }

    /// Install the macOS menu bar (call from eframe's creation callback).
    #[cfg(target_os = "macos")]
    pub fn install_native_menu(&mut self, ctx: &egui::Context) {
        self.native_menu = Some(native_menu::NativeMenu::install(ctx));
    }

    /// Every two seconds: while connected, check that the AE-30's ports are
    /// still there; while offline (not after the user chose Disconnect),
    /// look for them and connect when they appear.
    fn auto_connect(&mut self, ctx: &egui::Context) {
        let linked = self.ed.port_name().is_some();
        if !linked && !matches!(self.ed.conn, Conn::Failed(_)) {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(2));
        if self
            .last_scan
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.last_scan = Some(std::time::Instant::now());
        if linked {
            self.ed.check_ports();
            return;
        }
        let hints: Vec<String> = match &self.view.port {
            Some(p) => vec![p.to_lowercase()],
            None => crate::midi::DEFAULT_PORT_HINTS
                .iter()
                .map(|h| h.to_lowercase())
                .collect(),
        };
        let found = crate::midi::list_ports().is_ok_and(|(ins, outs)| {
            let has = |l: &Vec<String>| {
                l.iter()
                    .any(|p| hints.iter().any(|h| p.to_lowercase().contains(h)))
            };
            has(&ins) && has(&outs)
        });
        if found {
            self.connect(ctx);
        }
    }

    fn has_native_menu(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.native_menu.is_some();
        #[cfg(not(target_os = "macos"))]
        false
    }

    fn handle_commands(&mut self, ctx: &egui::Context) {
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut cmds = commands::shortcuts(ctx);
        #[cfg(target_os = "macos")]
        if let Some(menu) = &mut self.native_menu {
            cmds.extend(menu.take_commands());
        }
        for c in cmds {
            self.run_command(ctx, c);
        }
    }

    fn open_save(&mut self) {
        if !self.ed.scene.is_loaded() {
            return;
        }
        if self.ed.comparing() {
            return self.ed.warn(tr(
                "Showing the original (B): switch back to A to save your edits.",
            ));
        }
        let slot = match self.ed.current_scene() {
            Some(SceneRef::User(n)) => n - 1,
            _ => self
                .ed
                .user_names
                .iter()
                .position(|n| n == "INIT SCENE")
                .unwrap_or(0) as u16,
        };
        self.view.save_scene = Some(SaveScene {
            slot,
            name: self.ed.scene_name(),
        });
    }

    // ---- top bar --------------------------------------------------------

    fn top_bar(&mut self, ui: &mut Ui) {
        if self.view.compact {
            return self.top_bar_compact(ui);
        }
        let pal = palette(ui);
        // macOS: the bar sits in the title bar, so empty space in it moves
        // the window and a double-click zooms, like any Mac toolbar.
        // Added first, so the controls on top of it get their clicks.
        #[cfg(target_os = "macos")]
        {
            let bg = ui.interact(
                ui.max_rect(),
                ui.scope_id().with("titlebar"),
                Sense::click_and_drag(),
            );
            if bg.drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if bg.double_clicked() {
                let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // Room for the window buttons (close, minimise, zoom).
            #[cfg(target_os = "macos")]
            ui.add_space(70.0);
            let online = self.ed.scene.is_loaded();
            let r = ui
                .add_enabled(online, egui::Button::new("◀"))
                .on_hover_text(tr("Previous scene (⌘[)"));
            flash_over(ui, r.rect, self.flash(|a| a == Action::PrevScene));
            if r.clicked() {
                self.ed.step_scene(-1);
            }
            let r = ui
                .add_enabled(online, egui::Button::new("▶"))
                .on_hover_text(tr("Next scene (⌘])"));
            flash_over(ui, r.rect, self.flash(|a| a == Action::NextScene));
            if r.clicked() {
                self.ed.step_scene(1);
            }
            ui.add_space(6.0);
            let badge = match self.ed.current_scene() {
                Some(SceneRef::User(n)) => {
                    format!("U{:02}-{:02}", (n - 1) / 50 + 1, (n - 1) % 50 + 1)
                }
                Some(SceneRef::Preset { category, program }) => {
                    format!("P{category:02}-{program:02}")
                }
                Some(SceneRef::Unknown { .. }) => "—".into(),
                None => "".into(),
            };
            if !badge.is_empty() {
                egui::Frame::new()
                    .fill(pal.accent_soft)
                    .corner_radius(6)
                    .inner_margin(vec2(8.0, 3.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(badge)
                                .family(theme::semibold())
                                .color(pal.accent),
                        );
                    });
            }
            if online {
                let mut name = self.ed.scene_name();
                let r = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .char_limit(16)
                        .font(egui::FontId::new(20.0, theme::semibold()))
                        .frame(egui::Frame::NONE)
                        .desired_width(230.0)
                        .hint_text(tr("Scene name")),
                );
                if r.changed() {
                    self.ed.rename_scene(&name);
                }
                r.on_hover_text(tr("Scene name — click to rename"));
                if self.ed.comparing() {
                    theme::dot(ui, pal.amber, 8.0);
                    ui.label(RichText::new(tr("original")).color(pal.amber).size(12.0));
                } else if self.ed.dirty {
                    theme::dot(ui, pal.amber, 8.0);
                    ui.label(RichText::new(tr("edited")).color(pal.amber).size(12.0));
                }
                self.ab_toggle(ui);
            } else {
                ui.label(theme::title(APP_NAME, 18.0));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.has_native_menu() {
                    let below = ui.max_rect().bottom();
                    ui.menu_button("☰", |ui| self.menu_contents(ui, below))
                        .response
                        .on_hover_text(tr("Menu"));
                }
                let dark = ui.visuals().dark_mode;
                if ui
                    .button(if dark { "☀" } else { "☾" })
                    .on_hover_text(tr("Light / dark (View ▸ Appearance can follow the system)"))
                    .clicked()
                {
                    let t = if dark {
                        ThemeChoice::Light
                    } else {
                        ThemeChoice::Dark
                    };
                    let ctx = ui.ctx().clone();
                    self.run_command(&ctx, Command::Theme(t));
                }
                if online {
                    if ui
                        .add(theme::primary(ui, tr("Save…")))
                        .on_hover_text(tr("Store this scene in a user slot (⌘S)"))
                        .clicked()
                    {
                        self.open_save();
                    }
                    let redo = self.ed.redo.last().map(|e| e.label.clone());
                    if ui
                        .add_enabled(redo.is_some(), egui::Button::new("↷"))
                        .on_hover_text(tr!("Redo {what} (⇧⌘Z)", what = redo.unwrap_or_default()))
                        .clicked()
                    {
                        self.ed.redo();
                    }
                    let undo = self.ed.undo.last().map(|e| e.label.clone());
                    if ui
                        .add_enabled(undo.is_some(), egui::Button::new("↶"))
                        .on_hover_text(tr!("Undo {what} (⌘Z)", what = undo.unwrap_or_default()))
                        .clicked()
                    {
                        self.ed.undo();
                    }
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let tabs = tab_labels();
            widgets::segmented(ui, &mut self.view.tab, &tabs);
        });
    }

    /// The top bar of a compact window: scene and actions on one row; the
    /// scene list button and the tabs (scrolling sideways) below.
    fn top_bar_compact(&mut self, ui: &mut Ui) {
        let loaded = self.ed.scene.is_loaded();
        // Narrow windows: the name goes on the scene list button below.
        let narrow = ui.available_width() < 520.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            #[cfg(target_os = "macos")]
            ui.add_space(70.0);
            let r = ui.add_enabled(loaded, egui::Button::new("◀"));
            flash_over(ui, r.rect, self.flash(|a| a == Action::PrevScene));
            if r.clicked() {
                self.ed.step_scene(-1);
            }
            let r = ui.add_enabled(loaded, egui::Button::new("▶"));
            flash_over(ui, r.rect, self.flash(|a| a == Action::NextScene));
            if r.clicked() {
                self.ed.step_scene(1);
            }
            let name = if loaded {
                self.ed.scene_name()
            } else {
                APP_NAME.to_string()
            };
            if !narrow || !loaded {
                let ab = if self.ed.can_compare() { 66.0 } else { 0.0 };
                let right = if loaded { 150.0 + ab } else { 40.0 };
                let w = (ui.available_width() - right).max(40.0);
                ui.add_sized(
                    vec2(w, 24.0),
                    egui::Label::new(RichText::new(name).size(17.0).family(theme::semibold()))
                        .truncate(),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.has_native_menu() {
                    let below = ui.max_rect().bottom();
                    ui.menu_button("☰", |ui| self.menu_contents(ui, below));
                }
                if loaded {
                    if ui.add(theme::primary(ui, tr("Save…"))).clicked() {
                        self.open_save();
                    }
                    let redo = !self.ed.redo.is_empty();
                    if ui.add_enabled(redo, egui::Button::new("↷")).clicked() {
                        self.ed.redo();
                    }
                    let undo = !self.ed.undo.is_empty();
                    if ui.add_enabled(undo, egui::Button::new("↶")).clicked() {
                        self.ed.undo();
                    }
                    self.ab_toggle(ui);
                }
            });
        });
        if !self.ed.is_online() {
            return;
        }
        ui.add_space(4.0);
        if narrow {
            self.scenes_button(ui, true);
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            if !narrow {
                self.scenes_button(ui, false);
            }
            egui::ScrollArea::horizontal()
                .id_salt("tabs")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    let tabs = tab_labels();
                    let before = self.view.tab;
                    widgets::segmented(ui, &mut self.view.tab, &tabs);
                    if self.view.tab != before {
                        self.view.sheet = None;
                    }
                });
        });
    }

    /// A/B compare: "A" (the edits) and "B" (the original), shown while
    /// there are edits. B lights up amber while it plays. Its context menu
    /// (right-click / long-press) sets the compare point.
    fn ab_toggle(&mut self, ui: &mut Ui) {
        if !self.ed.can_compare() {
            return;
        }
        let pal = palette(ui);
        let on_b = self.ed.comparing();
        let mut flip = false;
        let mut snapshot = false;
        let r = egui::Frame::new()
            .fill(pal.control)
            .corner_radius(theme::control_radius(ui).saturating_add(2))
            .inner_margin(2)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                // In a right-to-left row (compact top bar), B goes first.
                let sides = if ui.layout().prefer_right_to_left() {
                    [(true, "B"), (false, "A")]
                } else {
                    [(false, "A"), (true, "B")]
                };
                ui.horizontal(|ui| {
                    for (b, label) in sides {
                        let sel = b == on_b;
                        let fill = match (sel, b) {
                            (true, true) => pal.amber,
                            (true, false) => pal.accent,
                            _ => Color32::TRANSPARENT,
                        };
                        let mut text = RichText::new(label).family(theme::semibold());
                        if sel {
                            text = text.color(pal.on_accent);
                        }
                        let r = ui
                            .add(
                                egui::Button::new(text)
                                    .fill(fill)
                                    .corner_radius(6)
                                    .min_size(vec2(26.0, 0.0)),
                            )
                            .on_hover_text(if b {
                                tr("B: the scene as loaded or last saved (⌘B)")
                            } else {
                                tr("A: your edits (⌘B)")
                            });
                        if r.clicked() && !sel {
                            flip = true;
                        }
                        r.context_menu(|ui| {
                            if ui
                                .add_enabled(
                                    !on_b,
                                    egui::Button::new(tr("Use Current as Original")),
                                )
                                .clicked()
                            {
                                snapshot = true;
                                ui.close();
                            }
                        });
                    }
                });
            });
        r.response
            .on_hover_text(tr("Compare your edits (A) with the original (B)"));
        let ctx = ui.ctx().clone();
        if flip {
            self.run_command(&ctx, Command::Compare);
        }
        if snapshot {
            self.run_command(&ctx, Command::CompareSnapshot);
        }
    }

    /// The compact top bar's scene list button: the scene's place (and
    /// with `with_name`, its name), opening the list.
    fn scenes_button(&mut self, ui: &mut Ui, with_name: bool) {
        let pal = palette(ui);
        let loaded = self.ed.scene.is_loaded();
        let open = self.view.sheet == Some(Sheet::Scenes);
        let badge = match self.ed.current_scene() {
            Some(SceneRef::User(n)) => {
                format!("U{:02}-{:02}", (n - 1) / 50 + 1, (n - 1) % 50 + 1)
            }
            Some(SceneRef::Preset { category, program }) => {
                format!("P{category:02}-{program:02}")
            }
            _ => tr("Scenes").into(),
        };
        let text = if with_name && loaded {
            format!("☰ {badge}  {}", self.ed.scene_name())
        } else {
            format!("☰ {badge}")
        };
        // Accent text, except on the (accent) highlight while open.
        let mut label = RichText::new(text).family(theme::semibold());
        if !open {
            label = label.color(pal.accent);
        }
        let b = egui::Button::new(label).selected(open);
        if ui.add(b).clicked() {
            self.view.sheet = if open { None } else { Some(Sheet::Scenes) };
        }
    }

    /// A compact window's scene list or setlist, filling the window.
    fn sheet(&mut self, ui: &mut Ui, sheet: Sheet) {
        ui.horizontal(|ui| {
            let title = match sheet {
                Sheet::Scenes => tr("Scenes"),
                Sheet::Setlist => tr("Setlist"),
            };
            ui.label(theme::title(title, 18.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(theme::primary(ui, tr("Done"))).clicked() {
                    self.view.sheet = None;
                }
            });
        });
        let before = self.ed.current_scene();
        match sheet {
            Sheet::Scenes => self.library(ui),
            Sheet::Setlist => self.playlist(ui),
        }
        // Picking a scene closes the list, like a menu.
        if sheet == Sheet::Scenes && self.ed.current_scene() != before {
            self.view.sheet = None;
        }
    }

    /// Compact Live tab: step through the setlist from the bottom of the
    /// window; the middle opens the whole setlist.
    fn setlist_bar(&mut self, ui: &mut Ui) {
        let pl = &self.ed.playlist;
        let n = pl.entries().len();
        let label = match pl.active {
            Some(i) if i < n => format!("{}/{n} · {}", i + 1, pl.entries()[i].title()),
            _ => format!("{} ({n})", pl.list_name()),
        };
        ui.horizontal(|ui| {
            let h = 40.0;
            let side = 96.0;
            let r = ui.add_enabled(
                n > 0,
                egui::Button::new(format!("◀ {}", tr("Previous"))).min_size(vec2(side, h)),
            );
            flash_over(ui, r.rect, self.flash(|a| a == Action::PrevEntry));
            if r.clicked() {
                self.ed.playlist_step(-1);
            }
            let mid = (ui.available_width() - side - 8.0).max(60.0);
            let r = ui.add_sized(
                vec2(mid, h),
                egui::Button::new(RichText::new(label).family(theme::semibold())).truncate(),
            );
            flash_over(ui, r.rect, self.flash(Action::is_setlist) * 0.6);
            if r.on_hover_text(tr("Show the setlist")).clicked() {
                self.view.sheet = Some(Sheet::Setlist);
            }
            let r = ui.add_enabled(
                n > 0,
                egui::Button::new(format!("{} ▶", tr("Next"))).min_size(vec2(side, h)),
            );
            flash_over(ui, r.rect, self.flash(|a| a == Action::NextEntry));
            if r.clicked() {
                self.ed.playlist_step(1);
            }
        });
    }

    // ---- library ----------------------------------------------------------

    fn library(&mut self, ui: &mut Ui) {
        let pal = palette(ui);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            widgets::segmented(
                ui,
                &mut self.view.lib_user,
                &[(true, tr("User")), (false, tr("Presets"))],
            );
            fav_chip(ui, &mut self.view.lib_fav);
            if self.view.tab == Tab::Live && !self.view.compact {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button("«")
                        .on_hover_text(tr("Hide the scene list"))
                        .clicked()
                    {
                        self.set_live_panels(false, self.prefs.live_setlist);
                    }
                });
            }
        });
        let model = self.ed.fav_model();
        let tags = self.ed.favorites.all_tags(model, true);
        search_row(
            ui,
            "lib_tag",
            &mut self.view.lib_search,
            tr("Search scenes or tags"),
            &mut self.view.lib_tag,
            &tags,
        );
        ui.add_space(4.0);
        let q = self.view.lib_search.to_lowercase();
        let (fav, tag) = (self.view.lib_fav, self.view.lib_tag.clone());
        let filtered = fav || tag.is_some();
        let shows = |ed: &Editor, item: Item, name: &str| {
            let favs = &ed.favorites;
            (q.is_empty()
                || name.to_lowercase().contains(&q)
                || favs.tag_matches(model, item, name, &q))
                && (!fav || favs.starred(model, item, name))
                && tag
                    .as_ref()
                    .is_none_or(|t| favs.has_tag(model, item, name, t))
        };
        let current = self.ed.current_scene();
        // Room for the buttons under the list: as tall as they were last
        // frame (longer labels, e.g. German, or a narrow panel wrap them onto
        // a third row).
        let bottom_id = egui::Id::unique("library_bottom_h");
        let bottom_h = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(bottom_id))
            .unwrap_or(74.0);
        let list_h = (ui.available_height() - bottom_h).max(100.0);
        let row_h = 22.0;
        if self.view.lib_user {
            let rows: Vec<u16> = (0..600u16)
                .filter(|&n| {
                    shows(
                        &self.ed,
                        Item::UserScene(n),
                        &self.ed.user_names[usize::from(n)],
                    )
                })
                .collect();
            if rows.is_empty() && filtered {
                no_marks(ui, tr("Nothing here yet. Right-click (or long-press) a scene to add it to your favorites or give it tags."));
            }
            egui::ScrollArea::vertical()
                .id_salt("lib_user")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show_rows(ui, row_h, rows.len(), |ui, range| {
                    for &n in &rows[range] {
                        let name = self.ed.user_names[usize::from(n)].clone();
                        let empty = name.is_empty() || name == "INIT SCENE";
                        let sel = current == Some(SceneRef::User(n + 1));
                        let label = format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1);
                        let item = Item::UserScene(n);
                        let r = lib_row_m(
                            ui,
                            &label,
                            if name.is_empty() { "…" } else { &name },
                            sel,
                            empty,
                            70.0,
                            self.ed.mark(item, &name),
                        );
                        let r = if organize::DRAG_SCENES {
                            r.interact(Sense::drag())
                        } else {
                            r
                        };
                        if r.clicked() {
                            self.ed.select_user(n);
                        }
                        self.organize_drag(ui, &r, n, &name);
                        r.context_menu(|ui| {
                            self.mark_menu(ui, item, &name, &name);
                            ui.separator();
                            self.organize_menu(ui, n);
                            if ui
                                .add_enabled(
                                    self.ed.scene.is_loaded(),
                                    egui::Button::new(tr("Compare with current scene…")),
                                )
                                .clicked()
                            {
                                self.view.diff = Some(diff::DiffUi::new(
                                    crate::editor::DiffSource::Current,
                                    crate::editor::DiffSource::User(n),
                                ));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(tr("Save current scene here…")).clicked() {
                                self.view.save_scene = Some(SaveScene {
                                    slot: n,
                                    name: self.ed.scene_name(),
                                });
                                ui.close();
                            }
                        });
                    }
                });
        } else {
            let rows: Vec<usize> = (0..self.ed.preset_names.len())
                .filter(|&i| {
                    let s = &self.ed.preset_names[i];
                    shows(&self.ed, Item::PresetScene(s.msb, s.lsb, s.pc), &s.name)
                })
                .collect();
            if rows.is_empty() && q.is_empty() && !filtered {
                ui.label(RichText::new(tr("Preset names load after connecting…")).color(pal.weak));
            }
            if rows.is_empty() && filtered {
                no_marks(ui, tr("Nothing here yet. Right-click (or long-press) a scene to add it to your favorites or give it tags."));
            }
            egui::ScrollArea::vertical()
                .id_salt("lib_preset")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show_rows(ui, row_h, rows.len(), |ui, range| {
                    for &i in &rows[range] {
                        let s = self.ed.preset_names[i].clone();
                        let r = SceneRef::from_bank(s.msb, s.lsb, s.pc);
                        let label = match r {
                            SceneRef::Preset { category, program } => {
                                format!("P{category:02}-{program:02}")
                            }
                            _ => String::new(),
                        };
                        let item = Item::PresetScene(s.msb, s.lsb, s.pc);
                        let row = lib_row_m(
                            ui,
                            &label,
                            &s.name,
                            current == Some(r),
                            false,
                            70.0,
                            self.ed.mark(item, &s.name),
                        );
                        if row.clicked() {
                            self.ed.select_scene(s.msb, s.lsb, s.pc);
                        }
                        row.context_menu(|ui| self.mark_menu(ui, item, "", &s.name));
                    }
                });
        }
        let bottom_top = ui.cursor().top();
        ui.add_space(6.0);
        ui.separator();
        let online = self.ed.is_online();
        let ctx = ui.ctx().clone();
        let mut run = None;
        ui.horizontal_wrapped(|ui| {
            let shortcut = if cfg!(target_os = "macos") {
                "⌘"
            } else {
                "Ctrl+"
            };
            if ui
                .add_enabled(online, egui::Button::new(tr("Import…")))
                .on_hover_text(tr!(
                    "Load a .syx scene into the {dev}, not stored until you save ({shortcut}O)",
                    dev = self.ed.device_name(),
                    shortcut
                ))
                .clicked()
            {
                run = Some(Command::Import);
            }
            if ui
                .add_enabled(self.ed.scene.is_loaded(), egui::Button::new(tr("Export…")))
                .on_hover_text(tr!(
                    "Save this scene as a .syx file ({shortcut}E)",
                    shortcut
                ))
                .clicked()
            {
                run = Some(Command::Export);
            }
            if ui
                .add_enabled(
                    online && !self.ed.library_busy(),
                    egui::Button::new(tr("Back Up…")),
                )
                .on_hover_text(tr(
                    "Save your user scenes, user tones and System settings to one .syx file",
                ))
                .clicked()
            {
                run = Some(Command::Backup);
            }
            if ui
                .add_enabled(
                    online && !self.ed.library_busy(),
                    egui::Button::new(tr("Restore…")),
                )
                .on_hover_text(tr!(
                    "Write scenes, tones or System settings from a .syx backup back to the {dev}",
                    dev = self.ed.device_name()
                ))
                .clicked()
            {
                run = Some(Command::Restore);
            }
        });
        let used = ui.cursor().top() - bottom_top + 4.0;
        if (used - bottom_h).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(bottom_id, used));
            ctx.request_repaint();
        }
        if let Some(c) = run {
            self.run_command(&ctx, c);
        }
    }

    /// Context menu entries for a scene or tone: favorite, tags. `name` is
    /// what a user slot holds ("" for presets), `title` what to call it.
    fn mark_menu(&mut self, ui: &mut Ui, item: Item, name: &str, title: &str) {
        let mark = self.ed.mark(item, name).cloned().unwrap_or_default();
        let star = if mark.star {
            tr("Remove from Favorites").to_string()
        } else {
            format!("★ {}", tr("Add to Favorites"))
        };
        if ui.button(star).clicked() {
            self.ed.toggle_favorite(item, name);
            ui.close();
        }
        let tags = if mark.tags.is_empty() {
            tr("Tags…").to_string()
        } else {
            format!("{} ({})", tr("Tags…"), mark.tags.join(", "))
        };
        if ui.button(tags).clicked() {
            self.view.tag_edit = Some(TagEdit {
                item,
                name: name.to_string(),
                title: title.trim_end().to_string(),
                text: mark.tags.join(", "),
            });
            ui.close();
        }
    }

    /// The Tags… dialog: comma-separated text, plus the tags already in
    /// use to tap (no typing needed on a phone).
    fn tags_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut te) = self.view.tag_edit.take() else {
            return;
        };
        let scenes = matches!(te.item, Item::UserScene(_) | Item::PresetScene(..));
        let known = self.ed.favorites.all_tags(self.ed.fav_model(), scenes);
        let mut done = None;
        let id = egui::Id::unique("tags_dialog");
        let modal = self.typing_modal(ctx, id).show(ctx, |ui| {
            ui.set_width(320.0_f32.min(ui.available_width()));
            ui.label(theme::title(
                tr!("Tags for “{name}”", name = te.title),
                16.0,
            ));
            ui.add_space(6.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut te.text)
                    .hint_text(tr("e.g. lead, ballad, gig"))
                    .desired_width(f32::INFINITY),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !known.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let have = crate::editor::parse_tags(&te.text);
                    for t in &known {
                        let on = have.iter().any(|h| h.eq_ignore_ascii_case(t));
                        if ui.add(egui::Button::new(t.as_str()).selected(on)).clicked() {
                            let mut v: Vec<String> = have
                                .iter()
                                .filter(|h| !h.eq_ignore_ascii_case(t))
                                .cloned()
                                .collect();
                            if !on {
                                v.push(t.clone());
                            }
                            te.text = v.join(", ");
                        }
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Cancel")).clicked() {
                    done = Some(false);
                }
                if ui.add(theme::primary(ui, tr("Save"))).clicked() || enter {
                    done = Some(true);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        match done {
            Some(true) => self.ed.set_tags(te.item, &te.name, &te.text),
            Some(false) => {}
            None => self.view.tag_edit = Some(te),
        }
    }

    // ---- playlist (Live tab) ------------------------------------------------

    fn playlist(&mut self, ui: &mut Ui) {
        let pal = palette(ui);
        let pl = &self.ed.playlist;
        let n = pl.entries().len();
        if pl.current != self.view.pl_list {
            // Another setlist: selections don't carry over.
            self.view.pl_list = pl.current;
            self.view.pl_selected.clear();
        }
        ui.add_space(8.0);
        // Setlist picker and its menu.
        let mut pick = None;
        let mut run = None;
        ui.horizontal(|ui| {
            if !self.view.compact
                && ui
                    .button("»")
                    .on_hover_text(tr("Hide the setlist"))
                    .clicked()
            {
                self.set_live_panels(self.prefs.live_library, false);
            }
            ui.label(theme::section(ui, tr("Setlist")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("⋯", |ui| {
                    if ui.button(tr("New setlist…")).clicked() {
                        self.view.pl_name = Some((None, String::new()));
                    }
                    if ui.button(tr("Rename…")).clicked() {
                        let pl = &self.ed.playlist;
                        self.view.pl_name = Some((Some(pl.current), pl.list_name().to_string()));
                    }
                    ui.separator();
                    if ui.button(tr("Import setlist…")).clicked() {
                        run = Some(Command::ImportSetlist);
                    }
                    if ui
                        .add_enabled(n > 0, egui::Button::new(tr("Export setlist…")))
                        .clicked()
                    {
                        run = Some(Command::ExportSetlist);
                    }
                    if ui
                        .add_enabled(n > 0, egui::Button::new(tr("Print setlist…")))
                        .on_hover_text(tr("Open it as a page to print or save as a PDF"))
                        .clicked()
                    {
                        run = Some(Command::PrintSetlist);
                    }
                    ui.separator();
                    ui.menu_button(tr("Row size"), |ui| {
                        for (s, label) in prefs::SetlistSize::ALL {
                            if ui
                                .selectable_label(self.prefs.setlist_size == s, tr(label))
                                .clicked()
                            {
                                self.prefs.setlist_size = s;
                                self.prefs.save();
                            }
                        }
                    });
                    ui.separator();
                    if ui.button(tr("Delete setlist…")).clicked() {
                        self.view.pl_confirm = Some(PlConfirm::Delete(self.ed.playlist.current));
                    }
                })
                .response
                .on_hover_text(tr(
                    "New, rename, import, export or delete setlists; row size",
                ));
                let pl = &self.ed.playlist;
                ui.spacing_mut().combo_width = ui.available_width();
                egui::ComboBox::from_id_salt("setlist")
                    .selected_text(RichText::new(pl.list_name()).family(theme::semibold()))
                    .show_ui(ui, |ui| {
                        for (i, l) in pl.lists.iter().enumerate() {
                            let label = format!("{}   ({})", l.name, l.entries.len());
                            if ui.selectable_label(i == pl.current, label).clicked() {
                                pick = Some(i);
                            }
                        }
                    });
            });
        });
        if let Some(i) = pick {
            self.ed.setlist_select(i);
        }
        if let Some(c) = run {
            let ctx = ui.ctx().clone();
            self.run_command(&ctx, c);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            // As wide as its label needs (longer in German), at least 64 pt:
            // a wider button than planned would push the panel wider.
            let label = ui
                .fonts_mut(|f| {
                    f.layout_no_wrap(
                        tr("Select").to_string(),
                        egui::TextStyle::Button.resolve(ui.style()),
                        Color32::WHITE,
                    )
                })
                .size()
                .x;
            let sel_w = (label + 2.0 * ui.spacing().button_padding.x + 2.0).max(64.0);
            let w = ui.available_width() - sel_w - ui.spacing().item_spacing.x;
            if ui
                .add_enabled(
                    self.ed.scene.is_loaded(),
                    egui::Button::new(format!("+  {}", tr("Add current scene")))
                        .min_size(vec2(w, 28.0)),
                )
                .on_hover_text(tr(
                    "Keep a copy of the scene playing now at the end of this setlist",
                ))
                .clicked()
            {
                self.ed.playlist_add();
            }
            let r = ui.add_enabled(
                n > 0,
                egui::Button::selectable(self.view.pl_select, tr("Select"))
                    .min_size(vec2(sel_w, 28.0)),
            );
            if r.on_hover_text(tr("Choose entries to remove")).clicked() {
                self.view.pl_select = !self.view.pl_select;
                self.view.pl_selected.clear();
            }
        });
        if n == 0 {
            self.view.pl_select = false;
        }
        if self.view.pl_select {
            let k = self.view.pl_selected.len();
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(tr("All")).clicked() {
                    self.view.pl_selected = (0..n).collect();
                }
                if ui.small_button(tr("None")).clicked() {
                    self.view.pl_selected.clear();
                }
                if ui
                    .add_enabled(k > 0, egui::Button::new(tr!("Remove {k}", k)).small())
                    .clicked()
                {
                    let which: Vec<usize> = self.view.pl_selected.iter().copied().collect();
                    self.ed.playlist_remove_many(&which);
                    self.view.pl_selected.clear();
                    self.view.pl_select = false;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new(tr("Clear setlist…")).color(pal.bad))
                            .small(),
                    )
                    .clicked()
                {
                    self.view.pl_confirm = Some(PlConfirm::Clear);
                }
            });
        }
        ui.add_space(6.0);
        let list_h = (ui.available_height() - 96.0).max(100.0);
        let active = self.ed.playlist.active;
        let mut act: Option<(usize, i32)> = None; // (entry, 0 play / ±1 move / 2 revert / 3 remove)
        egui::ScrollArea::vertical()
            .id_salt("playlist")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if n == 0 {
                    ui.label(
                        RichText::new(tr(
                            "Pick a scene in the library, set it up, then Add current scene. Repeat for each song.",
                        ))
                        .color(pal.weak),
                    );
                }
                for i in 0..n {
                    let e = &self.ed.playlist.entries()[i];
                    let name = e.name();
                    let can_revert = e.changed && e.source.is_some();
                    let pending = e.changed && !e.stored;
                    let place = self.ed.playlist_where(i);
                    let ticked = self
                        .view
                        .pl_select
                        .then(|| self.view.pl_selected.contains(&i));
                    let song = e.song.clone();
                    let note = e.note.clone();
                    let (title, sub) = if song.is_empty() {
                        (name.as_str(), None)
                    } else {
                        (song.as_str(), Some(name.as_str()))
                    };
                    let r = playlist_row(
                        ui,
                        PlRow {
                            num: i + 1,
                            title,
                            sub,
                            place: &place,
                            selected: active == Some(i),
                            pending,
                            ticked,
                            scale: self.prefs.setlist_size.scale(),
                            flash: if active == Some(i) {
                                self.flash(Action::is_setlist)
                            } else {
                                0.0
                            },
                        },
                    );
                    if r.clicked() {
                        if self.view.pl_select {
                            if !self.view.pl_selected.remove(&i) {
                                self.view.pl_selected.insert(i);
                            }
                        } else {
                            act = Some((i, 0));
                        }
                    }
                    if active == Some(i) && self.view.playlist_shown != active {
                        r.scroll_to_me(Some(Align::Center));
                    }
                    let hint = if self.view.pl_select {
                        tr("Click to select")
                    } else if pending {
                        tr("Edited: stored in an empty user scene when you pick it")
                    } else {
                        tr("Pick to play (right-click for more)")
                    };
                    let hint = if note.trim().is_empty() {
                        hint.to_string()
                    } else {
                        format!("{}\n\n{hint}", note.trim())
                    };
                    r.on_hover_text(hint)
                    .context_menu(|ui| {
                        if ui.button(tr("Song name…")).clicked() {
                            self.view.pl_song = Some((i, song.clone()));
                            ui.close();
                        }
                        if ui.button(tr("Notes…")).clicked() {
                            self.view.pl_note = Some((i, note.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(i > 0, egui::Button::new(tr("Move up")))
                            .clicked()
                        {
                            act = Some((i, -1));
                        }
                        if ui
                            .add_enabled(i + 1 < n, egui::Button::new(tr("Move down")))
                            .clicked()
                        {
                            act = Some((i, 1));
                        }
                        if ui
                            .add_enabled(can_revert, egui::Button::new(tr("Revert to original scene")))
                            .clicked()
                        {
                            act = Some((i, 2));
                        }
                        ui.separator();
                        if ui.button(tr("Remove from setlist")).clicked() {
                            act = Some((i, 3));
                        }
                    });
                }
            });
        self.view.playlist_shown = active;
        if act.is_some() {
            self.view.pl_selected.clear();
        }
        match act {
            Some((i, 0)) => self.ed.playlist_play(i),
            Some((i, d @ (-1 | 1))) => self.ed.playlist_move(i, d),
            Some((i, 2)) => self.ed.playlist_revert(i),
            Some((i, 3)) => self.ed.playlist_remove(i),
            _ => {}
        }
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            let size = vec2(w, 34.0);
            let has = n > 0;
            let keys = |a: Action| {
                let k = &self.prefs.keys[a.index()];
                if k.is_empty() || !self.prefs.pedals {
                    String::new()
                } else {
                    let names: Vec<&str> = k.iter().map(|&k| prefs::key_label(k)).collect();
                    tr!("Keys: {keys}", keys = names.join(", "))
                }
            };
            let r = ui.add_enabled(
                has,
                egui::Button::new(format!("◀  {}", tr("Previous"))).min_size(size),
            );
            flash_over(ui, r.rect, self.flash(|a| a == Action::PrevEntry));
            if r.on_hover_text(keys(Action::PrevEntry)).clicked() {
                self.ed.playlist_step(-1);
            }
            let r = ui.add_enabled(
                has,
                egui::Button::new(format!("{}  ▶", tr("Next"))).min_size(size),
            );
            flash_over(ui, r.rect, self.flash(|a| a == Action::NextEntry));
            if r.on_hover_text(keys(Action::NextEntry)).clicked() {
                self.ed.playlist_step(1);
            }
        });
        ui.label(
            RichText::new(tr(
                "Edited entries are stored in empty user scenes from U12-50 down when you pick them.",
            ))
            .size(11.0)
            .color(pal.weak),
        );
    }

    /// A small dialog asking for a name: Some(true) OK, Some(false)
    /// cancelled, None still open.
    fn name_dialog(
        &self,
        ctx: &egui::Context,
        key: &str,
        title: &str,
        hint: &str,
        ok: &str,
        name: &mut String,
    ) -> Option<bool> {
        let mut done = None;
        let id = egui::Id::unique(key);
        let modal = self.typing_modal(ctx, id);
        // Focus the field once, when the dialog opens: every
        // request_focus also interrupts text input (an input method's
        // composition would be cut off every frame).
        let focus_once = id.with("focused");
        let first = ctx.data(|d| d.get_temp::<bool>(focus_once).is_none());
        let modal = modal.show(ctx, |ui| {
            ui.set_width(300.0_f32.min(ui.available_width()));
            ui.label(theme::title(title, 16.0));
            ui.add_space(6.0);
            let r = ui.add(
                egui::TextEdit::singleline(name)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            if first {
                r.request_focus();
                ui.data_mut(|d| d.insert_temp(focus_once, true));
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Cancel")).clicked() {
                    done = Some(false);
                }
                if ui.add(theme::primary(ui, ok)).clicked() || enter {
                    done = Some(true);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        if done.is_some() {
            ctx.data_mut(|d| d.remove::<bool>(focus_once));
        }
        done
    }

    /// Notes for a setlist entry (several lines): Some(true) OK,
    /// Some(false) cancelled, None still open.
    fn notes_dialog(&self, ctx: &egui::Context, note: &mut String) -> Option<bool> {
        let mut done = None;
        let modal = self.typing_modal(ctx, egui::Id::unique("entry_notes"));
        let modal = modal.show(ctx, |ui| {
            ui.set_width(360.0_f32.min(ui.available_width()));
            ui.label(theme::title(tr("Notes"), 16.0));
            ui.label(
                RichText::new(tr(
                    "Shown on the Live tab while this entry plays, and on the printed setlist.",
                ))
                .size(12.0)
                .color(palette(ui).weak),
            );
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::multiline(note)
                    .hint_text(tr("e.g. Intro 8 bars, key of F"))
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Cancel")).clicked() {
                    done = Some(false);
                }
                if ui.add(theme::primary(ui, tr("OK"))).clicked() {
                    done = Some(true);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        done
    }

    /// The setlist name, song name and confirmation dialogs.
    fn setlist_dialogs(&mut self, ctx: &egui::Context) {
        if let Some((which, mut name)) = self.view.pl_name.take() {
            let (title, ok) = if which.is_some() {
                (tr("Rename setlist"), tr("Rename"))
            } else {
                (tr("New setlist"), tr("Create"))
            };
            let done = self.name_dialog(
                ctx,
                "setlist_name",
                title,
                tr("e.g. Friday at Blue Note"),
                ok,
                &mut name,
            );
            match (done, which) {
                (Some(true), Some(l)) => self.ed.setlist_rename(l, &name),
                (Some(true), None) => self.ed.setlist_new(&name),
                (Some(false), _) => {}
                (None, _) => self.view.pl_name = Some((which, name)),
            }
        }
        if let Some((i, mut song)) = self.view.pl_song.take() {
            let done = self.name_dialog(
                ctx,
                "song_name",
                tr("Song name"),
                tr("e.g. Autumn Leaves"),
                tr("OK"),
                &mut song,
            );
            match done {
                Some(true) => self.ed.playlist_set_song(i, &song),
                Some(false) => {}
                None => self.view.pl_song = Some((i, song)),
            }
        }
        if let Some((i, mut note)) = self.view.pl_note.take() {
            match self.notes_dialog(ctx, &mut note) {
                Some(true) => self.ed.playlist_set_note(i, &note),
                Some(false) => {}
                None => self.view.pl_note = Some((i, note)),
            }
        }
        if let Some(c) = self.view.pl_confirm {
            let pl = &self.ed.playlist;
            let (title, text, ok) = match c {
                PlConfirm::Clear => (
                    tr("Clear setlist?"),
                    tr!(
                        "Remove all {n} entries from \"{name}\"? The scenes on the Aerophone aren't changed.",
                        n = pl.entries().len(),
                        name = pl.list_name()
                    ),
                    tr("Clear"),
                ),
                PlConfirm::Delete(l) => (
                    tr("Delete setlist?"),
                    tr!(
                        "Delete \"{name}\" and its {n} entries? The scenes on the Aerophone aren't changed.",
                        name = pl.lists.get(l).map_or("", |x| x.name.as_str()),
                        n = pl.lists.get(l).map_or(0, |x| x.entries.len())
                    ),
                    tr("Delete"),
                ),
            };
            let mut done = None;
            let modal = egui::Modal::new(egui::Id::unique("setlist_confirm")).show(ctx, |ui| {
                ui.set_width(320.0);
                ui.label(theme::title(title, 16.0));
                ui.add_space(6.0);
                ui.label(text);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                    if ui.add(theme::primary(ui, ok)).clicked() {
                        done = Some(true);
                    }
                });
            });
            if modal.should_close() && done.is_none() {
                done = Some(false);
            }
            if let Some(yes) = done {
                self.view.pl_confirm = None;
                if yes {
                    match c {
                        PlConfirm::Clear => self.ed.playlist_clear(),
                        PlConfirm::Delete(l) => self.ed.setlist_delete(l),
                    }
                    self.view.pl_selected.clear();
                    self.view.pl_select = false;
                }
            }
        }
    }

    // ---- status bar ---------------------------------------------------------

    fn status_bar(&mut self, ui: &mut Ui) {
        let pal = palette(ui);
        ui.horizontal(|ui| {
            let (color, text) = match &self.ed.conn {
                Conn::Online(_) if self.ed.is_demo() => (
                    pal.amber,
                    if self.view.compact {
                        tr("Demo mode · nothing is sent over MIDI").to_string()
                    } else {
                        tr("Demo mode · simulated AE-30, nothing is sent over MIDI").to_string()
                    },
                ),
                Conn::Online(id) => (
                    pal.good,
                    format!("{:?} · {}", id.model, self.ed.port_name().unwrap_or(""))
                        .replace("Ae30", "AE-30")
                        .replace("Ae20", "AE-20"),
                ),
                Conn::Connecting => (pal.amber, tr("Connecting…").into()),
                Conn::Offline => (pal.weak, tr("Not connected").into()),
                Conn::Failed(_) => (pal.bad, tr("Connection failed").into()),
            };
            theme::dot(ui, color, 9.0);
            ui.label(RichText::new(text).size(12.0));
            if self.ed.is_loading() {
                ui.spinner();
            }
            let job = if let Some(p) = self.ed.backup_progress() {
                let what = if self.ed.backup.as_ref().is_some_and(|b| b.zenology) {
                    tr("ZENOLOGY export")
                } else {
                    tr("Backup")
                };
                Some((what, p, self.ed.backup_eta(), true))
            } else {
                self.ed
                    .restore_progress()
                    .map(|p| (tr("Restoring"), p, self.ed.restore_eta(), false))
            };
            if let Some((what, (done, total), eta, backup)) = job {
                let eta = eta
                    .map(|d| {
                        let time = format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60);
                        format!(", {}", tr!("~{time} left", time))
                    })
                    .unwrap_or_default();
                // Bar and text drawn separately, so the text is always in
                // the theme's text colour.
                ui.separator();
                let (rect, _) = ui.allocate_exact_size(vec2(120.0, 8.0), Sense::hover());
                ui.painter().rect_filled(rect, 4.0, pal.control);
                let mut fill = rect;
                fill.set_width(rect.width() * done as f32 / total.max(1) as f32);
                ui.painter().rect_filled(fill, 4.0, pal.accent);
                ui.label(
                    RichText::new(format!("{what} {done}/{total}{eta}"))
                        .size(12.0)
                        .color(pal.text),
                );
                if ui.small_button(tr("Cancel")).clicked() {
                    if backup {
                        self.ed.cancel_backup();
                    } else {
                        self.ed.cancel_restore();
                    }
                }
            }
            if let Some((msg, at, warn)) = &self.ed.status {
                if at.elapsed() < Duration::from_secs(8) {
                    ui.separator();
                    ui.label(RichText::new(msg).size(12.0).color(if *warn {
                        pal.amber
                    } else {
                        pal.text
                    }));
                }
            }
            self.update_button(ui);
            if self.view.compact {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Live meters from what the AE-30 sends while you play
                // (laid out right to left).
                let live = Duration::from_secs(2);
                // Pitch bend (bite, wheel): -8192..8191, drawn from the centre.
                let (bend, at) = self.ed.bend;
                let (rect, _) = ui.allocate_exact_size(vec2(80.0, 10.0), Sense::hover());
                ui.painter().rect_filled(rect, 5.0, pal.control);
                if at.elapsed() < live && bend != 0 {
                    let c = rect.center().x;
                    let x = c + rect.width() / 2.0 * f32::from(bend) / 8192.0;
                    let r = egui::Rect::from_x_y_ranges(c.min(x)..=c.max(x), rect.y_range());
                    ui.painter().rect_filled(r, 3.0, pal.amber);
                }
                ui.painter().line_segment(
                    [rect.center_top(), rect.center_bottom()],
                    egui::Stroke::new(1.0, pal.weak),
                );
                let cents = i32::from(bend) * 100 / 4096;
                let bend_text = if at.elapsed() < live && bend != 0 {
                    format!("{} {cents:+}", tr("Bend"))
                } else {
                    tr("Bend").into()
                };
                // A fixed width (the widest "Bend ±ddd"), so the text
                // doesn't jump around as the value changes.
                let bend_w = (0..10)
                    .flat_map(|d| ['+', '-'].map(|s| format!("{} {s}{d}{d}{d}", tr("Bend"))))
                    .map(|t| text_width(ui, t, 12.0))
                    .fold(0.0, f32::max);
                fixed_label(
                    ui,
                    bend_w,
                    RichText::new(bend_text).size(12.0).color(pal.weak),
                )
                .on_hover_text(tr(
                    "Pitch bend the Aerophone sends (bite, wheel), as a share of the bend range",
                ));
                ui.add_space(10.0);

                // Breath: CC2 or CC11.
                let (v, at) = self.ed.breath;
                let (rect, _) = ui.allocate_exact_size(vec2(110.0, 10.0), Sense::hover());
                ui.painter().rect_filled(rect, 5.0, pal.control);
                if at.elapsed() < live {
                    let mut r = rect;
                    r.set_width(rect.width() * f32::from(v) / 127.0);
                    ui.painter().rect_filled(r, 5.0, pal.accent);
                }
                let note = self.ed.note.map(note_name).unwrap_or_default();
                // Fixed width: the widest "Breath <note>".
                let breath_w = (0..=127u8)
                    .map(|n| text_width(ui, format!("{} {}", tr("Breath"), note_name(n)), 12.0))
                    .fold(0.0, f32::max);
                fixed_label(
                    ui,
                    breath_w,
                    RichText::new(format!("{} {note}", tr("Breath")))
                        .size(12.0)
                        .color(pal.weak),
                );
            });
        });
    }

    // ---- offline screen --------------------------------------------------------

    fn welcome(&mut self, ui: &mut Ui) {
        let pal = palette(ui);
        // At most 460 pt wide, less in narrow windows (card margins included).
        let width = 460f32.min(ui.available_width() - 30.0).max(200.0);
        ui.add_space(if self.view.compact { 12.0 } else { 60.0 });
        ui.vertical_centered(|ui| {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(width);
                ui.vertical_centered(|ui| {
                    ui.label(theme::title(APP_NAME, 24.0));
                    ui.label(RichText::new(tr("For the Roland Aerophone Pro AE-30 and Aerophone AE-20")).color(pal.weak));
                    ui.add_space(14.0);
                    match &self.ed.conn {
                        Conn::Connecting => {
                            ui.spinner();
                            ui.label(tr("Looking for the Aerophone…"));
                        }
                        Conn::Failed(e) => {
                            let headline = if e.starts_with("no MIDI") {
                                tr("The Aerophone isn't showing up. Is it switched on and connected by USB or Bluetooth?")
                            } else {
                                tr("The Aerophone didn't answer.")
                            };
                            ui.label(RichText::new(headline).color(pal.bad));
                            ui.label(RichText::new(tr("The editor connects by itself as soon as it appears.")).size(12.0).color(pal.weak));
                            egui::CollapsingHeader::new(tr("Details")).id_salt("conn_details").show(ui, |ui| {
                                ui.label(RichText::new(e).size(11.5).color(pal.weak));
                            });
                        }
                        _ => {}
                    }
                    ui.add_space(8.0);
                    let ports = crate::midi::list_ports().map(|(i, _)| i).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label(tr("Port"));
                        egui::ComboBox::from_id_salt("port")
                            .selected_text(self.view.port.clone().unwrap_or_else(|| tr("Find automatically").into()))
                            .width(240f32.min(width - 60.0))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.view.port, None, tr("Find automatically"));
                                for p in ports {
                                    ui.selectable_value(&mut self.view.port, Some(p.clone()), p);
                                }
                            });
                    });
                    ui.add_space(8.0);
                    if ui.add(theme::primary(ui, tr("Connect"))).clicked() {
                        self.connect(ui.ctx());
                    }
                    ui.add_space(6.0);
                    if ui
                        .button(tr("Try Demo"))
                        .on_hover_text(tr("Explore every screen with a simulated AE-30. Nothing is sent over MIDI."))
                        .clicked()
                    {
                        self.connect_demo(ui.ctx());
                    }
                    ui.add_space(12.0);
                    let help = tr("Connect the Aerophone by USB. If it doesn't show up, set its USB Driver to Generic (Menu ▸ System ▸ USB). Close Roland's phone app first.");
                    ui.label(
                        RichText::new(help)
                        .size(12.0)
                        .color(pal.weak),
                    );
                });
            });
        });
    }

    // ---- dialogs ----------------------------------------------------------------

    fn tone_picker(&mut self, ctx: &egui::Context) {
        let Some(part) = self.view.tone_picker else {
            return;
        };
        let mut open = true;
        let current = self.ed.part_tone(part);
        egui::Window::new(tr!("Tone for Part {part}", part))
            .id(egui::Id::unique("tone_picker"))
            .open(&mut open)
            .default_size(vec2(460.0, 560.0))
            .collapsible(false)
            .show(ctx, |ui| {
                let pal = palette(ui);
                ui.label(
                    RichText::new(tr("Click a tone to hear it right away. Your scene isn't stored until you save."))
                        .size(12.0)
                        .color(pal.weak),
                );
                let model = self.ed.fav_model();
                let tags = self.ed.favorites.all_tags(model, false);
                // Favorites and tags span every bank.
                let filtered = self.view.picker_fav || self.view.picker_tag.is_some();
                ui.horizontal_wrapped(|ui| {
                    for (i, b) in TONE_BANKS.iter().enumerate() {
                        let sel = self.view.picker_bank == i && !filtered;
                        if ui.selectable_label(sel, tr(b.0)).clicked() {
                            self.view.picker_bank = i;
                            self.view.picker_fav = false;
                            self.view.picker_tag = None;
                        }
                    }
                    ui.separator();
                    fav_chip(ui, &mut self.view.picker_fav);
                });
                search_row(
                    ui,
                    "picker_tag",
                    &mut self.view.picker_search,
                    tr("Search tones, categories or tags"),
                    &mut self.view.picker_tag,
                    &tags,
                );
                let filtered = self.view.picker_fav || self.view.picker_tag.is_some();
                let wants_user = filtered || TONE_BANKS[self.view.picker_bank].1 == "U";
                if wants_user && self.ed.user_tones.is_none() {
                    self.ed.load_user_tones();
                }
                if self.ed.tone_names_unknown && wants_user {
                    ui.label(
                        RichText::new(tr("Tone names can't be read over this Bluetooth connection; connect by USB to see them."))
                            .small()
                            .color(pal.weak),
                    );
                }
                let banks: Vec<usize> = if filtered {
                    (0..TONE_BANKS.len()).collect()
                } else {
                    vec![self.view.picker_bank]
                };
                let mut items: Vec<PickerTone> = Vec::new();
                let mut waiting = false;
                for b in banks {
                    match self.picker_bank_tones(b, filtered) {
                        Some(v) => items.extend(v),
                        None => waiting = true,
                    }
                }
                if waiting && !filtered {
                    ui.spinner();
                }
                let q = self.view.picker_search.to_lowercase();
                let (fav, tag) = (self.view.picker_fav, self.view.picker_tag.clone());
                let favs = &self.ed.favorites;
                let items: Vec<_> = items
                    .into_iter()
                    .filter(|it| {
                        (q.is_empty()
                            || it.name.to_lowercase().contains(&q)
                            || it.cat.to_lowercase().contains(&q)
                            || favs.tag_matches(model, it.item, &it.key_name, &q))
                            && (!fav || favs.starred(model, it.item, &it.key_name))
                            && tag
                                .as_ref()
                                .is_none_or(|t| favs.has_tag(model, it.item, &it.key_name, t))
                    })
                    .collect();
                if items.is_empty() && filtered {
                    no_marks(ui, tr("Nothing here yet. Right-click (or long-press) a tone to add it to your favorites or give it tags."));
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, 22.0, items.len(), |ui, range| {
                        for it in &items[range] {
                            let (m, l, p) = it.bank;
                            let sel = current == Some((m, l, p));
                            let r = lib_row_m(
                                ui,
                                &it.cat,
                                &it.name,
                                sel,
                                false,
                                125.0,
                                self.ed.mark(it.item, &it.key_name),
                            );
                            if r.clicked() {
                                self.ed.choose_tone(part, m, l, p);
                            }
                            r.context_menu(|ui| {
                                self.mark_menu(ui, it.item, &it.key_name, &it.name)
                            });
                        }
                    });
            });
        if !open {
            self.view.tone_picker = None;
        }
    }

    /// The tones of tone picker bank `b` (see [`TONE_BANKS`]); None while
    /// the user tone names are loading. `labelled`: the bank's name in the
    /// category column (lists across banks).
    fn picker_bank_tones(&self, b: usize, labelled: bool) -> Option<Vec<PickerTone>> {
        let (bank_name, key, msb, lsb0) = TONE_BANKS[b];
        if key == "U" {
            let names = self.ed.user_tones.as_ref()?;
            let unknown = self.ed.tone_names_unknown;
            return Some(
                names
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| unknown || (!n.is_empty() && *n != "INIT TONE"))
                    .map(|(i, n)| PickerTone {
                        bank: (71, 8 + (i / 128) as u8, (i % 128) as u8),
                        item: Item::UserTone(i as u16),
                        name: if unknown {
                            tr!("User Tone {n}", n = format!("{:03}", i + 1))
                        } else {
                            n.clone()
                        },
                        key_name: n.clone(),
                        cat: if labelled {
                            tr("User").into()
                        } else {
                            String::new()
                        },
                    })
                    .collect(),
            );
        }
        let d = data();
        let names = d.tones.get(key).cloned().unwrap_or_default();
        let cats = d.tone_cats.get(key).cloned().unwrap_or_default();
        Some(
            names
                .iter()
                .enumerate()
                .filter(|(_, n)| !n.is_empty())
                .map(|(i, n)| PickerTone {
                    bank: (msb, lsb0, i as u8),
                    item: Item::PresetTone(msb, lsb0, i as u8),
                    name: n.clone(),
                    key_name: String::new(),
                    cat: if labelled {
                        tr(bank_name).to_string()
                    } else {
                        cats.get(i).cloned().unwrap_or_default()
                    },
                })
                .collect(),
        )
    }

    /// Read a `.syx` file and open the Restore window for it.
    /// Files picked in the open dialogs.
    fn poll_files(&mut self) {
        while let Some((why, path)) = files::take_opened() {
            match why {
                files::Open::Import => self.ed.import_scene(&path),
                files::Open::Restore => self.open_restore(&path),
                files::Open::Tone(part) => self.ed.import_tone_svz(part, &path),
                files::Open::Setlist => self.ed.setlist_import(&path),
                files::Open::ToneBackup => self.open_tone_backup(&path),
                files::Open::DiffFile => self.diff_file_opened(&path),
            }
        }
    }

    /// Read a `.syx` backup and offer its user tones for ZENOLOGY.
    pub fn open_tone_backup(&mut self, path: &std::path::Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                return self
                    .ed
                    .warn(tr!("Couldn't read {path}: {e}", path = path.display(), e))
            }
        };
        let tones: Vec<_> = aerophone_core::syx::read_backup(&bytes)
            .tones
            .into_iter()
            .filter(|(_, t)| t.is_loaded())
            .collect();
        if tones.is_empty() {
            return self.ed.warn(tr(
                "That file has no user tones in it (back up with User tones ticked to get them).",
            ));
        }
        let name = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.view.zenology = Some(ZenologyUi::new(Some((name, tones))));
    }

    pub fn open_restore(&mut self, path: &std::path::Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                return self
                    .ed
                    .warn(tr!("Couldn't read {path}: {e}", path = path.display(), e))
            }
        };
        let file = aerophone_core::syx::read_backup(&bytes);
        if !file.tones.is_empty() && self.ed.user_tones.is_none() {
            // To say which tones a restore would replace.
            self.ed.load_user_tones();
        }
        let scenes: Vec<_> = file
            .scenes
            .into_iter()
            .filter(|(_, img)| img.is_loaded())
            .collect();
        if scenes.is_empty() && file.tones.is_empty() && file.system.is_none() {
            return self.ed.warn(tr(
                "That file has no complete Aerophone scenes, tones or System settings in it.",
            ));
        }
        let original = scenes
            .iter()
            .all(|(a, _)| matches!(a, aerophone_core::Area::UserScene(_)));
        let start = self
            .ed
            .user_names
            .iter()
            .position(|n| n == "INIT SCENE")
            .unwrap_or(0) as u16;
        self.view.restore = Some(RestoreUi {
            file: path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default(),
            selected: vec![true; scenes.len()],
            do_scenes: !scenes.is_empty(),
            do_tones: !file.tones.is_empty(),
            // Global settings: only when asked for.
            do_system: false,
            confirm: false,
            scenes,
            tones: file.tones,
            system: file.system,
            model: file.model,
            original,
            start,
        });
    }

    fn restore_dialog(&mut self, ctx: &egui::Context) {
        let Some(st) = &mut self.view.restore else {
            return;
        };
        let mut close = false;
        let mut go = false;
        let mut to_zenology = false;
        let dev = self.ed.device_name();
        // Where each selected scene would go.
        let targets: Vec<Option<u16>> = {
            let mut k = 0u16;
            st.scenes
                .iter()
                .zip(&st.selected)
                .map(|((area, _), &sel)| {
                    if !sel || !st.do_scenes {
                        return None;
                    }
                    let t = match (st.original, area) {
                        (true, aerophone_core::Area::UserScene(n)) => Some(*n),
                        _ => Some(st.start + k),
                    };
                    k += 1;
                    t.filter(|&t| t < 600)
                })
                .collect()
        };
        let count = targets.iter().flatten().count();
        let overflow = st.do_scenes && st.selected.iter().filter(|&&s| s).count() > count;
        let overwrites = targets
            .iter()
            .flatten()
            .filter(|&&t| {
                let n = &self.ed.user_names[usize::from(t)];
                !n.is_empty() && n != "INIT SCENE"
            })
            .count();
        let can_original = st
            .scenes
            .iter()
            .all(|(a, _)| matches!(a, aerophone_core::Area::UserScene(_)));
        // User tones there now with other names (when the names are known).
        let names_unknown = self.ed.tone_names_unknown;
        let tone_names = self.ed.user_tones.as_ref().filter(|_| !names_unknown);
        let tone_overwrites = tone_names.map(|names| {
            st.tones
                .iter()
                .filter(|(n, img)| {
                    let old = names[usize::from(*n)].trim();
                    !old.is_empty()
                        && old != "INIT TONE"
                        && Some(old) != img.scene_name().as_deref().map(str::trim)
                })
                .count()
        });
        let tones = if st.do_tones { st.tones.len() } else { 0 };
        let system = st.do_system && st.system.is_some();
        let from = st.model.map(|m| match m {
            aerophone_core::sysex::Model::Ae20 => "AE-20",
            _ => "AE-30",
        });
        let mut holds = Vec::new();
        if !st.scenes.is_empty() {
            holds.push(trn(st.scenes.len(), "{n} scene", "{n} scenes"));
        }
        if !st.tones.is_empty() {
            holds.push(trn(st.tones.len(), "{n} user tone", "{n} user tones"));
        }
        if st.system.is_some() {
            holds.push(tr("System settings").to_string());
        }
        // In the order they're written.
        let mut label_parts = Vec::new();
        if system {
            label_parts.push(tr("System").to_string());
        }
        if tones > 0 {
            label_parts.push(trn(tones, "{n} Tone", "{n} Tones"));
        }
        if count > 0 {
            label_parts.push(trn(count, "{n} Scene", "{n} Scenes"));
        }
        let label = tr!("Restore {what}", what = label_parts.join(" + "));
        let anything = !label_parts.is_empty();
        egui::Modal::new(egui::Id::unique("restore")).show(ctx, |ui| {
            let pal = palette(ui);
            ui.set_width(560.0);
            if st.confirm {
                ui.label(theme::title(tr("Restore System Settings?"), 19.0));
                ui.add_space(6.0);
                ui.label(tr!(
                    "This replaces the {dev}'s System settings (tuning, fingering, controller assigns, favorites, MIDI and display settings) with the ones in \"{file}\" and stores them at once.",
                    dev,
                    file = st.file
                ));
                if let Some(f) = from.filter(|f| *f != dev) {
                    ui.label(
                        RichText::new(tr!(
                            "The file comes from an {f}: settings for the Thumb Pad and Motion controller (AE-30 only) are left as they are.",
                            f
                        ))
                        .color(pal.amber),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::primary(ui, &label)).clicked() {
                        go = true;
                    }
                    if ui.button(tr("Back")).clicked() {
                        st.confirm = false;
                    }
                });
                return;
            }
            ui.label(theme::title(tr("Restore"), 19.0));
            ui.label(
                RichText::new(format!(
                    "{} — {}{}",
                    st.file,
                    holds.join(", "),
                    from.map(|f| format!(" ({})", tr!("from an {f}", f))).unwrap_or_default()
                ))
                .color(pal.weak),
            );
            ui.add_space(8.0);
            if !st.scenes.is_empty() {
                ui.checkbox(
                    &mut st.do_scenes,
                    RichText::new(tr!("User scenes ({n})", n = st.scenes.len())).strong(),
                );
            }
            if st.do_scenes && !st.scenes.is_empty() {
                ui.indent("scenes", |ui| {
                    if can_original {
                        ui.radio_value(
                            &mut st.original,
                            true,
                            tr("Put each scene back in its own slot"),
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.radio_value(
                            &mut st.original,
                            false,
                            tr("Place them one after another from"),
                        );
                        let mut slot = i32::from(st.start) + 1;
                        ui.add_enabled(
                            !st.original,
                            egui::DragValue::new(&mut slot)
                                .range(1..=600)
                                .custom_formatter(|v, _| {
                                    let n = v as u16 - 1;
                                    format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1)
                                })
                                .custom_parser(|t| {
                                    let t = t.trim().trim_start_matches(['U', 'u']);
                                    match t.split_once('-') {
                                        Some((b, s)) => {
                                            let (b, s): (f64, f64) =
                                                (b.parse().ok()?, s.parse().ok()?);
                                            Some((b - 1.0) * 50.0 + s)
                                        }
                                        None => t.parse().ok(),
                                    }
                                }),
                        );
                        st.start = (slot - 1).clamp(0, 599) as u16;
                    });
                    if !can_original {
                        st.original = false;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.small_button(tr("Select all")).clicked() {
                            st.selected.iter_mut().for_each(|s| *s = true);
                        }
                        if ui.small_button(tr("Select none")).clicked() {
                            st.selected.iter_mut().for_each(|s| *s = false);
                        }
                    });
                    let height = if st.tones.is_empty() && st.system.is_none() {
                        320.0
                    } else {
                        220.0
                    };
                    egui::ScrollArea::vertical()
                        .max_height(height)
                        .auto_shrink([false, true])
                        .show_rows(ui, 24.0, st.scenes.len(), |ui, range| {
                            for i in range {
                                ui.horizontal(|ui| {
                                    ui.set_height(24.0);
                                    ui.checkbox(&mut st.selected[i], "");
                                    let name = st.scenes[i].1.scene_name().unwrap_or_default();
                                    match targets[i] {
                                        Some(t) => {
                                            let old = &self.ed.user_names[usize::from(t)];
                                            let empty = old.is_empty() || old == "INIT SCENE";
                                            ui.label(
                                                RichText::new(format!(
                                                    "U{:02}-{:02}",
                                                    t / 50 + 1,
                                                    t % 50 + 1
                                                ))
                                                .color(pal.accent),
                                            );
                                            ui.label(&name);
                                            let note = if empty {
                                                RichText::new(tr("into an empty slot"))
                                                    .size(11.5)
                                                    .color(pal.weak)
                                            } else if *old == name {
                                                RichText::new(tr("same name there now"))
                                                    .size(11.5)
                                                    .color(pal.weak)
                                            } else {
                                                RichText::new(tr!("replaces \"{old}\"", old))
                                                    .size(11.5)
                                                    .color(pal.amber)
                                            };
                                            ui.label(note);
                                        }
                                        None => {
                                            ui.label(RichText::new(&name).color(pal.weak));
                                        }
                                    }
                                });
                            }
                        });
                });
                ui.add_space(6.0);
            }
            if !st.tones.is_empty() {
                ui.checkbox(
                    &mut st.do_tones,
                    RichText::new(tr!("User tones ({n})", n = st.tones.len())).strong(),
                );
                ui.indent("tones", |ui| {
                    let first: Vec<String> = st
                        .tones
                        .iter()
                        .take(4)
                        .map(|(n, img)| {
                            format!("{} {}", n + 1, img.scene_name().unwrap_or_default())
                        })
                        .collect();
                    let more = if st.tones.len() > 4 { ", …" } else { "" };
                    ui.label(
                        RichText::new(tr!(
                            "Back to their own slots: {list}",
                            list = format!("{}{more}", first.join(", "))
                        ))
                        .size(12.0)
                        .color(pal.weak),
                    );
                    let note = match tone_overwrites {
                        Some(0) => RichText::new(tr("No tones with other names are replaced."))
                            .color(pal.weak),
                        Some(n) => RichText::new(trn(
                            n,
                            "Replaces {n} user tone with another name.",
                            "Replaces {n} user tones with other names.",
                        ))
                        .color(pal.amber),
                        None if names_unknown => RichText::new(tr(
                            "The names of the tones there now can't be read over this connection.",
                        ))
                        .color(pal.weak),
                        None => RichText::new(tr("Reading the names of the tones there now…"))
                            .color(pal.weak),
                    };
                    ui.label(note.size(12.0));
                    if ui
                        .small_button(tr("Export to ZENOLOGY…"))
                        .on_hover_text(tr(
                            "Save these tones as a ZENOLOGY tone bank (.bin) instead of restoring them",
                        ))
                        .clicked()
                    {
                        to_zenology = true;
                    }
                });
                ui.add_space(6.0);
            }
            if st.system.is_some() {
                ui.checkbox(
                    &mut st.do_system,
                    RichText::new(tr("System settings")).strong(),
                );
                ui.indent("system", |ui| {
                    ui.label(
                        RichText::new(tr(
                            "Global settings: tuning, fingering, controller assigns, favorites, MIDI, display. Asks again before writing.",
                        ))
                        .size(12.0)
                        .color(if st.do_system { pal.amber } else { pal.weak }),
                    );
                });
                ui.add_space(6.0);
            }
            if overflow {
                ui.label(
                    RichText::new(tr("Some scenes don't fit before U12-50 and will be skipped."))
                        .color(pal.amber),
                );
            }
            let mut what = Vec::new();
            if system {
                what.push(tr("System settings").to_string());
            }
            if tones > 0 {
                what.push(trn(tones, "{n} user tone", "{n} user tones"));
            }
            if count > 0 {
                let mut s = trn(count, "{n} scene", "{n} scenes");
                if overwrites > 0 {
                    s += &format!(" ({})", tr!("replacing {overwrites} named", overwrites));
                }
                what.push(s);
            }
            if anything {
                let mut warn = tr!(
                    "This writes {what} to the {dev}, in that order, and reads each back to check it.",
                    what = what.join(", "),
                    dev
                );
                if tones > 0 {
                    warn += " ";
                    warn += tr("Tones go through Part 1; its tone and unsaved edits are put back afterwards.");
                }
                if count > 0 {
                    warn += " ";
                    warn += tr("The current scene's unsaved edits are lost.");
                }
                let secs = count * 3 + tones * 2 + usize::from(system) * 5;
                warn += " ";
                warn += &tr!("About {time}.", time = duration_words(secs));
                ui.label(RichText::new(warn).size(12.0).color(
                    if overwrites > 0 || tone_overwrites.unwrap_or(0) > 0 || system {
                        pal.amber
                    } else {
                        pal.weak
                    },
                ));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let text = if anything { label.as_str() } else { tr("Restore") };
                if ui.add_enabled(anything, theme::primary(ui, text)).clicked() {
                    if system {
                        st.confirm = true;
                    } else {
                        go = true;
                    }
                }
                if ui.button(tr("Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if go {
            let st = self.view.restore.take().unwrap();
            let scenes: Vec<(u16, aerophone_core::Image)> = st
                .scenes
                .into_iter()
                .zip(targets)
                .filter_map(|((_, img), t)| t.map(|t| (t, img)))
                .collect();
            self.ed.start_restore_with(crate::editor::RestoreWhat {
                scenes,
                tones: if st.do_tones { st.tones } else { Vec::new() },
                system: if st.do_system { st.system } else { None },
                from: st.model,
            });
        } else if to_zenology {
            let st = self.view.restore.take().unwrap();
            self.view.zenology = Some(ZenologyUi::new(Some((st.file, st.tones))));
        } else if close {
            self.view.restore = None;
        }
    }

    fn backup_dialog(&mut self, ctx: &egui::Context) {
        if !self.view.backup_choice {
            return;
        }
        let named = self.ed.named_scenes();
        let tone_count = self.ed.tones_to_back_up();
        let unknown = self.ed.tone_names_unknown;
        let dev = self.ed.device_name();
        // Rough seconds per item; Bluetooth is slower.
        let slow = self.ed.port_name().is_some_and(|p| p.contains("Bluetooth"));
        let per_tone = if slow { 3.0 } else { 1.2 };
        let mut go = false;
        let mut close = false;
        let v = &mut self.view;
        egui::Modal::new(egui::Id::unique("backup")).show(ctx, |ui| {
            let pal = palette(ui);
            ui.set_width(460.0);
            ui.label(theme::title(tr("Back Up"), 19.0));
            ui.label(
                RichText::new(tr!(
                    "Everything chosen goes into one .syx file. The {dev} sends stored scenes and tones slowly; you can keep playing with the editor while it runs.",
                    dev
                ))
                .size(12.0)
                .color(pal.weak),
            );
            ui.add_space(8.0);
            ui.checkbox(&mut v.backup_scenes, RichText::new(tr("User scenes")).strong());
            ui.indent("scenes", |ui| {
                ui.add_enabled_ui(v.backup_scenes, |ui| {
                    ui.radio_value(
                        &mut v.backup_all_scenes,
                        false,
                        tr!("My scenes: {n} named (skips INIT SCENE)", n = named.len()),
                    );
                    ui.radio_value(&mut v.backup_all_scenes, true, tr("All 600 scenes"));
                });
            });
            ui.add_space(4.0);
            let tones_text = match tone_count {
                None => tr("User tones (reading their names…)").to_string(),
                Some(n) if unknown => {
                    tr!("User tones: all {n} slots (names can't be read over this connection)", n)
                }
                Some(n) => tr!("User tones: {n} named (skips INIT TONE)", n),
            };
            ui.checkbox(&mut v.backup_tones, RichText::new(tones_text).strong());
            ui.indent("tones", |ui| {
                ui.label(
                    RichText::new(tr(
                        "Read one at a time through Part 1; its tone and unsaved edits are put back afterwards.",
                    ))
                    .size(12.0)
                    .color(pal.weak),
                );
            });
            ui.add_space(4.0);
            ui.checkbox(
                &mut v.backup_system,
                RichText::new(tr("System settings")).strong(),
            );
            ui.add_space(8.0);
            let scenes = match (v.backup_scenes, v.backup_all_scenes) {
                (false, _) => 0,
                (true, true) => 600,
                (true, false) => named.len(),
            };
            let tones = if v.backup_tones {
                tone_count.unwrap_or(0)
            } else {
                0
            };
            let secs = scenes as f32 * 1.3
                + tones as f32 * per_tone
                + if v.backup_system { 5.0 } else { 0.0 };
            let nothing = scenes == 0 && !v.backup_tones && !v.backup_system;
            if !nothing {
                ui.label(
                    RichText::new(tr!("About {time}.", time = duration_words(secs.ceil() as usize)))
                        .size(12.0)
                        .color(pal.weak),
                );
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!nothing, theme::primary(ui, tr("Back Up…")))
                    .clicked()
                {
                    go = true;
                }
                if ui.button(tr("Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if go {
            close = true;
            let what = crate::editor::BackupWhat {
                scenes: match (self.view.backup_scenes, self.view.backup_all_scenes) {
                    (false, _) => Vec::new(),
                    (true, true) => (0..600).collect(),
                    (true, false) => named,
                },
                tones: self.view.backup_tones,
                system: self.view.backup_system,
                ..crate::editor::BackupWhat::default()
            };
            if let Some(path) = files::save_syx(&format!("{dev} backup.syx")) {
                self.ed.start_backup_with(path, what);
            }
        }
        if close {
            self.view.backup_choice = false;
        }
    }

    fn zenology_dialog(&mut self, ctx: &egui::Context) {
        let Some(st) = &mut self.view.zenology else {
            return;
        };
        let dev = self.ed.device_name();
        const MAX: usize = aerophone_core::svz::BANK_TONES;
        // The tones there are to choose from: (slot, name).
        let available: Option<Vec<(u16, String)>> = match &st.file {
            Some((_, tones)) => Some(
                tones
                    .iter()
                    .map(|(n, t)| (*n, t.scene_name().unwrap_or_default()))
                    .collect(),
            ),
            None if self.ed.tone_names_unknown => Some(
                (0..aerophone_core::session::USER_TONES)
                    .map(|n| (n, String::new()))
                    .collect(),
            ),
            None => self.ed.user_tones.as_ref().map(|names| {
                names
                    .iter()
                    .enumerate()
                    .map(|(n, name)| (n as u16, name.trim().to_string()))
                    .filter(|(_, name)| !name.is_empty() && name != "INIT TONE")
                    .collect()
            }),
        };
        if let (None, Some(av)) = (st.range, &available) {
            // All of them, or as many as fit in one file.
            st.range = Some(match (av.first(), av.get(av.len().clamp(1, MAX) - 1)) {
                (Some(a), Some(b)) => (a.0, b.0),
                _ => (0, 511),
            });
        }
        let (from, to) = st.range.unwrap_or((0, 511));
        let chosen: Vec<(u16, String)> = available
            .iter()
            .flatten()
            .filter(|(n, _)| (from..=to).contains(n))
            .cloned()
            .collect();
        let fits = chosen.len().min(MAX);
        let slow = self.ed.port_name().is_some_and(|p| p.contains("Bluetooth"));
        let per_tone = if slow { 3.0 } else { 1.2 };
        let busy = st.file.is_none() && (!self.ed.is_online() || self.ed.library_busy());
        let mut go = false;
        let mut close = false;
        let fit = ctx.content_rect() - egui::Margin::same(8);
        egui::Modal::new(egui::Id::unique("zenology")).show(ctx, |ui| {
            let pal = palette(ui);
            ui.set_width(460.0_f32.min(fit.width() - 40.0));
            ui.label(theme::title(tr("Export Tones to ZENOLOGY"), 19.0));
            ui.label(
                RichText::new(tr!(
                    "Writes user tones into a ZENOLOGY tone bank (.bin, up to {max} tones per file) for ZENOLOGY to import. What the {dev} has no settings for gets ZENOLOGY's defaults, as do Velocity Control, PMT Level Curve and Portamento Curve Type.",
                    max = MAX,
                    dev
                ))
                .size(12.0)
                .color(pal.weak),
            );
            ui.add_space(6.0);
            let source = match &st.file {
                Some((name, tones)) => tr!(
                    "From the backup \"{name}\" ({n} user tones); the {dev} isn't needed.",
                    name,
                    n = tones.len(),
                    dev
                ),
                None => tr!(
                    "Read from the {dev} one at a time through Part 1; its tone and unsaved edits are put back afterwards.",
                    dev
                ),
            };
            ui.label(RichText::new(source).size(12.0));
            ui.add_space(8.0);
            let Some(av) = &available else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("Reading the user tone names…"));
                });
                ui.add_space(8.0);
                close = ui.button(tr("Cancel")).clicked();
                return;
            };
            ui.horizontal(|ui| {
                ui.label(tr("User tones"));
                let (mut a, mut b) = (i32::from(from) + 1, i32::from(to) + 1);
                ui.add(egui::DragValue::new(&mut a).range(1..=512));
                ui.label(tr("to"));
                ui.add(egui::DragValue::new(&mut b).range(1..=512));
                if a > b {
                    if a != i32::from(from) + 1 {
                        b = a;
                    } else {
                        a = b;
                    }
                }
                st.range = Some(((a - 1) as u16, (b - 1) as u16));
                if ui.small_button(tr("All")).clicked() {
                    st.range = Some((0, 511));
                }
            });
            let unknown = st.file.is_none() && self.ed.tone_names_unknown;
            let what = if unknown {
                tr!(
                    "{n} user tones (names can't be read over this connection)",
                    n = chosen.len()
                )
            } else if st.file.is_some() {
                tr!("{n} of the backup's tones in this range", n = chosen.len())
            } else {
                tr!(
                    "{n} named tones in this range (skips INIT TONE)",
                    n = chosen.len()
                )
            };
            ui.label(RichText::new(what).size(12.0).color(pal.weak));
            if chosen.len() > MAX {
                let last = chosen[MAX - 1].0;
                ui.label(
                    RichText::new(tr!(
                        "Only the first {max} fit in one file (through user tone {last}). Export the rest into a second file, starting at {next}.",
                        max = MAX,
                        last = last + 1,
                        next = last + 2
                    ))
                    .size(12.0)
                    .color(pal.amber),
                );
            }
            if av.is_empty() {
                ui.label(RichText::new(tr("There are no named user tones.")).color(pal.amber));
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .max_height(180.0_f32.min(fit.height() - 320.0).max(60.0))
                .auto_shrink([false, true])
                .show_rows(ui, 20.0, fits, |ui, range| {
                    for (k, (n, name)) in chosen[range.clone()].iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.set_height(20.0);
                            ui.label(
                                RichText::new(format!("{:>3}", range.start + k + 1))
                                    .monospace()
                                    .color(pal.weak),
                            );
                            ui.label(RichText::new(tr!("User {n}", n = format!("{:03}", n + 1))).color(pal.accent));
                            ui.label(name);
                        });
                    }
                });
            ui.add_space(6.0);
            if st.file.is_none() && fits > 0 {
                ui.label(
                    RichText::new(tr!(
                        "About {time}.",
                        time = duration_words((fits as f32 * per_tone).ceil() as usize)
                    ))
                    .size(12.0)
                    .color(pal.weak),
                );
            }
            if busy {
                ui.label(
                    RichText::new(tr!(
                        "Wait for the {dev} to be connected and any backup or restore to finish.",
                        dev
                    ))
                    .size(12.0)
                    .color(pal.amber),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = trn(fits, "Export {n} Tone…", "Export {n} Tones…");
                if ui
                    .add_enabled(fits > 0 && !busy, theme::primary(ui, &label))
                    .clicked()
                {
                    go = true;
                }
                if ui.button(tr("Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if go {
            close = true;
            let slots: Vec<u16> = chosen.iter().take(MAX).map(|(n, _)| *n).collect();
            let (a, b) = (slots[0] + 1, slots[slots.len() - 1] + 1);
            let st = self.view.zenology.as_ref().unwrap();
            let base = match &st.file {
                Some((name, _)) => safe_file_name(
                    std::path::Path::new(name)
                        .file_stem()
                        .map_or(name.as_str(), |s| s.to_str().unwrap_or(name)),
                ),
                None => format!("{dev} user tones"),
            };
            let name = format!("{base} {a:03}-{b:03}.bin");
            if let Some(path) = files::save_zenology(&name) {
                match &st.file {
                    Some((_, tones)) => {
                        let tones: Vec<(u16, aerophone_core::Image)> = tones
                            .iter()
                            .filter(|(n, _)| slots.contains(n))
                            .cloned()
                            .collect();
                        self.ed.export_zenology(&path, &tones);
                    }
                    None => self.ed.start_backup_with(
                        path,
                        crate::editor::BackupWhat {
                            tone_slots: Some(slots),
                            zenology: true,
                            ..crate::editor::BackupWhat::default()
                        },
                    ),
                }
            }
        }
        if close {
            self.view.zenology = None;
        }
    }

    fn apply_knob_speed(&self) {
        widgets::KNOB_PIXELS.store(
            self.prefs.knob_speed.pixels() as u32,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    fn preferences_window(&mut self, ctx: &egui::Context) {
        if !self.view.prefs {
            return;
        }
        let mut p = self.prefs.clone();
        let (mut open, mut done, mut reset) = (true, false, false);
        let title = if cfg!(target_os = "macos") {
            tr("Settings")
        } else {
            tr("Preferences")
        };
        // Fit small screens (a phone is narrower and, in landscape, lower than
        // the window): keep it on screen and scroll what's left.
        let fit = ctx.content_rect() - egui::Margin::same(8);
        egui::Window::new(title)
            .id(egui::Id::unique("preferences"))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(fit.center())
            .constrain_to(fit)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0_f32.min(fit.width() - 16.0))
            .max_width(fit.width() - 16.0)
            .max_height(fit.height() - 20.0)
            .show(ctx, |ui| {
              egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .max_height(fit.height() - 90.0)
                .min_scrolled_height((fit.height() - 90.0).min(560.0))
                .show(ui, |ui| {
                ui.label(theme::title(tr("Appearance"), 16.0));
                ui.add_space(4.0);
                egui::Grid::new("prefs_look")
                    .num_columns(2)
                    .spacing([18.0, 12.0])
                    .show(ui, |ui| {
                        ui.label(tr("Language"));
                        let shown = |l: Option<Lang>| match l {
                            None => tr!("System ({lang})", lang = crate::i18n::system().name()),
                            Some(l) => l.name().to_string(),
                        };
                        egui::ComboBox::from_id_salt("prefs_language")
                            .selected_text(shown(p.lang))
                            .show_ui(ui, |ui| {
                                let choices = std::iter::once(None).chain(
                                    Lang::ALL
                                        .into_iter()
                                        // Japanese only with a font for it.
                                        .filter(|&l| l != Lang::Ja || theme::cjk_font().is_some())
                                        .map(Some),
                                );
                                for l in choices {
                                    ui.selectable_value(&mut p.lang, l, shown(l));
                                }
                            });
                        ui.end_row();

                        ui.label(tr("Theme"));
                        ui.horizontal_wrapped(|ui| {
                            for (t, label) in ThemeChoice::ALL {
                                ui.selectable_value(&mut p.theme, t, tr(label));
                            }
                        });
                        ui.end_row();

                        let name = ui.label(tr("Accent colour")).id;
                        ui.horizontal_wrapped(|ui| {
                            let dark = ui.visuals().dark_mode;
                            let default = (tr("Teal (default)"), theme::default_accent(dark), None);
                            let choices = std::iter::once(default)
                                .chain(theme::ACCENTS.iter().map(|&(n, c)| (tr(n), c, Some(c))));
                            for (label, colour, value) in choices {
                                if accent_swatch(ui, label, colour, p.look.accent == value) {
                                    p.look.accent = value;
                                }
                            }
                            let current = p.look.accent.unwrap_or(theme::default_accent(dark));
                            let mut rgb = [current.r(), current.g(), current.b()];
                            let r = egui::color_picker::color_edit_button_srgb(ui, &mut rgb)
                                .labelled_by(name)
                                .on_hover_text(tr("Any colour"));
                            if r.changed() {
                                p.look.accent = Some(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                            }
                        });
                        ui.end_row();

                        let name = ui.label(tr("Corners")).id;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr("Square")).weak());
                            ui.add(
                                egui::Slider::new(&mut p.look.corners, 0..=theme::MAX_CORNERS)
                                    .show_value(false),
                            )
                            .labelled_by(name);
                            ui.label(RichText::new(tr("Round")).weak());
                        });
                        ui.end_row();

                        ui.label(tr("Interface size"));
                        ui.horizontal_wrapped(|ui| {
                            let mut pct = (p.look.scale * 100.0).round() as u32;
                            for n in theme::SCALES {
                                ui.selectable_value(&mut pct, n, format!("{n}%"));
                            }
                            p.look.scale = pct as f32 / 100.0;
                        });
                        ui.end_row();

                        ui.label(tr("Sliders"));
                        ui.checkbox(&mut p.look.slider_fill, tr("Fill the track up to the handle"));
                        ui.end_row();
                    });

                ui.add_space(12.0);
                ui.label(theme::title(tr("Editing"), 16.0));
                ui.add_space(4.0);
                egui::Grid::new("prefs_edit")
                    .num_columns(2)
                    .spacing([18.0, 12.0])
                    .show(ui, |ui| {
                        ui.label(tr("Knob speed"));
                        ui.horizontal_wrapped(|ui| {
                            for (k, label) in prefs::KnobSpeed::ALL {
                                ui.selectable_value(&mut p.knob_speed, k, tr(label));
                            }
                        })
                        .response
                        .on_hover_text(tr("How far to drag a knob for its whole range. Hold Shift while dragging for fine steps."));
                        ui.end_row();

                        ui.label(tr("Scene list"));
                        ui.checkbox(&mut p.hide_empty, tr("Hide empty slots (INIT SCENE)"));
                        ui.end_row();

                        ui.label(tr("Setlist size"));
                        ui.horizontal_wrapped(|ui| {
                            for (s, label) in prefs::SetlistSize::ALL {
                                ui.selectable_value(&mut p.setlist_size, s, tr(label));
                            }
                        })
                        .response
                        .on_hover_text(tr("How big the setlist entries are, to read them from a distance on stage."));
                        ui.end_row();
                    });

                ui.add_space(12.0);
                self.pedal_settings(ui, &mut p);

                if crate::update::SUPPORTED {
                    ui.add_space(12.0);
                    self.update_settings(ui, &mut p.check_updates);
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    reset = ui.button(tr("Reset to Defaults")).clicked();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        done = ui.add(theme::primary(ui, tr("Done"))).clicked();
                    });
                });
              });
            });
        if reset {
            p = prefs::Prefs::default();
            self.view.learn = None;
        }
        if p != self.prefs {
            if p.look != self.prefs.look {
                theme::apply(ctx, p.look);
            }
            if p.theme != self.prefs.theme {
                p.theme.apply(ctx);
            }
            if p.lang != self.prefs.lang {
                apply_language(p.lang);
            }
            self.prefs = p;
            self.apply_knob_speed();
            self.prefs.save();
        }
        if done || !open {
            self.view.prefs = false;
            self.view.learn = None;
        }
    }

    fn about_dialog(&mut self, ctx: &egui::Context) {
        if !self.view.about {
            return;
        }
        let mut close = false;
        if self.icon.is_none() {
            if let Ok(img) = image::load_from_memory(ICON_PNG) {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                self.icon =
                    Some(ctx.load_texture("app-icon", pixels, egui::TextureOptions::LINEAR));
            }
        }
        let icon = self.icon.clone();
        egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
            let pal = palette(ui);
            ui.set_width(380.0);
            ui.vertical_centered(|ui| {
                if let Some(icon) = &icon {
                    ui.add(egui::Image::new(icon).fit_to_exact_size(vec2(112.0, 112.0)));
                }
                ui.label(theme::title(APP_NAME, 20.0));
                ui.label(
                    RichText::new(tr!("Version {v}", v = env!("CARGO_PKG_VERSION"))).color(pal.weak),
                );
                ui.add_space(8.0);
                ui.label(tr("A scene and tone editor for the Roland Aerophone Pro AE-30 and Aerophone AE-20."));
                ui.label(RichText::new("Copyright © 2027 Eric Dannewitz").color(pal.weak));
                ui.add_space(10.0);
                ui.hyperlink_to(
                    format!("☕ {}", tr("Support this project: buy me a coffee")),
                    "https://buymeacoffee.com/ericdannewitz",
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(tr(
                        "Parameter data from the aerophoneCompanion project (MIT), built from Roland's published MIDI Implementation and Parameter Guide. Inter font, SIL Open Font License. Not affiliated with Roland.",
                    ))
                    .size(12.0)
                    .color(pal.weak),
                );
                ui.add_space(10.0);
                if ui.add(theme::primary(ui, tr("OK"))).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.view.about = false;
        }
    }

    fn save_scene_dialog(&mut self, ctx: &egui::Context) {
        if self.view.save_scene.is_none() {
            return;
        }
        let mut close = false;
        let mut save = None;
        let (width, list_height) = dialog_size(ctx);
        let modal = self.typing_modal(ctx, egui::Id::unique("save_scene"));
        // Small windows: the buttons go right under the name, where they
        // stay in view.
        let buttons_on_top = self.view.compact;
        let Some(st) = &mut self.view.save_scene else {
            return;
        };
        modal.show(ctx, |ui| {
            let pal = palette(ui);
            let ed = &self.ed;
            // The overwrite warning and Save/Cancel.
            let mut actions = |ui: &mut Ui, st: &SaveScene| {
                let target = &ed.user_names[usize::from(st.slot)];
                if !(target.is_empty() || target == "INIT SCENE") {
                    ui.label(
                        RichText::new(tr!(
                            "This replaces \"{target}\" on the {dev}.",
                            target,
                            dev = ed.device_name()
                        ))
                        .color(pal.amber),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = tr!(
                        "Save to {slot}",
                        slot = format!("U{:02}-{:02}", st.slot / 50 + 1, st.slot % 50 + 1)
                    );
                    if ui.add(theme::primary(ui, &label)).clicked() {
                        save = Some((st.slot, st.name.clone()));
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        close = true;
                    }
                });
            };
            ui.set_width(width);
            ui.label(theme::title(tr("Save Scene"), 19.0));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(tr("Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut st.name)
                        .char_limit(16)
                        .desired_width(f32::INFINITY),
                );
            });
            if buttons_on_top {
                actions(ui, st);
            }
            ui.add_space(6.0);
            ui.label(theme::section(ui, tr("User slot")));
            egui::ScrollArea::vertical()
                .max_height(list_height)
                .auto_shrink([false, false])
                .show_rows(ui, 22.0, 600, |ui, range| {
                    for n in range {
                        let n = n as u16;
                        let name = &ed.user_names[usize::from(n)];
                        let empty = name.is_empty() || name == "INIT SCENE";
                        let label = format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1);
                        let shown = if empty { tr("(empty)") } else { name.as_str() };
                        if lib_row(ui, &label, shown, st.slot == n, empty).clicked() {
                            st.slot = n;
                        }
                    }
                });
            if !buttons_on_top {
                actions(ui, st);
            }
        });
        if let Some((slot, name)) = save {
            self.ed.save_scene(slot, &name);
            close = true;
        }
        if close {
            self.view.save_scene = None;
        }
    }

    fn save_tone_dialog(&mut self, ctx: &egui::Context) {
        if self.view.save_tone.is_none() {
            return;
        }
        let mut close = false;
        let mut save = None;
        let (width, list_height) = dialog_size(ctx);
        let modal = self.typing_modal(ctx, egui::Id::unique("save_tone"));
        // Small windows: the buttons go under the name (see save_scene_dialog).
        let buttons_on_top = self.view.compact;
        let Some(st) = &mut self.view.save_tone else {
            return;
        };
        modal.show(ctx, |ui| {
            let pal = palette(ui);
            let ready = self.ed.user_tones.is_some();
            let mut buttons = |ui: &mut Ui, st: &SaveTone| {
                ui.horizontal(|ui| {
                    let label = tr!("Save to User Tone {n}", n = st.slot + 1);
                    if ui.add_enabled(ready, theme::primary(ui, &label)).clicked() {
                        save = Some((st.part, st.slot, st.name.clone()));
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        close = true;
                    }
                });
            };
            ui.set_width(width);
            ui.label(theme::title(tr!("Save Part {part}'s Tone", part = st.part), 19.0));
            ui.label(
                RichText::new(tr("The tone goes into a User Tone slot and the part is pointed at it. Save the scene too, to keep that link."))
                    .size(12.0)
                    .color(pal.weak),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut st.name).char_limit(16).desired_width(f32::INFINITY));
            });
            if buttons_on_top {
                ui.add_space(6.0);
                buttons(ui, st);
            }
            ui.add_space(6.0);
            match &self.ed.user_tones {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr("Reading the user tone list…"));
                    });
                }
                Some(names) => {
                    let unknown = self.ed.tone_names_unknown;
                    egui::ScrollArea::vertical()
                        .max_height(list_height)
                        .auto_shrink([false, false])
                        .show_rows(ui, 22.0, names.len(), |ui, range| {
                            for i in range {
                                let n = &names[i];
                                let empty = !unknown && (n.is_empty() || n == "INIT TONE");
                                let label = format!("{:03}", i + 1);
                                let shown = if unknown {
                                    tr("(name unknown)")
                                } else if empty {
                                    tr("(empty)")
                                } else {
                                    n
                                };
                                if lib_row(ui, &label, shown, st.slot == i as u16, empty).clicked() {
                                    st.slot = i as u16;
                                }
                            }
                        });
                    let n = &names[usize::from(st.slot)];
                    if unknown {
                        ui.label(
                            RichText::new(tr(
                                "Tone names can't be read over this Bluetooth connection, so this can't tell whether the slot is in use. Check it on the instrument, or connect by USB.",
                            ))
                            .color(pal.amber),
                        );
                    } else if !(n.is_empty() || n == "INIT TONE") {
                        ui.label(RichText::new(tr!("This replaces \"{name}\".", name = n)).color(pal.amber));
                    }
                }
            }
            if !buttons_on_top {
                ui.add_space(8.0);
                buttons(ui, st);
            }
        });
        if let Some((part, slot, name)) = save {
            self.ed.save_tone(part, slot, &name);
            close = true;
        }
        if close {
            self.view.save_tone = None;
        }
    }
}

impl App {
    fn screenshot(&mut self, ctx: &egui::Context) {
        if self.shot.as_ref().is_some_and(|s| !s.2) {
            if let Ok(f) = std::env::var("AE30_RESTORE") {
                if self.view.restore.is_none() && self.ed.scene.is_loaded() {
                    self.open_restore(std::path::Path::new(&f));
                }
            }
            if std::env::var("AE30_DIALOG").as_deref() == Ok("update") && !self.view.update {
                self.check_updates(ctx, true);
            }
            if std::env::var("AE30_DIALOG").as_deref() == Ok("save")
                && self.view.save_scene.is_none()
            {
                self.open_save();
            }
            // `AE30_COMPARE=a|b`: an edit (the reverb level), and with b
            // the original playing (A/B compare).
            if let Ok(side) = std::env::var("AE30_COMPARE") {
                let ready = self.ed.scene.is_loaded() && !self.ed.is_loading();
                if ready && !self.ed.can_compare() {
                    let p = data().table("Perf_rev").at(2).unwrap();
                    let v = self.ed.value(Target::Scene, "Perf_rev", p).unwrap_or(0);
                    self.ed.set(Target::Scene, "Perf_rev", p, (v + 20) % 128);
                    if side == "b" {
                        self.ed.compare_toggle();
                    }
                }
            }
            let dialog = std::env::var("AE30_DIALOG");
            if dialog.as_deref() == Ok("backup")
                && !self.view.backup_choice
                && self.ed.scene.is_loaded()
            {
                self.run_command(ctx, Command::Backup);
            }
            if dialog.as_deref() == Ok("zenology")
                && self.view.zenology.is_none()
                && self.ed.scene.is_loaded()
            {
                self.run_command(ctx, Command::ExportZenology);
            }
            if let Ok(f) = std::env::var("AE30_ZENOLOGY") {
                if self.view.zenology.is_none() && self.ed.scene.is_loaded() {
                    self.open_tone_backup(std::path::Path::new(&f));
                }
            }
            if dialog.as_deref() == Ok("confirm") {
                if let Some(st) = &mut self.view.restore {
                    st.do_system = st.system.is_some();
                    st.confirm = st.do_system;
                }
            }
        }
        let Some((path, at, requested)) = &mut self.shot else {
            return;
        };
        if !*requested {
            if let Ok(tab) = std::env::var("AE30_TAB") {
                self.view.tab = Tab::from_key(&tab).unwrap_or(Tab::Scene);
            }
            match std::env::var("AE30_DIALOG").as_deref() {
                Ok("prefs") => self.view.prefs = true,
                Ok("pedals") => {
                    self.view.prefs = true;
                    self.view.prefs_to_pedals = true;
                }
                Ok("about") => self.view.about = true,
                Ok("select") => {
                    self.view.pl_select = true;
                    self.view.pl_list = self.ed.playlist.current;
                    self.view.pl_selected.insert(0);
                }
                Ok("setlist") => self.view.pl_name = Some((None, String::new())),
                Ok("diff") => {
                    self.view.diff = Some(diff::DiffUi::new(
                        crate::editor::DiffSource::Current,
                        crate::editor::DiffSource::User(4),
                    ))
                }
                // Move U01-02 to U01-05.
                Ok("organize") => {
                    self.view.organize = Some(organize::OrganizeUi::new(organize::Kind::Move, 1, 4))
                }
                // The Tags… dialog for the first user scene.
                Ok("tags") => {
                    let name = self.ed.user_names[0].clone();
                    let mark = self.ed.mark(Item::UserScene(0), &name);
                    let text = mark.map(|m| m.tags.join(", ")).unwrap_or_default();
                    self.view.tag_edit = Some(TagEdit {
                        item: Item::UserScene(0),
                        title: name.clone(),
                        name,
                        text,
                    });
                }
                _ => {}
            }
            // `AE30_FAV=1`: the scene list and tone picker show favorites only.
            if std::env::var_os("AE30_FAV").is_some() {
                self.view.lib_fav = true;
                self.view.picker_fav = true;
            }
            // `AE30_BREATH=1`: a made-up phrase for the breath monitor.
            if std::env::var_os("AE30_BREATH").is_some() && self.ed.breath_log.is_empty() {
                let now = std::time::Instant::now();
                for i in 0..160u32 {
                    let t = f64::from(i) * 0.05;
                    let phrase = (t * 0.9).fract();
                    let v = if phrase > 0.85 {
                        0.0
                    } else {
                        (110.0 * (phrase / 0.85 * std::f64::consts::PI).sin()
                            + 18.0 * (t * 5.0).sin())
                        .clamp(0.0, 127.0)
                    };
                    let at = now - Duration::from_millis(u64::from(160 - i) * 50);
                    self.ed.breath_log.push_back((at, v as u8));
                }
                self.ed.breath = (100, now);
            }
            if let Ok(t) = std::env::var("AE30_PICKER") {
                self.view.tone_picker = t.parse().ok();
            }
            let ready = !self.ed.is_loading() && self.ed.scene.is_loaded();
            if (ready && at.elapsed() > Duration::from_secs(3))
                || at.elapsed() > Duration::from_secs(20)
            {
                *requested = true;
                let path = path.clone();
                let c = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.size;
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                        let _ = buf.save(&path);
                    }
                    c.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

/// "40 seconds", "about 3 minutes" style durations for the dialogs.
fn duration_words(secs: usize) -> String {
    match secs {
        0..=59 => tr!("{n} seconds", n = secs.max(5).div_ceil(5) * 5),
        60..=119 => tr("a minute or two").into(),
        _ => tr!("{n} minutes", n = secs.div_ceil(60)),
    }
}

/// Width and slot-list height for the Save dialogs: at most 420 × 300
/// points, less in a small window (the dialog must fit).
fn dialog_size(ctx: &egui::Context) -> (f32, f32) {
    let screen = ctx.content_rect();
    let width = 420.0_f32.min(screen.width() - 40.0);
    let list = (screen.height() - 300.0).clamp(110.0, 300.0);
    (width, list)
}

impl App {
    /// A modal with a text field.
    fn typing_modal(&self, _ctx: &egui::Context, id: egui::Id) -> egui::Modal {
        egui::Modal::new(id)
    }
}

/// A round colour choice; returns true when clicked.
fn accent_swatch(ui: &mut Ui, name: &str, colour: Color32, selected: bool) -> bool {
    let size = ui.spacing().interact_size.y;
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let painter = ui.painter();
    if selected {
        painter.circle_stroke(
            rect.center(),
            size * 0.5,
            egui::Stroke::new(2.0, ui.visuals().text_color()),
        );
    }
    let grow = if r.hovered() { 1.0 } else { 0.0 };
    painter.circle_filled(rect.center(), size * 0.36 + grow, colour);
    r.on_hover_text(name).clicked()
}

/// A list row: a short tag and a name.
fn lib_row(ui: &mut Ui, tag: &str, name: &str, selected: bool, dim: bool) -> egui::Response {
    lib_row_w(ui, tag, name, selected, dim, 70.0)
}

/// A list row with its favorite star and tags at the right (the tags
/// where there's room).
fn lib_row_m(
    ui: &mut Ui,
    tag: &str,
    name: &str,
    selected: bool,
    dim: bool,
    tag_w: f32,
    mark: Option<&Mark>,
) -> egui::Response {
    let r = lib_row_w(ui, tag, name, selected, dim, tag_w);
    let Some(m) = mark else { return r };
    let pal = palette(ui);
    let mut right = r.rect.right() - 8.0;
    if m.star {
        let g = ui.painter().text(
            egui::pos2(right, r.rect.center().y),
            egui::Align2::RIGHT_CENTER,
            "★",
            egui::FontId::proportional(13.0),
            pal.amber,
        );
        right = g.left() - 6.0;
    }
    if !m.tags.is_empty() {
        let name_w = ui
            .painter()
            .layout_no_wrap(name.to_string(), egui::FontId::proportional(12.5), pal.text)
            .size()
            .x;
        let room = right - (r.rect.left() + tag_w + name_w + 12.0);
        if room > 30.0 {
            let mut job = egui::text::LayoutJob::simple_singleline(
                m.tags.join(", "),
                egui::FontId::proportional(10.5),
                pal.weak,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let galley = ui.painter().layout_job(job);
            let pos = egui::pos2(
                right - galley.size().x,
                r.rect.center().y - galley.size().y / 2.0,
            );
            ui.painter().galley(pos, galley, pal.weak);
        }
    }
    r
}

/// Tone picker banks: (label, shown with `tr`; tone list key, MSB, LSB of
/// the first 128).
const TONE_BANKS: [(&str, &str, u8, u8); 6] = [
    (mark("Preset A"), "A", 71, 72),
    (mark("Preset B"), "B", 71, 73),
    (mark("Preset C"), "C", 71, 74),
    ("SuperNATURAL", "SN", 89, 66),
    (mark("Drum Kits"), "DK", 70, 66),
    (mark("User"), "U", 71, 8),
];

/// A tone picker row.
struct PickerTone {
    /// (MSB, LSB, PC)
    bank: (u8, u8, u8),
    item: Item,
    name: String,
    /// The name a mark on it is keyed by (user tones; "" for presets).
    key_name: String,
    /// Category, or the bank in lists across banks.
    cat: String,
}

/// The "★" filter chip: only favorites.
fn fav_chip(ui: &mut Ui, on: &mut bool) {
    let text = if ui.available_width() > 150.0 {
        format!("★ {}", tr("Favorites"))
    } else {
        "★".to_string()
    };
    if ui
        .add(egui::Button::new(text).selected(*on))
        .on_hover_text(tr("Show only favorites"))
        .clicked()
    {
        *on = !*on;
    }
}

/// A search field, with a tag filter after it when there are tags.
fn search_row(
    ui: &mut Ui,
    id: &str,
    search: &mut String,
    hint: &str,
    tag: &mut Option<String>,
    tags: &[String],
) {
    // A tag that's no longer used stops filtering.
    if tag
        .as_ref()
        .is_some_and(|t| !tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
    {
        *tag = None;
    }
    ui.horizontal(|ui| {
        let combo_w = if tags.is_empty() { 0.0 } else { 104.0 };
        ui.add(
            egui::TextEdit::singleline(search)
                .hint_text(hint)
                .desired_width((ui.available_width() - combo_w).max(60.0)),
        );
        if tags.is_empty() {
            return;
        }
        egui::ComboBox::from_id_salt(id)
            .width(combo_w - 12.0)
            .selected_text(tag.clone().unwrap_or_else(|| tr("All tags").into()))
            .truncate()
            .show_ui(ui, |ui| {
                ui.selectable_value(tag, None, tr("All tags"));
                for t in tags {
                    ui.selectable_value(tag, Some(t.clone()), t.as_str());
                }
            });
    });
}

/// What an empty filtered list says (`text`, translated).
fn no_marks(ui: &mut Ui, text: &str) {
    let pal = palette(ui);
    ui.label(RichText::new(text).size(12.0).color(pal.weak));
}

fn lib_row_w(
    ui: &mut Ui,
    tag: &str,
    name: &str,
    selected: bool,
    dim: bool,
    tag_w: f32,
) -> egui::Response {
    let pal = palette(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let bg = if selected {
        pal.accent_soft
    } else if r.hovered() {
        pal.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 5.0, bg);
    let font = egui::FontId::proportional(12.5);
    ui.painter().text(
        rect.left_center() + vec2(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        tag,
        egui::FontId::proportional(11.0),
        if selected { pal.accent } else { pal.weak },
    );
    ui.painter().text(
        rect.left_center() + vec2(tag_w, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        font,
        if dim { pal.weak } else { pal.text },
    );
    r
}

/// A playlist row: number, name, and where it plays from.
/// What a setlist row shows.
struct PlRow<'a> {
    num: usize,
    /// The song name, or the scene name when there's no song.
    title: &'a str,
    /// The scene name under the song name.
    sub: Option<&'a str>,
    /// Where it plays from (user scene), under the name.
    place: &'a str,
    selected: bool,
    pending: bool,
    /// Select mode: whether it's ticked.
    ticked: Option<bool>,
    /// Setlist size (1 = small).
    scale: f32,
    /// Just picked by a pedal: how strongly to light it up (0..1).
    flash: f32,
}

fn playlist_row(ui: &mut Ui, row: PlRow) -> egui::Response {
    let pal = palette(ui);
    let k = row.scale;
    let h = 44.0 * k;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let bg = if row.selected {
        pal.accent_soft
    } else if r.hovered() {
        pal.hover
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.rect_filled(rect, 6.0, bg);
    if row.flash > 0.0 {
        p.rect_filled(rect, 6.0, pal.accent.gamma_multiply(0.4 * row.flash));
    }
    let left = 34.0 * k;
    // In select mode, a tick box replaces the number.
    if let Some(on) = row.ticked {
        let b = egui::Rect::from_center_size(
            rect.left_center() + vec2(16.0 * k, 0.0),
            vec2(15.0 * k, 15.0 * k),
        );
        if on {
            p.rect_filled(b, 3.0, pal.accent);
            p.line(
                vec![
                    b.left_center() + vec2(3.0, 0.0),
                    b.center_bottom() + vec2(-1.0, -4.0),
                    b.right_top() + vec2(-3.0, 4.0),
                ],
                egui::Stroke::new(2.0, pal.on_accent),
            );
        } else {
            p.rect_stroke(
                b,
                3.0,
                egui::Stroke::new(1.5, pal.weak),
                egui::StrokeKind::Inside,
            );
        }
    } else {
        p.text(
            rect.left_center() + vec2(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            row.num.to_string(),
            egui::FontId::proportional(12.0 * k),
            if row.selected { pal.accent } else { pal.weak },
        );
    }
    // Line 1: the song (or scene) name across the whole row. Line 2: the
    // scene name (when there's a song) and where it plays from.
    let room = (rect.width() - left - 8.0).max(20.0);
    let text = |s: &str, font: egui::FontId, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(s.to_string(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let title = text(
        row.title,
        egui::FontId::new(15.0 * k, theme::semibold()),
        pal.text,
    );
    let detail = match row.sub {
        Some(scene) => format!("{scene} · {}", row.place),
        None => row.place.to_string(),
    };
    let sub = text(
        &detail,
        egui::FontId::proportional(11.5 * k),
        if row.pending { pal.amber } else { pal.weak },
    );
    let (th, sh) = (title.size().y, sub.size().y);
    let x = rect.left() + left;
    let y = rect.center().y - (th + sh) / 2.0;
    p.galley(egui::pos2(x, y), title, pal.text);
    p.galley(egui::pos2(x, y + th), sub, pal.weak);
    r
}

/// How wide `text` is at `size` pt.
fn text_width(ui: &Ui, text: String, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(text, egui::FontId::proportional(size), egui::Color32::WHITE)
        .size()
        .x
}

/// A label in a slot `width` wide, text at its left edge, so a changing
/// value doesn't move what's next to it.
fn fixed_label(ui: &mut Ui, width: f32, text: RichText) -> egui::Response {
    let h = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        vec2(width.ceil(), h),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width.ceil());
            ui.label(text)
        },
    )
    .inner
}

fn note_name(n: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    format!("{}{}", NAMES[usize::from(n % 12)], i32::from(n / 12) - 1)
}

fn safe_file_name(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "Scene".into()
    } else {
        s
    }
}

/// The tabs with their labels in the current language.
fn tab_labels() -> Vec<(Tab, &'static str)> {
    commands::TABS
        .iter()
        .map(|&(t, label, _)| (t, tr(label)))
        .collect()
}

/// Show the interface in `AE30_LANG`'s language, else the chosen one, else
/// the system's. Japanese needs a system font with its glyphs (otherwise
/// it would be boxes): without one, English.
fn apply_language(choice: Option<Lang>) {
    let want = crate::i18n::env_override()
        .or(choice)
        .unwrap_or_else(crate::i18n::system);
    let lang = if want == Lang::Ja && theme::cjk_font().is_none() {
        Lang::En
    } else {
        want
    };
    crate::i18n::set(lang);
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.started {
            self.started = true;
            theme::install(&ctx, self.prefs.look);
            self.prefs.theme.apply(&ctx);
            self.apply_knob_speed();
            // Developer aid: `AE30_DEMO=1` starts in demo mode.
            if std::env::var_os("AE30_DEMO").is_some() {
                self.connect_demo(&ctx);
            } else {
                self.connect(&ctx);
            }
        }
        if let Some(wait) = self.ed.tick() {
            ctx.request_repaint_after(wait.max(Duration::from_millis(1)));
        }
        self.auto_connect(&ctx);
        // Open on the last tab next time (screenshot runs pick their own).
        if self.view.tab != self.prefs.tab && self.shot.is_none() {
            self.prefs.tab = self.view.tab;
            self.prefs.save();
        }
        if self.ed.is_loading()
            || self.ed.breath.1.elapsed() < Duration::from_secs(3)
            || self.ed.bend.1.elapsed() < Duration::from_secs(3)
        {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        self.handle_commands(&ctx);
        self.dev_pedal(&ctx);
        self.control_tick(&ctx);
        self.updates_tick(&ctx);
        self.poll_files();

        let pal = if ctx.global_style().visuals.dark_mode {
            theme::DARK
        } else {
            theme::LIGHT
        };
        let bar = egui::Frame::new()
            .fill(pal.surface)
            .stroke(egui::Stroke::new(1.0, pal.border))
            .inner_margin(egui::Margin::symmetric(14, 8));
        // On macOS the top bar is also the title bar: align its first row
        // with the window buttons.
        let top = if cfg!(target_os = "macos") {
            bar.inner_margin(egui::Margin {
                left: 14,
                right: 14,
                top: 4,
                bottom: 8,
            })
        } else {
            bar
        };
        // Keep drawing for the first seconds: on iOS the first frames can
        // come before the window is ready, and an idle app would stay black
        // until touched.
        if self.launched.elapsed() < Duration::from_secs(6) {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let screen = ctx.content_rect();
        // Tall and not very wide (an 11-inch tablet in portrait): side panels
        // would leave the page a narrow column, so use sheets there too.
        let tall = screen.height() > screen.width() && screen.width() < 900.0;
        self.view.compact = screen.width() < 760.0 || screen.height() < 520.0 || tall;
        // Developer aid: `AE30_SHEET=scenes|setlist` opens one (compact only).
        if !self.started_sheet && self.ed.is_online() {
            self.started_sheet = true;
            self.view.sheet = match std::env::var("AE30_SHEET").as_deref() {
                Ok("scenes") => Some(Sheet::Scenes),
                Ok("setlist") => Some(Sheet::Setlist),
                _ => None,
            };
        }
        if !self.view.compact || (!self.ed.is_online() && self.started_sheet) {
            self.view.sheet = None;
        }
        egui::Panel::top("top")
            .frame(top)
            .show(ui, |ui| self.top_bar(ui));
        // Compact windows: the status bar only when it has something to say
        // (demo mode, connecting, a message, a backup).
        let quiet = self.view.compact
            && self.ed.is_online()
            && !self.ed.is_demo()
            && self.ed.backup.is_none()
            && self.ed.restore.is_none()
            && self
                .ed
                .status
                .as_ref()
                .is_none_or(|(_, at, _)| at.elapsed() >= Duration::from_secs(8))
            && !self.update_notice();
        if !quiet {
            egui::Panel::bottom("status")
                .frame(bar.inner_margin(egui::Margin::symmetric(14, 5)))
                .show(ui, |ui| self.status_bar(ui));
        }
        let live = self.view.tab == Tab::Live;
        let compact = self.view.compact;
        if compact && live && self.ed.is_online() {
            self.pedal_keys(&ctx);
            if self.view.sheet.is_none() {
                egui::Panel::bottom("setlist_bar")
                    .frame(bar.inner_margin(egui::Margin::symmetric(10, 6)))
                    .show(ui, |ui| self.setlist_bar(ui));
            }
        }
        // On the Live tab either side panel can be folded into a thin strip.
        let strip =
            |ui: &mut Ui, id: &'static str, left: bool, text: &str, tip: &str, flash: f32| {
                let frame = bar.inner_margin(egui::Margin::symmetric(4, 10));
                let mut open = false;
                let mut show = |ui: &mut Ui| {
                    ui.vertical_centered(|ui| {
                        let r = ui.button(text);
                        // A pedal press: light up the whole strip.
                        flash_over(ui, ui.max_rect(), flash * 0.6);
                        open = r.on_hover_text(tip).clicked();
                    });
                };
                if left {
                    egui::Panel::left(id)
                        .frame(frame)
                        .resizable(false)
                        .exact_size(36.0)
                        .show(ui, |ui| show(ui));
                } else {
                    egui::Panel::right(id)
                        .frame(frame)
                        .resizable(false)
                        .exact_size(36.0)
                        .show(ui, |ui| show(ui));
                }
                open
            };
        if self.ed.is_online() && !compact {
            if live && !self.prefs.live_library {
                if strip(
                    ui,
                    "library_strip",
                    true,
                    "»",
                    tr("Show the scene list"),
                    0.0,
                ) {
                    self.set_live_panels(true, self.prefs.live_setlist);
                }
            } else {
                egui::Panel::left("library")
                    .frame(bar.inner_margin(egui::Margin::symmetric(10, 6)))
                    .resizable(true)
                    .default_size(250.0)
                    .min_size(200.0)
                    .show(ui, |ui| self.library(ui));
            }
        }
        if self.ed.is_online() && live && !compact {
            self.pedal_keys(&ctx);
            if !self.prefs.live_setlist {
                let flash = self.flash(Action::is_setlist);
                if strip(
                    ui,
                    "playlist_strip",
                    false,
                    "«",
                    tr("Show the setlist"),
                    flash,
                ) {
                    self.set_live_panels(self.prefs.live_library, true);
                }
            } else {
                // Wider for bigger setlist entries (its own id per size, so
                // a size change brings its default width; still resizable).
                let k = self.prefs.setlist_size.scale();
                let width = (280.0 * (1.0 + (k - 1.0) * 0.8)).min(screen.width() * 0.45);
                egui::Panel::right(egui::Id::unique(("playlist", (k * 100.0) as u32)))
                    .frame(bar.inner_margin(egui::Margin::symmetric(10, 6)))
                    .resizable(true)
                    .default_size(width)
                    .min_size(220.0)
                    .show(ui, |ui| self.playlist(ui));
            }
        }
        let page = egui::Frame::new()
            .fill(pal.bg)
            .inner_margin(egui::Margin::same(if compact { 10 } else { 16 }));
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            if !self.ed.is_online() {
                return self.welcome(ui);
            }
            if let Some(sheet) = self.view.sheet {
                return self.sheet(ui, sheet);
            }
            egui::ScrollArea::vertical()
                .id_salt(("page", self.view.tab as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| match self.view.tab {
                    Tab::Scene => pages::scene(ui, &mut self.view, &mut self.ed),
                    Tab::Part => pages::part(ui, &mut self.view, &mut self.ed),
                    Tab::Effects => pages::effects(ui, &mut self.view, &mut self.ed),
                    Tab::Controllers => pages::controllers(ui, &mut self.view, &mut self.ed),
                    Tab::Tone => pages::tone(ui, &mut self.view, &mut self.ed),
                    Tab::System => pages::system(ui, &mut self.ed),
                    Tab::Live => pages::live(ui, &mut self.ed),
                });
        });
        self.tone_picker(&ctx);
        self.save_scene_dialog(&ctx);
        self.backup_dialog(&ctx);
        self.restore_dialog(&ctx);
        self.zenology_dialog(&ctx);
        self.save_tone_dialog(&ctx);
        self.setlist_dialogs(&ctx);
        self.tags_dialog(&ctx);
        self.organize_dialog(&ctx);
        self.diff_window(&ctx);
        self.about_dialog(&ctx);
        self.update_dialog(&ctx);
        self.preferences_window(&ctx);
        self.screenshot(&ctx);
        #[cfg(target_os = "macos")]
        {
            let state = self.menu_state();
            // The menu bar is built in one language: rebuild it after a switch.
            if self
                .native_menu
                .as_ref()
                .is_some_and(|m| m.lang != crate::i18n::current())
            {
                self.native_menu = Some(native_menu::NativeMenu::install(&ctx));
            }
            if let Some(menu) = &mut self.native_menu {
                menu.sync(&state);
            }
        }
        // Send anything the frame's edits queued without waiting a frame.
        if let Some(wait) = self.ed.tick() {
            ctx.request_repaint_after(wait.max(Duration::from_millis(1)));
        }
    }
}
