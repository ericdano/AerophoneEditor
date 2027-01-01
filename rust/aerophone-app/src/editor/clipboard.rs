//! Copy and paste of scene sections (a part, an effect, all effects, a
//! controller's assignments, all controllers) and of tones, between parts
//! and between scenes. The clipboard lives in the editor (not the system
//! clipboard): what's copied stays while you pick another scene. A paste
//! writes the differing blocks into the Temporary Scene/Tone and undoes as
//! one step.

use std::time::Instant;

use aerophone_core::image::Image;

use super::{Editor, Target, SETTLE};
use crate::i18n::{mark, tr};
use crate::tr;

/// What can be copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Section {
    /// Part 1..5: its settings, EQ and MFX.
    Part(u8),
    /// A part's MFX (1..5).
    Mfx(u8),
    Ifx,
    Chorus,
    Delay,
    Reverb,
    /// Every effect: MFX 1-5, IFX, chorus, delay, reverb.
    Effects,
    /// One controller's assignments (a `Perf_as_…`/`Perf_midi_…` block).
    Controller(String),
    /// Every controller assignment, sound and MIDI.
    Controllers,
    /// Part 1..4's tone (ZEN-Core tones only).
    Tone(u8),
}

/// The Controllers tab's controllers: (key, name); show names with `tr`.
pub const CONTROLLERS: [(&str, &str); 18] = [
    ("breath_1", mark("Breath")),
    ("bite_1", mark("Bite Down")),
    ("bite_2", mark("Bite Up")),
    ("sw_1", mark("S1 Button")),
    ("sw_2", mark("S2 Button")),
    ("key_1", mark("Side Key X")),
    ("key_2", mark("Side Key C1")),
    ("key_3", mark("Side Key C2")),
    ("key_4", mark("Side Key C3")),
    ("key_5", mark("Side Key C4")),
    ("key_6", mark("Side Key C5")),
    ("key_7", mark("Side Key Tc")),
    ("key_8", mark("Side Key Ta")),
    ("wheel_1", mark("Wheel Down")),
    ("wheel_2", mark("Wheel Up")),
    ("pad_1", mark("Thumb Pad")),
    ("motion_1", mark("Motion")),
    ("ctrl", mark("MIDI Control Mode")),
];

const FX: [&str; 4] = ["Perf_ifx", "Perf_cho", "Perf_dly", "Perf_rev"];

impl Section {
    fn target(&self) -> Target {
        match self {
            Section::Tone(p) => Target::Tone(*p),
            _ => Target::Scene,
        }
    }

    /// The blocks it covers, in layout order.
    pub fn blocks(&self, img: &Image) -> Vec<String> {
        let all = img.blocks.iter().map(|b| b.name().to_string());
        match self {
            Section::Part(n) => ["part", "eq", "mfx"]
                .iter()
                .map(|k| format!("Perf_{k}_{n}"))
                .collect(),
            Section::Mfx(n) => vec![format!("Perf_mfx_{n}")],
            Section::Ifx => vec![FX[0].into()],
            Section::Chorus => vec![FX[1].into()],
            Section::Delay => vec![FX[2].into()],
            Section::Reverb => vec![FX[3].into()],
            Section::Effects => all
                .filter(|b| b.starts_with("Perf_mfx_") || FX.contains(&b.as_str()))
                .collect(),
            Section::Controller(b) => vec![b.clone()],
            Section::Controllers => all
                .filter(|b| b.starts_with("Perf_as_") || b.starts_with("Perf_midi_"))
                .collect(),
            Section::Tone(_) => all.collect(),
        }
    }

    /// Whether what's copied from `self` can go into `other`: the same
    /// kind of section with the same kind of blocks.
    fn fits(&self, other: &Section, img: &Image) -> bool {
        let same_kind = std::mem::discriminant(self) == std::mem::discriminant(other);
        let tables = |s: &Section, img: &Image| -> Vec<String> {
            s.blocks(img)
                .iter()
                .filter_map(|b| img.block(b).map(|b| b.entry.table.clone()))
                .collect()
        };
        same_kind && tables(self, img) == tables(other, img)
    }

    /// What to call it ("Part 2", "Reverb", …).
    pub fn label(&self) -> String {
        match self {
            Section::Part(n) => tr!("Part {n}", n = n),
            Section::Mfx(n) => tr!("Part {n} MFX", n = n),
            Section::Ifx => tr("Insert (IFX)").into(),
            Section::Chorus => tr("Chorus").into(),
            Section::Delay => tr("Delay").into(),
            Section::Reverb => tr("Reverb").into(),
            Section::Effects => tr("All effects").into(),
            Section::Controller(b) => controller_label(b),
            Section::Controllers => tr("All controllers").into(),
            Section::Tone(n) => tr!("Part {n}'s tone", n = n),
        }
    }
}

/// "Side Key C1 (MIDI)" for `Perf_midi_key_2`.
pub(super) fn controller_label(block: &str) -> String {
    let midi = block.starts_with("Perf_midi_");
    let key = block
        .trim_start_matches("Perf_midi_")
        .trim_start_matches("Perf_as_");
    let key = if key.starts_with("ctrl_") {
        "ctrl"
    } else {
        key
    };
    let name = CONTROLLERS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or(key, |(_, n)| tr(n));
    if midi && key != "ctrl" {
        tr!("{name} (MIDI)", name)
    } else {
        name.to_string()
    }
}

/// Something copied.
#[derive(Debug, Clone)]
pub struct Clip {
    pub section: Section,
    /// The copied blocks' bytes, in `section.blocks()` order.
    data: Vec<Vec<u8>>,
    /// The scene (or tone) it came from.
    pub from: String,
}

impl Editor {
    fn section_image(&self, s: &Section) -> Option<&Image> {
        let img = self.image(s.target());
        (img.is_loaded() && (!matches!(s, Section::Tone(p) if !self.tone_editable(*p))))
            .then_some(img)
    }

    /// Whether `s` is there to copy now.
    pub fn can_copy(&self, s: &Section) -> bool {
        self.section_image(s).is_some()
    }

    /// Put `s` on the clipboard.
    pub fn copy_section(&mut self, s: Section) {
        let Some(img) = self.section_image(&s) else {
            return self.warn(tr("That hasn't finished loading."));
        };
        let data = s
            .blocks(img)
            .iter()
            .filter_map(|b| img.block(b).map(|b| b.data.clone()))
            .collect();
        let from = match s {
            Section::Tone(p) => self.tone_label(p),
            _ => self.scene_name(),
        };
        self.tell(tr!(
            "Copied {what} from “{from}”",
            what = s.label(),
            from = from.trim_end()
        ));
        self.clipboard = Some(Clip {
            section: s,
            data,
            from: from.trim_end().to_string(),
        });
    }

    /// Whether the clipboard can be pasted into `s`.
    pub fn can_paste(&self, s: &Section) -> bool {
        let (Some(c), Some(img)) = (&self.clipboard, self.section_image(s)) else {
            return false;
        };
        c.section.fits(s, img)
    }

    /// Write the clipboard into `s` (one undo step).
    pub fn paste_section(&mut self, s: Section) {
        if !self.can_paste(&s) {
            return;
        }
        let t = s.target();
        if self.compare_refuses(Some(t)) {
            return;
        }
        let blocks = s.blocks(self.image(t));
        if blocks.iter().any(|b| self.part1_locked(t, b)) {
            return;
        }
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        let label = tr!("Paste {what}", what = s.label());
        let group = self.next_group();
        let mut tone_changed = Vec::new();
        for (b, data) in blocks.iter().zip(&clip.data) {
            let img = self.image_of(t);
            let Some(i) = img.index(b) else { continue };
            let old = img.blocks[i].data.clone();
            if &old == data {
                continue;
            }
            let addr = img.blocks[i].addr;
            img.apply(addr, data);
            if let Some(n) = b
                .strip_prefix("Perf_part_")
                .and_then(|n| n.parse::<u8>().ok())
            {
                if old.get(2..5) != data.get(2..5) {
                    tone_changed.push(n);
                }
            }
            self.session.write(addr, data, false);
            self.push_edit(t, addr, old, data.clone(), &label, group);
        }
        self.dirty = true;
        for n in tone_changed.into_iter().filter(|n| (1..=4).contains(n)) {
            self.tone_reload[usize::from(n - 1)] = Some(Instant::now() + SETTLE);
        }
        self.tell(tr!(
            "Pasted {what} from “{from}” into {into}",
            what = clip.section.label(),
            from = clip.from,
            into = s.label()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aerophone_core::image::Area;
    use aerophone_core::params::data;

    fn editor() -> Editor {
        let mut ed = Editor::new();
        for (a, n) in ed.scene.missing_reads() {
            ed.scene.apply(a, &vec![0; n as usize]);
        }
        ed
    }

    #[test]
    fn paste_a_part_into_another_and_undo_it_at_once() {
        let mut ed = editor();
        let p = data().table("Perf_part").at(7).unwrap().clone();
        let eq = data().table("Perf_eq").params[0].clone();
        let p0 = ed.value(Target::Scene, "Perf_part_3", &p);
        let eq0 = ed.value(Target::Scene, "Perf_eq_3", &eq);
        ed.set(Target::Scene, "Perf_part_1", &p, 40);
        ed.set(Target::Scene, "Perf_eq_1", &eq, 1);
        ed.copy_section(Section::Part(1));
        assert!(ed.can_paste(&Section::Part(3)));
        assert!(!ed.can_paste(&Section::Reverb));
        let before = ed.undo.len();
        ed.paste_section(Section::Part(3));
        assert_eq!(ed.value(Target::Scene, "Perf_part_3", &p), Some(40));
        assert_eq!(ed.value(Target::Scene, "Perf_eq_3", &eq), Some(1));
        assert_eq!(ed.undo.len(), before + 2);
        ed.undo();
        assert_eq!(ed.value(Target::Scene, "Perf_part_3", &p), p0);
        assert_eq!(ed.value(Target::Scene, "Perf_eq_3", &eq), eq0);
        assert_eq!(ed.undo.len(), before);
        ed.redo();
        assert_eq!(ed.value(Target::Scene, "Perf_part_3", &p), Some(40));
        assert_eq!(ed.value(Target::Scene, "Perf_eq_3", &eq), Some(1));
    }

    #[test]
    fn sections_fit_only_their_own_kind() {
        let ed = editor();
        let img = &ed.scene;
        assert!(Section::Mfx(1).fits(&Section::Mfx(4), img));
        assert!(!Section::Mfx(1).fits(&Section::Ifx, img));
        let key = |b: &str| Section::Controller(b.into());
        assert!(key("Perf_as_key_1").fits(&key("Perf_as_key_5"), img));
        assert!(!key("Perf_as_key_1").fits(&key("Perf_midi_key_1"), img));
        assert_eq!(Section::Effects.blocks(img).len(), 9);
        assert!(Section::Controllers.blocks(img).len() > 30);
        assert_eq!(Area::TempScene, img.area);
    }
}
