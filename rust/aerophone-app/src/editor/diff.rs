//! Comparing two scenes setting by setting: the current scene, the
//! original it was loaded as, a stored user scene (read from the unit on
//! demand), or a scene from a `.syx` file.

use std::collections::HashMap;

use aerophone_core::image::{Area, Block, Image};
use aerophone_core::params::{data, Param};
use aerophone_core::syx;

use super::{clipboard, Editor};
use crate::i18n::tr;
use crate::tr;

/// Reads of stored scenes to compare.
pub(super) const TAG_PEEK: u64 = 400;

/// One setting that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    /// Where it is ("Part 2", "Reverb", "Breath (MIDI)").
    pub section: String,
    pub setting: String,
    pub a: String,
    pub b: String,
}

/// A scene to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffSource {
    /// The Temporary Scene, with its edits.
    Current,
    /// The scene as loaded (A/B compare's B).
    Original,
    /// User scene 0..600, as stored.
    User(u16),
    /// Scene `n` of the file opened for comparing.
    File(usize),
}

/// User scenes read for comparing, and scenes from a file.
#[derive(Debug, Default)]
pub struct Peeks {
    pub(super) scenes: HashMap<u16, Image>,
    /// The scene being read.
    pub(super) reading: Option<Image>,
    /// Scenes from a `.syx` file: (file name, [(label, scene)]).
    pub file: Option<(String, Vec<(String, Image)>)>,
}

/// What to call a scene block.
pub fn section_name(block: &str) -> String {
    let n = block.rsplit('_').next().unwrap_or("");
    match block {
        "Perf_common" => tr("Scene").into(),
        "Perf_ifx" => tr("Insert (IFX)").into(),
        "Perf_cho" => tr("Chorus").into(),
        "Perf_dly" => tr("Delay").into(),
        "Perf_rev" => tr("Reverb").into(),
        b if b.starts_with("Perf_part_") => tr!("Part {n}", n),
        b if b.starts_with("Perf_eq_") => tr!("Part {n} EQ", n),
        b if b.starts_with("Perf_mfx_") => tr!("Part {n} MFX", n),
        b if b.starts_with("Perf_midi_ctrl_") => tr!("MIDI Control {n}", n),
        b => clipboard::controller_label(b),
    }
}

/// The effect type byte of an effect block (None for other blocks).
fn fx_type_off(b: &Block) -> Option<u32> {
    match b.entry.table.as_str() {
        "Perf_mfx" | "Perf_ifx" => Some(0),
        "Perf_cho" | "Perf_dly" | "Perf_rev" => Some(1),
        _ => None,
    }
}

/// The parameters of `b` that apply to its data (effect blocks: those of
/// its type).
fn params_of(b: &Block) -> Vec<&'static Param> {
    let table = b.table;
    match fx_type_off(b) {
        Some(off) => {
            let ty = table.at(off).and_then(|p| p.get(&b.data)).unwrap_or(0);
            let mut v: Vec<&Param> = table.fixed().collect();
            // A Thru effect's parameter slots hold whatever the unit left
            // there (it rewrites them on store), so they don't count.
            if ty != 0 {
                v.extend(table.for_fx(ty as u16));
            }
            v
        }
        None => table.params.iter().filter(|p| p.fx.is_none()).collect(),
    }
}

impl Editor {
    /// A readable name for the tone (MSB, LSB, PC) without reading it.
    pub fn tone_name(&self, msb: u8, lsb: u8, pc: u8) -> String {
        if msb == 71 && (8..=11).contains(&lsb) {
            let idx = usize::from(lsb - 8) * 128 + usize::from(pc);
            if let Some(n) = self.user_tones.as_ref().and_then(|t| t.get(idx)) {
                if !n.trim().is_empty() {
                    return n.trim_end().to_string();
                }
            }
            return tr!("User Tone {n}", n = idx + 1);
        }
        if let Some(n) = data().tone_name(msb, lsb, pc) {
            return n.to_string();
        }
        format!(
            "{} #{}",
            aerophone_core::scene::tone_bank_name(msb, lsb),
            pc + 1
        )
    }

    /// The settings that differ between scenes `a` and `b`, in layout
    /// order. Effect settings of different effect types aren't compared
    /// (they mean different things); the type is.
    pub fn scene_diff(&self, a: &Image, b: &Image) -> Vec<DiffRow> {
        let mut out = Vec::new();
        for (x, y) in a.blocks.iter().zip(&b.blocks) {
            if !x.is_loaded() || !y.is_loaded() || x.data == y.data {
                continue;
            }
            let name = x.name();
            let section = section_name(name);
            let mut row = |setting: String, a: String, b: String| {
                out.push(DiffRow {
                    section: section.clone(),
                    setting,
                    a,
                    b,
                });
            };
            if name == "Perf_common" && x.data[..16] != y.data[..16] {
                let (na, nb) = (x.scene_name_text(), y.scene_name_text());
                row(tr("Name").into(), na, nb);
            }
            if name.starts_with("Perf_part_") && x.data[2..5] != y.data[2..5] {
                let t = |d: &[u8]| self.tone_name(d[2], d[3], d[4]);
                row(tr("Tone").into(), t(&x.data), t(&y.data));
            }
            let same_type = fx_type_off(x).is_none_or(|o| {
                let o = o as usize;
                x.data.get(o) == y.data.get(o)
            });
            let params = if same_type {
                params_of(x)
            } else {
                x.table.fixed().collect()
            };
            for p in params {
                let skip = (name == "Perf_common" && p.off < 16)
                    || (name.starts_with("Perf_part_") && (2..5).contains(&p.off));
                if skip {
                    continue;
                }
                let (Some(va), Some(vb)) = (p.get(&x.data), p.get(&y.data)) else {
                    continue;
                };
                if va != vb {
                    row(p.label().to_string(), p.show(va), p.show(vb));
                }
            }
        }
        out
    }

    /// The scene `src` stands for, if it's there now. A stored user scene
    /// is read the first time (ask again later).
    pub fn diff_scene(&mut self, src: &DiffSource) -> Option<Image> {
        match src {
            DiffSource::Current => self.scene.is_loaded().then(|| self.scene.clone()),
            DiffSource::Original => self.original_scene().cloned(),
            DiffSource::File(i) => self
                .peeks
                .file
                .as_ref()
                .and_then(|(_, v)| v.get(*i))
                .map(|(_, s)| s.clone()),
            DiffSource::User(n) => {
                if let Some(s) = self.peeks.scenes.get(n) {
                    return Some(s.clone());
                }
                self.peek_user(*n);
                None
            }
        }
    }

    /// Read user scene `n` for comparing (one at a time; not while a
    /// backup or restore runs).
    fn peek_user(&mut self, n: u16) {
        if !self.is_online() || self.library_busy() || self.peeks.reading.is_some() {
            return;
        }
        let img = Image::new(Area::UserScene(n));
        self.session.read_blocks(TAG_PEEK, img.missing_reads());
        self.pending.insert(TAG_PEEK, 1);
        self.peeks.reading = Some(img);
    }

    /// The file opened for comparing: (file name, [(label, scene)]).
    pub fn diff_file(&self) -> Option<&(String, Vec<(String, Image)>)> {
        self.peeks.file.as_ref()
    }

    /// Whether a stored scene is being read for comparing.
    pub fn diff_reading(&self) -> bool {
        self.peeks.reading.is_some()
    }

    pub(super) fn peek_data(&mut self, addr: aerophone_core::sysex::Addr, bytes: &[u8]) {
        if let Some(img) = &mut self.peeks.reading {
            img.apply(addr, bytes);
        }
    }

    pub(super) fn peek_done(&mut self) {
        let Some(img) = self.peeks.reading.take() else {
            return;
        };
        if let (true, Area::UserScene(n)) = (img.is_loaded(), img.area) {
            if let Some(name) = img.scene_name() {
                self.user_names[usize::from(n)] = name;
            }
            self.peeks.scenes.insert(n, img);
        } else {
            self.warn(tr("Couldn't read that scene from the Aerophone."));
        }
    }

    /// Stored scenes may have changed: read them again when asked.
    pub(super) fn forget_peeks(&mut self) {
        self.peeks.scenes.clear();
    }

    /// Open a `.syx` file (a scene or a backup) to compare its scenes.
    pub fn diff_open_file(&mut self, path: &std::path::Path) -> bool {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.warn(tr!("Couldn't read {path}: {e}", path = path.display(), e));
                return false;
            }
        };
        let scenes: Vec<(String, Image)> = syx::scenes_from_syx(&bytes)
            .into_iter()
            .filter(|(_, img)| img.is_loaded())
            .map(|(area, img)| {
                let name = img.scene_name().unwrap_or_default().trim_end().to_string();
                let label = match area {
                    Area::UserScene(n) => format!("{} {name}", super::slot_label(n)),
                    _ => name,
                };
                (label, img.retarget(Area::TempScene))
            })
            .collect();
        if scenes.is_empty() {
            self.warn(tr("That file has no Aerophone scene in it."));
            return false;
        }
        let file = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.peeks.file = Some((file, scenes));
        true
    }
}

trait NameText {
    fn scene_name_text(&self) -> String;
}

impl NameText for Block {
    fn scene_name_text(&self) -> String {
        self.data[..16]
            .iter()
            .map(|&c| {
                if (32..127).contains(&c) {
                    c as char
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .trim_end()
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(name: &str) -> Image {
        let mut img = Image::new(Area::TempScene);
        for (a, n) in img.missing_reads() {
            img.apply(a, &vec![0; n as usize]);
        }
        let i = img.index("Perf_common").unwrap();
        img.set_bytes(i, 0, &aerophone_core::image::name_bytes(name));
        img
    }

    #[test]
    fn lists_what_differs_by_name() {
        let ed = Editor::new();
        let a = scene("Alpha");
        let mut b = scene("Beta");
        let rev = data().table("Perf_rev").at(2).unwrap();
        let i = b.index("Perf_rev").unwrap();
        b.set(i, rev, 77);
        let i = b.index("Perf_part_2").unwrap();
        b.set_bytes(i, 2, &[71, 72, 5]);
        let rows = ed.scene_diff(&a, &b);
        let find = |s: &str, p: &str| rows.iter().find(|r| r.section == s && r.setting == p);
        assert_eq!(find("Scene", "Name").unwrap().b, "Beta");
        assert_eq!(find("Reverb", rev.label()).unwrap().b, rev.show(77));
        assert!(find("Part 2", "Tone").is_some());
        assert!(!rows.iter().any(|r| r.setting.starts_with("Tone Bank")));
        assert!(ed.scene_diff(&a, &a).is_empty());
    }

    #[test]
    fn effect_settings_of_other_types_are_not_compared() {
        let ed = Editor::new();
        let a = scene("A");
        let mut b = scene("A");
        let i = b.index("Perf_mfx_1").unwrap();
        let ty = b.blocks[i].table.at(0).unwrap();
        b.set(i, ty, 5);
        let generic = b.blocks[i].table.params.iter().find(|p| p.generic).unwrap();
        b.set(i, generic, 3);
        let rows = ed.scene_diff(&a, &b);
        assert!(rows.iter().any(|r| r.setting == ty.label()));
        assert!(!rows.iter().any(|r| r.setting == generic.label()));
    }
}
