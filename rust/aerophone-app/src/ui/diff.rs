//! The Compare Scenes window: two scenes side by side, only the settings
//! that differ. The current scene follows edits as you make them.

use eframe::egui::{self, RichText, Ui};

use super::{files, theme, App};
use crate::editor::{slot_label, DiffSource, Editor};
use crate::i18n::{tr, trn};
use crate::tr;
use theme::palette;

pub struct DiffUi {
    pub a: DiffSource,
    pub b: DiffSource,
}

impl DiffUi {
    pub fn new(a: DiffSource, b: DiffSource) -> Self {
        DiffUi { a, b }
    }
}

/// What to call a source in the pickers.
fn source_label(ed: &Editor, s: &DiffSource) -> String {
    match s {
        DiffSource::Current => tr!("Current scene: {name}", name = ed.scene_name().trim_end()),
        DiffSource::Original => tr("Original (as loaded)").into(),
        DiffSource::User(n) => {
            let name = ed.user_names[usize::from(*n)].trim_end().to_string();
            format!(
                "{} {}",
                slot_label(*n),
                if name.is_empty() { "…" } else { &name }
            )
        }
        DiffSource::File(i) => ed
            .diff_file()
            .and_then(|(f, v)| v.get(*i).map(|(l, _)| format!("{f}: {l}")))
            .unwrap_or_default(),
    }
}

/// A picker for one side.
fn picker(ui: &mut Ui, ed: &Editor, id: &str, s: &mut DiffSource) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(source_label(ed, s))
        .width(ui.available_width().min(320.0))
        .height(420.0)
        .truncate()
        .show_ui(ui, |ui| {
            ui.selectable_value(
                s,
                DiffSource::Current,
                source_label(ed, &DiffSource::Current),
            );
            if ed.original_scene().is_some() {
                ui.selectable_value(s, DiffSource::Original, tr("Original (as loaded)"));
            }
            if let Some((_, v)) = ed.diff_file() {
                ui.separator();
                for i in 0..v.len() {
                    let src = DiffSource::File(i);
                    let label = source_label(ed, &src);
                    ui.selectable_value(s, src, label);
                }
            }
            ui.separator();
            for n in 0..600u16 {
                let name = ed.user_names[usize::from(n)].trim_end();
                if name.is_empty() || name == "INIT SCENE" {
                    continue;
                }
                let src = DiffSource::User(n);
                let label = source_label(ed, &src);
                ui.selectable_value(s, src, label);
            }
        });
}

impl App {
    pub(super) fn diff_file_opened(&mut self, path: &std::path::Path) {
        if self.ed.diff_open_file(path) {
            if let Some(d) = &mut self.view.diff {
                d.b = DiffSource::File(0);
            }
        }
    }

    pub(super) fn diff_window(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.view.diff.take() else {
            return;
        };
        let mut open = true;
        let screen = ctx.content_rect();
        let a = self.ed.diff_scene(&st.a);
        let b = self.ed.diff_scene(&st.b);
        egui::Window::new(tr("Compare Scenes"))
            .id(egui::Id::unique("diff_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_size([
                620.0_f32.min(screen.width() - 30.0),
                520.0_f32.min(screen.height() - 80.0),
            ])
            .show(ctx, |ui| {
                let pal = palette(ui);
                let ed = &self.ed;
                egui::Grid::new("diff_pick").num_columns(2).show(ui, |ui| {
                    ui.label(RichText::new("A").strong());
                    picker(ui, ed, "diff_a", &mut st.a);
                    ui.end_row();
                    ui.label(RichText::new("B").strong());
                    picker(ui, ed, "diff_b", &mut st.b);
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.button(tr("Swap A and B")).clicked() {
                        std::mem::swap(&mut st.a, &mut st.b);
                    }
                    if ui
                        .button(tr("Open File…"))
                        .on_hover_text(tr("Compare with a scene from a .syx scene file or backup"))
                        .clicked()
                    {
                        files::open(files::Open::DiffFile);
                    }
                });
                ui.separator();
                let (Some(a), Some(b)) = (&a, &b) else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if ed.is_online() {
                            tr("Reading the scene from the Aerophone…")
                        } else {
                            tr("Connect the Aerophone to read its scenes.")
                        });
                    });
                    return;
                };
                let rows = ed.scene_diff(a, b);
                if rows.is_empty() {
                    ui.label(tr("These scenes are the same."));
                    return;
                }
                ui.label(
                    RichText::new(trn(
                        rows.len(),
                        "{n} setting differs",
                        "{n} settings differ",
                    ))
                    .color(pal.weak),
                );
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("diff_rows")
                            .num_columns(4)
                            .striped(true)
                            .spacing([14.0, 6.0])
                            .show(ui, |ui| {
                                for h in [tr("Section"), tr("Setting"), "A", "B"] {
                                    ui.label(RichText::new(h).size(12.0).color(pal.weak));
                                }
                                ui.end_row();
                                let mut last = String::new();
                                for r in &rows {
                                    let first = r.section != last;
                                    ui.label(if first {
                                        RichText::new(&r.section).strong()
                                    } else {
                                        RichText::new("")
                                    });
                                    last.clone_from(&r.section);
                                    ui.label(&r.setting);
                                    ui.label(RichText::new(&r.a).color(pal.accent));
                                    ui.label(RichText::new(&r.b).color(pal.amber));
                                    ui.end_row();
                                }
                            });
                    });
            });
        if open {
            self.view.diff = Some(st);
        }
    }
}
