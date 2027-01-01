//! The breath monitor (System tab): what the Aerophone sends for breath
//! (CC2/CC11) over the last seconds, next to the System breath settings,
//! so a change can be tried by playing. Roland doesn't publish the curve
//! shapes, so it shows what comes out rather than drawing curves.

use std::time::{Duration, Instant};

use eframe::egui::{self, vec2, RichText, Sense, Ui};

use aerophone_core::params::data;

use super::{theme, widgets};
use crate::editor::{Editor, Target};
use crate::i18n::tr;
use crate::tr;
use theme::palette;

/// The graph's time span.
const SHOWN: Duration = Duration::from_secs(8);
/// At or above this the breath is "at the top".
const TOP: u8 = 120;

/// What the last half minute of playing looked like.
#[derive(Debug, Default, PartialEq)]
pub struct BreathStats {
    /// Highest value.
    pub peak: u8,
    /// Share of playing time (breath above 0) at the top, 0..1.
    pub at_top: f32,
    /// Seconds of playing.
    pub playing: f32,
}

/// Stats of `log` up to `now`: each value lasts until the next one.
pub fn stats(log: &[(Instant, u8)], now: Instant) -> BreathStats {
    let mut s = BreathStats::default();
    let mut top = 0.0;
    for (i, &(t, v)) in log.iter().enumerate() {
        let end = log.get(i + 1).map_or(now, |n| n.0);
        let d = end.saturating_duration_since(t).as_secs_f32().min(1.0);
        s.peak = s.peak.max(v);
        if v > 0 {
            s.playing += d;
            if v >= TOP {
                top += d;
            }
        }
    }
    if s.playing > 0.0 {
        s.at_top = top / s.playing;
    }
    s
}

/// The System settings shown with the monitor (not again below it).
pub fn is_breath_setting(label: &str) -> bool {
    matches!(label, "Breath Curve" | "Breath Adjust")
}

pub fn monitor(ui: &mut Ui, ed: &mut Editor) {
    let pal = palette(ui);
    let now = Instant::now();
    let log: Vec<(Instant, u8)> = ed.breath_log.iter().copied().collect();
    let live = ed.breath.1.elapsed() < Duration::from_secs(2);
    if live
        || log
            .last()
            .is_some_and(|(t, _)| now.duration_since(*t) < SHOWN)
    {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
    theme::card(ui).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.label(theme::section(ui, tr("Breath monitor")));
            ui.label(
                RichText::new(tr!(
                    "What the {dev} sends as you play. If the line seldom reaches the top, or gets there too easily, try another Breath Curve or Breath Adjust and play again.",
                    dev = ed.device_name()
                ))
                .size(12.0)
                .color(pal.weak),
            );
            ui.add_space(6.0);
            let w = ui.available_width().clamp(240.0, 720.0);
            let (rect, _) = ui.allocate_exact_size(vec2(w, 120.0), Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 6.0, pal.control);
            // The "top" band and grid lines at 32, 64, 96.
            let y = |v: f32| rect.bottom() - rect.height() * v / 127.0;
            p.rect_filled(
                egui::Rect::from_x_y_ranges(rect.x_range(), rect.top()..=y(f32::from(TOP))),
                6.0,
                pal.amber.gamma_multiply(0.15),
            );
            for v in [32.0, 64.0, 96.0] {
                p.line_segment(
                    [egui::pos2(rect.left(), y(v)), egui::pos2(rect.right(), y(v))],
                    egui::Stroke::new(0.5, pal.border),
                );
            }
            let x = |t: Instant| {
                let age = now.saturating_duration_since(t).as_secs_f32();
                rect.right() - rect.width() * age / SHOWN.as_secs_f32()
            };
            // A step line: each value holds until the next.
            let mut pts = Vec::new();
            let shown: Vec<&(Instant, u8)> = log
                .iter()
                .filter(|(t, _)| now.saturating_duration_since(*t) <= SHOWN + Duration::from_secs(1))
                .collect();
            for (i, &&(t, v)) in shown.iter().enumerate() {
                let x0 = x(t).max(rect.left());
                let x1 = shown.get(i + 1).map_or(rect.right(), |n| x(n.0)).max(rect.left());
                pts.push(egui::pos2(x0, y(f32::from(v))));
                pts.push(egui::pos2(x1, y(f32::from(v))));
            }
            if pts.len() >= 2 {
                p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, pal.accent)));
            } else {
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    tr("Play a few notes…"),
                    egui::FontId::proportional(13.0),
                    pal.weak,
                );
            }
            let s = stats(&log, now);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let stat = |ui: &mut Ui, label: &str, value: String| {
                    ui.label(RichText::new(label).size(12.0).color(pal.weak));
                    ui.label(RichText::new(value).size(13.0).strong());
                    ui.add_space(10.0);
                };
                stat(ui, tr("Now"), if live { ed.breath.0.to_string() } else { "–".into() });
                stat(ui, tr("Peak (30 s)"), if log.is_empty() { "–".into() } else { s.peak.to_string() });
                stat(
                    ui,
                    tr("At the top"),
                    if s.playing > 0.5 { format!("{:.0} %", s.at_top * 100.0) } else { "–".into() },
                );
                if ui.small_button(tr("Clear")).clicked() {
                    ed.breath_log.clear();
                }
            });
            ui.add_space(6.0);
            let table = data().table("Sys_common");
            let params: Vec<_> = table.fixed().filter(|p| is_breath_setting(p.label())).collect();
            widgets::grid(ui, ed, Target::System, "Sys_common", params);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_weigh_values_by_time() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // 1 s at 60, 1 s at 127, then silence.
        let log = [(at(0), 60), (at(1000), 127), (at(2000), 0)];
        let s = stats(&log, at(3000));
        assert_eq!(s.peak, 127);
        assert!((s.playing - 2.0).abs() < 0.01);
        assert!((s.at_top - 0.5).abs() < 0.01);
        assert_eq!(stats(&[], t0), BreathStats::default());
    }
}
