//! The Move / Swap / Copy dialog for user scenes (scene list context menu,
//! or dragging a scene onto another on desktop). The work itself is
//! `editor::organize`.

use eframe::egui::{self, RichText, Ui};

use super::{dialog_size, lib_row, theme, widgets, App};
use crate::editor::{slot_label, SlotOp};
use crate::i18n::{mark, tr};
use crate::tr;
use theme::palette;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Move,
    Swap,
    Copy,
}

const KINDS: [(Kind, &str); 3] = [
    (Kind::Move, mark("Move")),
    (Kind::Swap, mark("Swap")),
    (Kind::Copy, mark("Copy")),
];

/// The dialog's state.
pub struct OrganizeUi {
    pub kind: Kind,
    pub from: u16,
    pub to: u16,
    /// Scroll the slot list to `to` (when opened).
    pub scroll: bool,
}

impl OrganizeUi {
    pub fn new(kind: Kind, from: u16, to: u16) -> Self {
        OrganizeUi {
            kind,
            from,
            to,
            scroll: true,
        }
    }

    fn op(&self) -> SlotOp {
        match self.kind {
            Kind::Move => SlotOp::Move {
                from: self.from,
                to: self.to,
            },
            Kind::Swap => SlotOp::Swap(self.from, self.to),
            Kind::Copy => SlotOp::Copy {
                from: self.from,
                to: self.to,
            },
        }
    }
}

/// Dragging a user scene in the scene list (desktop only: on touch screens
/// a drag scrolls the list).
pub const DRAG_SCENES: bool = !cfg!(any(target_os = "ios", target_os = "android"));

/// A user scene being dragged (its slot).
#[derive(Clone, Copy)]
pub struct DraggedScene(pub u16);

impl App {
    /// The entries for a user scene's context menu.
    pub(super) fn organize_menu(&mut self, ui: &mut Ui, n: u16) {
        let online = self.ed.is_online() && !self.ed.library_busy();
        for (kind, label) in [
            (Kind::Move, tr("Move to…")),
            (Kind::Swap, tr("Swap with…")),
            (Kind::Copy, tr("Copy to…")),
        ] {
            if ui.add_enabled(online, egui::Button::new(label)).clicked() {
                self.view.organize = Some(OrganizeUi::new(kind, n, n));
                ui.close();
            }
        }
    }

    /// A user scene row in the scene list: drag it onto another (desktop).
    pub(super) fn organize_drag(&mut self, ui: &Ui, r: &egui::Response, n: u16, name: &str) {
        if !DRAG_SCENES || !self.ed.is_online() || self.ed.library_busy() {
            return;
        }
        let pal = palette(ui);
        if r.drag_started() {
            r.dnd_set_drag_payload(DraggedScene(n));
        }
        if r.dragged() {
            if let Some(p) = ui.ctx().pointer_interact_pos() {
                let layer =
                    egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("scene_drag"));
                let painter = ui.ctx().layer_painter(layer);
                let text = format!("{}  {}", slot_label(n), name.trim_end());
                let galley =
                    painter.layout_no_wrap(text, egui::FontId::proportional(12.5), pal.text);
                let rect = egui::Rect::from_min_size(
                    p + egui::vec2(12.0, 4.0),
                    galley.size() + egui::vec2(16.0, 8.0),
                );
                painter.rect_filled(rect, 5.0, pal.raised);
                painter.rect_stroke(
                    rect,
                    5.0,
                    egui::Stroke::new(1.0, pal.accent),
                    egui::StrokeKind::Inside,
                );
                painter.galley(rect.min + egui::vec2(8.0, 4.0), galley, pal.text);
            }
        }
        if let Some(from) = r.dnd_hover_payload::<DraggedScene>() {
            if from.0 != n {
                ui.painter().rect_stroke(
                    r.rect,
                    5.0,
                    egui::Stroke::new(1.5, pal.accent),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if let Some(from) = r.dnd_release_payload::<DraggedScene>() {
            if from.0 != n {
                self.view.organize = Some(OrganizeUi::new(Kind::Move, from.0, n));
            }
        }
    }

    pub(super) fn organize_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.view.organize.take() else {
            return;
        };
        let (width, list_height) = dialog_size(ctx);
        let mut done = None;
        let modal = egui::Modal::new(egui::Id::unique("organize")).show(ctx, |ui| {
            let pal = palette(ui);
            let ed = &self.ed;
            let name = |n: u16| {
                let s = ed.user_names[usize::from(n)].trim_end();
                if s.is_empty() {
                    slot_label(n)
                } else {
                    format!("“{s}”")
                }
            };
            let empty = |n: u16| {
                let s = ed.user_names[usize::from(n)].trim_end();
                s.is_empty() || s == "INIT SCENE"
            };
            ui.set_width(width);
            ui.label(theme::title(
                tr!(
                    "{name} ({slot})",
                    name = name(st.from),
                    slot = slot_label(st.from)
                ),
                17.0,
            ));
            ui.add_space(6.0);
            let kinds: Vec<(Kind, &str)> = KINDS.iter().map(|&(k, l)| (k, tr(l))).collect();
            widgets::segmented(ui, &mut st.kind, &kinds);
            ui.add_space(2.0);
            ui.label(
                RichText::new(match st.kind {
                    Kind::Move => tr("Put it in another slot; the scenes in between move up or down one slot to make room."),
                    Kind::Swap => tr("Trade places with the scene in another slot. Swap with an empty slot to move a scene without shifting others."),
                    Kind::Copy => tr("Put a copy in another slot, replacing what's there."),
                })
                .size(12.0)
                .color(pal.weak),
            );
            ui.add_space(6.0);
            ui.label(theme::section(ui, tr("To")));
            let mut list = egui::ScrollArea::vertical()
                .id_salt("organize_slots")
                .max_height(list_height)
                .auto_shrink([false, false]);
            if std::mem::take(&mut st.scroll) {
                // Open with the chosen slot in the middle.
                let row = 22.0 + ui.spacing().item_spacing.y;
                list = list
                    .vertical_scroll_offset((f32::from(st.to) * row - list_height / 2.0).max(0.0));
            }
            list.show_rows(ui, 22.0, 600, |ui, range| {
                for n in range {
                    let n = n as u16;
                    let shown = if empty(n) {
                        tr("(empty)").to_string()
                    } else {
                        ed.user_names[usize::from(n)].clone()
                    };
                    let dim = empty(n) || n == st.from;
                    if lib_row(ui, &slot_label(n), &shown, st.to == n, dim).clicked() {
                        st.to = n;
                    }
                }
            });
            ui.add_space(6.0);
            let op = st.op();
            let writes = op.writes();
            let (from, to) = (st.from, st.to);
            let what = match st.kind {
                _ if writes == 0 => tr("Choose a slot.").to_string(),
                Kind::Move if to > from => tr!(
                    "{name} goes to {to}; the {n} scenes after it move up one slot.",
                    name = name(from),
                    to = slot_label(to),
                    n = from.abs_diff(to)
                ),
                Kind::Move => tr!(
                    "{name} goes to {to}; the {n} scenes before it move down one slot.",
                    name = name(from),
                    to = slot_label(to),
                    n = from.abs_diff(to)
                ),
                Kind::Swap => tr!(
                    "{a} and {b} trade places.",
                    a = name(from),
                    b = name(to)
                ),
                Kind::Copy => tr!("{name} is copied to {to}.", name = name(from), to = slot_label(to)),
            };
            ui.label(what);
            if st.kind == Kind::Copy && writes > 0 && !empty(to) {
                ui.label(
                    RichText::new(tr!("This replaces {name}.", name = name(to)))
                        .color(pal.amber),
                );
            }
            if writes > 0 {
                let secs = op.reads().len() + writes * 2;
                ui.label(
                    RichText::new(tr!(
                        "Each scene is checked after writing. A safety backup of the {n} slots involved is saved first (takes about {time}).",
                        n = op.reads().len(),
                        time = super::duration_words(secs)
                    ))
                    .size(12.0)
                    .color(pal.weak),
                );
            }
            if ed.dirty {
                ui.label(
                    RichText::new(tr(
                        "Unsaved changes to the current scene will be lost.",
                    ))
                    .size(12.0)
                    .color(pal.amber),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = match st.kind {
                    Kind::Move => tr("Move"),
                    Kind::Swap => tr("Swap"),
                    Kind::Copy => tr("Copy"),
                };
                if ui
                    .add_enabled(writes > 0, theme::primary(ui, label))
                    .clicked()
                {
                    done = Some(Some(op));
                }
                if ui.button(tr("Cancel")).clicked() {
                    done = Some(None);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(None);
        }
        match done {
            Some(Some(op)) => self.ed.start_organize(op),
            Some(None) => {}
            None => self.view.organize = Some(st),
        }
    }
}
