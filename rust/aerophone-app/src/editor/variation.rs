//! Variations of a tone: nudge a chosen set of its settings by a random
//! amount, for sound design. Only settings on an allowlist change (no
//! waves, switches or routing, which could make it silent or something
//! else altogether), and each variation is one undo step.

use aerophone_core::image::Block;
use aerophone_core::params::Param;

use super::{Editor, Target};
use crate::i18n::{mark, tr};
use crate::tr;

/// Groups of settings that may vary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaryGroup {
    Filter,
    AmpEnvelope,
    Lfo,
    Character,
    Effect,
}

/// (group, name to show with `tr`).
pub const VARY_GROUPS: [(VaryGroup, &str); 5] = [
    (VaryGroup::Filter, mark("Filter")),
    (VaryGroup::AmpEnvelope, mark("Amp envelope")),
    (VaryGroup::Lfo, mark("LFO / vibrato")),
    (VaryGroup::Character, mark("Character")),
    (VaryGroup::Effect, mark("Effect (MFX)")),
];

const TIMES: [&str; 4] = ["Time1", "Time2", "Time3", "Time4"];

/// Does `p` of a block of `table` belong to `g`?
fn in_group(g: VaryGroup, table: &str, p: &Param) -> bool {
    let l = p.label();
    match (g, table) {
        (VaryGroup::Filter, "PCMEX_ptl") => {
            matches!(l, "Cutoff Freq" | "Resonance" | "Cutoff Keyfollow")
        }
        (VaryGroup::Filter, "PCMEX_ptlFenv") => {
            l == "Depth" || TIMES.contains(&l) || l.starts_with("Level")
        }
        (VaryGroup::Filter, "PCMEX_synPtl") => l == "HPF Cutoff",
        (VaryGroup::AmpEnvelope, "PCMEX_ptlAenv") => TIMES.contains(&l),
        (VaryGroup::Lfo, "PCMEX_ptlLfo") => matches!(
            l,
            "Rate" | "Pitch Depth" | "Depth" | "Delay Time" | "Fade Time" | "Rate Detune"
        ),
        (VaryGroup::Character, "PCMEX_synPtl") => {
            matches!(l, "Pulse Width" | "PWM Depth" | "SuperSAW Detune" | "Fat")
        }
        (VaryGroup::Character, "PCMEX_synCom") => matches!(l, "Unison Detune" | "Pitch Drift"),
        (VaryGroup::Character, "PCMEX_common") => l == "Analog Feel",
        (VaryGroup::Character, "PCMEX_ptl") => matches!(l, "Stereo Width" | "Stereo Detune"),
        // The effect's own settings (not its type, switch or sends).
        (VaryGroup::Effect, "PCMEX_mfx") => p.fx.is_some() || p.generic,
        _ => false,
    }
}

/// A small random number generator (xorshift64*), enough for this.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }

    pub fn from_time() -> Self {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Rng::new(t ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Roughly normal, mean 0, deviation 1 (sum of uniforms).
    fn normal(&mut self) -> f64 {
        (0..4).map(|_| self.unit()).sum::<f64>() * 3f64.sqrt() - 2.0 * 3f64.sqrt()
    }
}

/// The parameters of `b` that apply (effect blocks: those of its type).
fn applying(b: &Block) -> Vec<&'static Param> {
    let table = b.table;
    if b.entry.table == "PCMEX_mfx" {
        let ty = table.at(0).and_then(|p| p.get(&b.data)).unwrap_or(0);
        let mut v: Vec<&Param> = table.fixed().collect();
        v.extend(table.for_fx(ty as u16));
        v
    } else {
        table.params.iter().filter(|p| p.fx.is_none()).collect()
    }
}

/// `b`'s data with the parameters of `groups` moved by about `amount`
/// (share of each range, as a standard deviation). Choices and small
/// ranges (switches) never change.
pub fn vary_block(b: &Block, groups: &[VaryGroup], amount: f64, rng: &mut Rng) -> Vec<u8> {
    let mut data = b.data.clone();
    for p in applying(b) {
        let range = p.max - p.min;
        if p.is_choice() || range < 8 || !groups.iter().any(|&g| in_group(g, &b.entry.table, p)) {
            continue;
        }
        let Some(v) = p.get(&data) else { continue };
        let step = (rng.normal() * amount * f64::from(range)).round() as i32;
        let new = p.clamp(v + step);
        if new != v {
            p.set(&mut data, new);
        }
    }
    data
}

impl Editor {
    /// Make a variation of part `part`'s tone: the settings of `groups`
    /// move by about `amount` (0.0..1.0 of their range). One undo step.
    /// Returns how many settings changed.
    pub fn vary_tone(
        &mut self,
        part: u8,
        groups: &[VaryGroup],
        amount: f64,
        rng: &mut Rng,
    ) -> usize {
        let t = Target::Tone(part);
        if self.compare_refuses(Some(t)) || self.part1_locked(t, "") {
            return 0;
        }
        if !self.tone_editable(part) || !self.image(t).is_loaded() {
            self.warn(tr("The tone hasn't finished loading."));
            return 0;
        }
        let group = self.next_group();
        let label = tr("Variation");
        let mut changed = 0;
        for i in 0..self.image(t).blocks.len() {
            let b = &self.image(t).blocks[i];
            let new = vary_block(b, groups, amount, rng);
            if new == b.data {
                continue;
            }
            changed += new.iter().zip(&b.data).filter(|(x, y)| x != y).count();
            let (addr, old) = (b.addr, b.data.clone());
            self.image_of(t).apply(addr, &new);
            self.session.write(addr, &new, false);
            self.push_edit(t, addr, old, new, label, group);
        }
        if changed > 0 {
            self.dirty = true;
            self.tell(tr!(
                "Made a variation of part {part}'s tone (Undo goes back)",
                part
            ));
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aerophone_core::image::{Area, Image};

    fn tone() -> Image {
        let mut img = Image::new(Area::TempTone(1));
        for (a, n) in img.missing_reads() {
            img.apply(a, &vec![64; n as usize]);
        }
        img
    }

    #[test]
    fn only_the_chosen_groups_change() {
        let img = tone();
        let mut rng = Rng::new(7);
        let mut seen = false;
        for b in &img.blocks {
            let new = vary_block(b, &[VaryGroup::AmpEnvelope], 0.2, &mut rng);
            let table = b.entry.table.as_str();
            if new != b.data {
                assert_eq!(table, "PCMEX_ptlAenv");
                seen = true;
                for p in applying(b) {
                    if p.get(&new) != p.get(&b.data) {
                        assert!(TIMES.contains(&p.label()), "{}", p.label());
                    }
                }
            }
        }
        assert!(seen);
    }

    #[test]
    fn values_stay_in_range_and_choices_never_change() {
        let img = tone();
        let mut rng = Rng::new(42);
        let all = VARY_GROUPS.map(|(g, _)| g);
        for _ in 0..20 {
            for b in &img.blocks {
                let new = vary_block(b, &all, 1.0, &mut rng);
                for p in applying(b) {
                    let (Some(a), Some(v)) = (p.get(&b.data), p.get(&new)) else {
                        continue;
                    };
                    if a != v {
                        assert!(!p.is_choice(), "{}", p.label());
                        assert!((p.min..=p.max).contains(&v), "{} = {v}", p.label());
                    }
                }
            }
        }
    }

    #[test]
    fn a_variation_undoes_in_one_step() {
        let mut ed = Editor::new();
        for (a, n) in ed.scene.missing_reads() {
            ed.scene.apply(a, &vec![0; n as usize]);
        }
        let i = ed.scene.index("Perf_part_1").unwrap();
        ed.scene.set_bytes(i, 2, &[71, 72, 0]);
        ed.tones[0] = tone();
        let before = ed.tones[0].clone();
        let mut rng = Rng::new(3);
        let n = ed.vary_tone(1, &[VaryGroup::Filter, VaryGroup::Lfo], 0.2, &mut rng);
        assert!(n > 0);
        assert!(ed.tones[0]
            .blocks
            .iter()
            .zip(&before.blocks)
            .any(|(a, b)| a.data != b.data));
        ed.undo();
        assert!(ed.tones[0]
            .blocks
            .iter()
            .zip(&before.blocks)
            .all(|(a, b)| a.data == b.data));
    }
}
