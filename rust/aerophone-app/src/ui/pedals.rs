//! Pedals & page turners (Live tab): keys and MIDI messages that step
//! through the setlist, their Preferences section, and the flash that shows
//! a press arrived. The MIDI matching itself is in `crate::control`.

use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::prefs::{self, Prefs};
use super::{palette, theme, App};
use crate::control::{Action, Source};
use crate::i18n::tr;

/// How long a pedal press lights up the setlist.
const FLASH: Duration = Duration::from_millis(700);

impl App {
    /// A dialog, menu or popup is open: pedals and page turners wait.
    pub(super) fn dialog_open(&self, ctx: &egui::Context) -> bool {
        let v = &self.view;
        v.tone_picker.is_some()
            || v.save_scene.is_some()
            || v.save_tone.is_some()
            || v.backup_choice
            || v.restore.is_some()
            || v.zenology.is_some()
            || v.about
            || v.prefs
            || v.update
            || v.pl_name.is_some()
            || v.pl_song.is_some()
            || v.pl_note.is_some()
            || v.pl_confirm.is_some()
            || v.tag_edit.is_some()
            || v.organize.is_some()
            || v.diff.is_some()
            || egui::Popup::is_any_open(ctx)
    }

    /// Page turners and pedals that act as keyboards (Live tab): the keys
    /// bound in Preferences, without modifiers (the menu shortcuts all have
    /// one). Not while a text field has focus; a focused slider, knob or
    /// button keeps the arrows, Space, Enter and Tab. Held keys don't repeat.
    pub(super) fn pedal_keys(&mut self, ctx: &egui::Context) {
        if !self.prefs.pedals || self.view.learn.is_some() || self.dialog_open(ctx) {
            return;
        }
        if ctx.text_edit_focused() {
            return;
        }
        let focused = ctx.memory(|m| m.focused().is_some());
        let widget_key = |k: egui::Key| {
            use egui::Key::*;
            matches!(
                k,
                ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Space | Enter | Tab
            )
        };
        let bound = |k: egui::Key| {
            Action::ALL
                .into_iter()
                .find(|a| self.prefs.keys[a.index()].contains(&k))
        };
        let mut fired = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = e
                else {
                    return true;
                };
                if modifiers.command || modifiers.ctrl || modifiers.alt || modifiers.mac_cmd {
                    return true;
                }
                if focused && widget_key(*key) {
                    return true;
                }
                let Some(a) = bound(*key) else {
                    return true;
                };
                if !repeat {
                    fired.push(a);
                }
                false
            })
        });
        for a in fired {
            self.fire(a);
        }
    }

    /// MIDI control: messages from the Aerophone and the control input,
    /// bound in Preferences (or learned there). Works on every tab.
    pub(super) fn control_tick(&mut self, ctx: &egui::Context) {
        let c = ctx.clone();
        self.control_port.sync(
            self.prefs.control_port.as_deref(),
            self.ed.port_name(),
            || Some(Box::new(move || c.request_repaint())),
        );
        if self.prefs.control_port.is_some() {
            // Retry an absent port now and then.
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        let unit = std::mem::take(&mut self.ed.channel_in);
        let msgs = unit.into_iter().map(|m| (Source::Aerophone, m)).chain(
            self.control_port
                .take()
                .into_iter()
                .map(|m| (Source::Control, m)),
        );
        let now = std::time::Instant::now();
        let act = self.prefs.pedals && !self.dialog_open(ctx) && self.ed.is_online();
        let mut fired = Vec::new();
        let learning = self.view.learn.is_some();
        for (src, m) in msgs {
            // Always fed, so a controller's state is known.
            let a = self.control.feed(&m, src, now, &self.prefs.midi);
            if let Some(a) = a.filter(|_| act && !learning) {
                fired.push(a);
            }
            if let Some((a, true)) = self.view.learn {
                if let Some(t) = crate::control::learnable(&m, src) {
                    let list = &mut self.prefs.midi[a.index()];
                    if !list.contains(&t) {
                        list.push(t);
                    }
                    crate::editor::log(format_args!("learned {} for {}", t.label(), a.label()));
                    self.prefs.save();
                    self.view.learn = None;
                }
            }
        }
        for a in fired {
            self.fire(a);
        }
        if let Some((_, at)) = self.view.flash {
            if at.elapsed() < FLASH {
                ctx.request_repaint_after(Duration::from_millis(16));
            } else {
                self.view.flash = None;
            }
        }
    }

    /// Developer aid for screenshots: `AE30_PEDAL=PageDown` (a key name)
    /// presses that key once, shortly before the screenshot is taken.
    pub(super) fn dev_pedal(&mut self, ctx: &egui::Context) {
        let Some((_, at, false)) = &self.shot else {
            return;
        };
        let Some(key) = std::env::var("AE30_PEDAL")
            .ok()
            .and_then(|k| egui::Key::from_name(&k))
        else {
            return;
        };
        let ready = !self.ed.is_loading() && self.ed.scene.is_loaded();
        if ready && at.elapsed() > Duration::from_millis(2850) && !self.dev_pedal_done {
            self.dev_pedal_done = true;
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
            });
        }
    }

    /// Do what a pedal, key or MIDI message is bound to.
    pub(super) fn fire(&mut self, a: Action) {
        crate::editor::log(format_args!("pedal: {}", a.label()));
        if a.is_setlist() {
            self.ed.playlist_step(a.dir());
        } else if self.ed.scene.is_loaded() {
            self.ed.step_scene(a.dir());
        }
        self.view.flash = Some((a, std::time::Instant::now()));
    }

    /// How strongly to light up what `which` matches (0 = not at all).
    pub(super) fn flash(&self, which: impl Fn(Action) -> bool) -> f32 {
        match self.view.flash {
            Some((a, at)) if which(a) => {
                1.0 - (at.elapsed().as_secs_f32() / FLASH.as_secs_f32()).min(1.0)
            }
            _ => 0.0,
        }
    }
}

/// Light up `rect` with the accent colour, by `amount` (0..1): feedback for
/// a pedal press.
pub(super) fn flash_over(ui: &Ui, rect: egui::Rect, amount: f32) {
    if amount > 0.0 {
        let pal = palette(ui);
        ui.painter()
            .rect_filled(rect, 6.0, pal.accent.gamma_multiply(0.55 * amount));
    }
}

impl App {
    /// Preferences ▸ Pedals & Page Turners. Changes go into `p`, except
    /// what MIDI Learn binds (`control_tick` saves that itself).
    pub(super) fn pedal_settings(&mut self, ui: &mut Ui, p: &mut Prefs) {
        let pal = palette(ui);
        // Learn a key: the next key pressed without modifiers (Escape cancels).
        if let Some((a, false)) = self.view.learn {
            let key = ui.ctx().input_mut(|i| {
                let mut got = None;
                i.events.retain(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if got.is_none()
                        && !(modifiers.command
                            || modifiers.ctrl
                            || modifiers.alt
                            || modifiers.mac_cmd) =>
                    {
                        got = Some(*key);
                        false
                    }
                    _ => true,
                });
                got
            });
            match key {
                Some(egui::Key::Escape) => self.view.learn = None,
                Some(k) => {
                    // A key does one thing.
                    for list in p.keys.iter_mut() {
                        list.retain(|&x| x != k);
                    }
                    p.keys[a.index()].push(k);
                    self.view.learn = None;
                }
                None => {}
            }
        }

        let r = ui.label(theme::title(tr("Pedals & Page Turners"), 16.0));
        if std::mem::take(&mut self.view.prefs_to_pedals) {
            r.scroll_to_me(Some(Align::TOP));
        }
        ui.add_space(4.0);
        ui.checkbox(
            &mut p.pedals,
            tr("Step through the setlist with pedals, page turners and MIDI"),
        );
        ui.label(
            RichText::new(tr(
                "Keys work on the Live tab while no text field is active. MIDI works on every tab, from the Aerophone itself (S1/S2 set to send a CC, for instance) or from the control input.",
            ))
            .size(11.5)
            .color(pal.weak),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Control input"));
            let shown = p.control_port.clone().unwrap_or_else(|| tr("None").into());
            let busy = self.ed.port_name().map(str::to_string);
            egui::ComboBox::from_id_salt("control_port")
                .selected_text(&shown)
                .truncate()
                .width(200.0_f32.min(ui.available_width() - 8.0))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.control_port, None, tr("None"));
                    let ins = crate::midi::list_ports()
                        .map(|(ins, _)| ins)
                        .unwrap_or_default();
                    for l in ins.into_iter().filter(|l| Some(l) != busy.as_ref()) {
                        let label = l.clone();
                        ui.selectable_value(&mut p.control_port, Some(l), label);
                    }
                });
            if p.control_port.is_some() && p.control_port == self.prefs.control_port {
                let (text, colour) = match (&self.control_port.port, &self.control_port.error) {
                    (Some(_), _) => (tr("Listening").to_string(), pal.good),
                    (None, Some(e)) => (e.clone(), pal.amber),
                    (None, None) => (tr("Opening…").to_string(), pal.weak),
                };
                ui.label(RichText::new(text).size(11.5).color(colour));
            }
        });
        ui.add_space(6.0);
        for a in Action::ALL {
            ui.label(RichText::new(tr(a.label())).family(theme::semibold()));
            egui::Grid::new(("pedal_binds", a.index()))
                .num_columns(3)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for midi in [false, true] {
                        ui.label(RichText::new(if midi { "MIDI" } else { tr("Keys") }).color(pal.weak));
                        ui.horizontal(|ui| {
                            let learning = self.view.learn == Some((a, midi));
                            let text = match (learning, midi) {
                                (true, false) => tr("Press a key…"),
                                (true, true) => tr("Send MIDI…"),
                                (false, _) => tr("Learn"),
                            };
                            let tip = if midi {
                                tr("Binds the next Note On, controller or Program Change from the Aerophone or the control input")
                            } else {
                                tr("Binds the next key pressed (Escape cancels)")
                            };
                            if ui
                                .add(egui::Button::new(text).selected(learning))
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.view.learn = (!learning).then_some((a, midi));
                            }
                            let has = if midi {
                                !p.midi[a.index()].is_empty()
                            } else {
                                !p.keys[a.index()].is_empty()
                            };
                            if ui.add_enabled(has, egui::Button::new(tr("Clear"))).clicked() {
                                if midi {
                                    p.midi[a.index()].clear();
                                } else {
                                    p.keys[a.index()].clear();
                                }
                            }
                        });
                        let bound: Vec<String> = if midi {
                            p.midi[a.index()].iter().map(|t| t.label()).collect()
                        } else {
                            p.keys[a.index()]
                                .iter()
                                .map(|&k| prefs::key_label(k).to_string())
                                .collect()
                        };
                        if bound.is_empty() {
                            ui.label(RichText::new("—").color(pal.weak));
                        } else {
                            ui.label(bound.join(", "));
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(4.0);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if ui
                .button(tr("Default Keys"))
                .on_hover_text(tr(
                    "Page Down, → or Space: next entry. Page Up or ←: previous entry.",
                ))
                .clicked()
            {
                p.keys = prefs::default_keys();
            }
        });
    }
}
