//! A/B compare: flip the instrument between the edited scene (A) and the
//! original (B: the scene as loaded or last saved, or a snapshot taken
//! with [`Editor::compare_snapshot`]), to hear what the edits do.
//!
//! A flip sends only the differences as DT1s to the Temporary Scene and
//! Tones, cut at parameter boundaries. Changing a part's tone selection
//! makes the unit load that tone from memory, so a part whose selection
//! differs between A and B gets its whole tone sent once the unit has
//! loaded it (`tone_writes`, after [`SETTLE`]).
//!
//! While B plays, edits to the scene and tones are refused with a message
//! (System settings aren't part of the comparison). The screen shows B's
//! values then, and an edit there would be ambiguous: it can't go to A
//! without the other values jumping under the finger, and editing the
//! original would make the comparison meaningless. Saving is refused too
//! (it would store the original). Switching scenes, reloading, a playlist
//! entry or a restore drop A/B; the new scene becomes the original.

use std::time::{Duration, Instant};

use aerophone_core::image::Image;
use aerophone_core::sysex::Addr;

use super::{Editor, Target, SETTLE, TAG_SCENE, TAG_TONE};
use crate::i18n::tr;

/// A scene and its parts' tones (None: not loaded, e.g. not a ZEN-Core
/// tone, or not read yet).
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub scene: Image,
    pub tones: [Option<Image>; 4],
}

#[derive(Debug, Default)]
pub struct Compare {
    /// B: the scene as loaded, saved or snapshotted.
    original: Option<Snapshot>,
    /// A, kept while B is on the instrument.
    edited: Option<Snapshot>,
    /// Parts whose whole tone goes out at this time (after the unit has
    /// loaded the tone a changed selection points at).
    tone_writes: [Option<Instant>; 4],
}

/// A part's tone selection (MSB, LSB, PC) in a scene image.
fn tone_of(scene: &Image, part: u8) -> Option<[u8; 3]> {
    let b = scene.block(&format!("Perf_part_{part}"))?;
    b.is_loaded().then(|| [b.data[2], b.data[3], b.data[4]])
}

fn same(a: &Image, b: &Image) -> bool {
    a.blocks
        .iter()
        .zip(&b.blocks)
        .all(|(x, y)| x.is_loaded() == y.is_loaded() && x.data == y.data)
}

/// The DT1s (address, bytes) that turn `from` into `to`: per block, the
/// changed bytes widened to whole parameters (a nibbled value is never
/// sent in part), with runs less than 8 bytes apart joined (the bytes in
/// between are the same on both sides). Blocks not loaded on both sides
/// are skipped.
pub fn diff_writes(from: &Image, to: &Image) -> Vec<(Addr, Vec<u8>)> {
    let mut out = Vec::new();
    for (f, t) in from.blocks.iter().zip(&to.blocks) {
        if !f.is_loaded() || !t.is_loaded() || f.data == t.data {
            continue;
        }
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for i in (0..t.data.len()).filter(|&i| f.data[i] != t.data[i]) {
            let (mut lo, mut hi) = (i, i + 1);
            for p in &t.table.params {
                let (a, b) = (p.off as usize, p.off as usize + p.len());
                if (a..b).contains(&i) {
                    lo = lo.min(a);
                    hi = hi.max(b.min(t.data.len()));
                }
            }
            match runs.last_mut() {
                Some(r) if lo <= r.1 + 8 => r.1 = r.1.max(hi),
                _ => runs.push((lo, hi)),
            }
        }
        for (lo, hi) in runs {
            out.push((Addr(t.addr.0 + lo as u32), t.data[lo..hi].to_vec()));
        }
    }
    out
}

impl Editor {
    /// B (the original) is on the instrument.
    pub fn comparing(&self) -> bool {
        self.compare.edited.is_some()
    }

    /// Show the A/B switch: B is playing, or A differs from the original.
    pub fn can_compare(&self) -> bool {
        self.comparing()
            || self
                .compare
                .original
                .as_ref()
                .is_some_and(|o| self.differs(o))
    }

    fn differs(&self, o: &Snapshot) -> bool {
        if !self.scene.is_loaded() {
            return false;
        }
        !same(&self.scene, &o.scene)
            || o.tones
                .iter()
                .zip(&self.tones)
                .any(|(b, a)| b.as_ref().is_some_and(|b| a.is_loaded() && !same(a, b)))
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            scene: self.scene.clone(),
            tones: std::array::from_fn(|i| Some(self.tones[i].clone()).filter(Image::is_loaded)),
        }
    }

    /// The scene with the edits (A), also while B plays.
    pub fn edited_scene(&self) -> &Image {
        self.compare
            .edited
            .as_ref()
            .map_or(&self.scene, |a| &a.scene)
    }

    /// Reading a scene or tone, or about to: a flip now would mix the
    /// replies into the wrong side.
    fn compare_busy(&self) -> bool {
        let reading = |t: u64| self.pending.get(&t).is_some_and(|&n| n > 0);
        self.scene_reload.is_some()
            || self.tone_reload.iter().any(Option::is_some)
            || reading(TAG_SCENE)
            || (1..=4).any(|p| reading(TAG_TONE + p))
    }

    /// Flip between A (the edits) and B (the original).
    pub fn compare_toggle(&mut self) {
        if self.part1_busy() || self.restore.is_some() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        if self.compare_busy() {
            return self.warn(tr("Wait a moment: the scene is still loading."));
        }
        if let Some(a) = self.compare.edited.take() {
            self.compare_send(&a);
            return self.tell(tr("A: your edits"));
        }
        let Some(b) = self.compare.original.clone() else {
            return self.warn(tr("Nothing to compare with yet."));
        };
        if !self.differs(&b) {
            return self.tell(tr("No changes to compare."));
        }
        let a = self.snapshot();
        self.compare_send(&b);
        self.compare.edited = Some(a);
        self.tell(tr("B: the original. Switch back to A to go on editing."));
    }

    /// Make what plays now the original (B).
    pub fn compare_snapshot(&mut self) {
        if self.comparing() {
            return self.warn(tr("Switch back to A first."));
        }
        if !self.scene.is_loaded() || self.compare_busy() {
            return self.warn(tr("Wait for the scene to finish loading."));
        }
        self.compare.original = Some(self.snapshot());
        self.tell(tr("Compare point set: B is now the scene as it is."));
    }

    /// Put `to` on the instrument (and in the local copies).
    fn compare_send(&mut self, to: &Snapshot) {
        // Edits queued earlier stay before the flip.
        self.session.seal();
        for (a, bytes) in diff_writes(&self.scene, &to.scene) {
            self.session.write(a, &bytes, false);
        }
        let mut later = Vec::new();
        for i in 0..4 {
            let part = i as u8 + 1;
            let moved = tone_of(&self.scene, part) != tone_of(&to.scene, part);
            match &to.tones[i] {
                Some(t) if !moved && self.tones[i].is_loaded() => {
                    for (a, bytes) in diff_writes(&self.tones[i], t) {
                        self.session.write(a, &bytes, false);
                    }
                    self.tones[i] = t.clone();
                }
                // The unit loads the stored tone first; then send ours.
                Some(t) => {
                    self.tones[i] = t.clone();
                    later.push((i, true));
                }
                // Unknown, and the unit loads it from memory: read it then.
                None if moved => {
                    self.tones[i].invalidate();
                    later.push((i, false));
                }
                None => {}
            }
        }
        self.scene = to.scene.clone();
        let at = Instant::now() + self.session.queued_time() + SETTLE;
        for (i, send) in later {
            if send {
                self.compare.tone_writes[i] = Some(at);
            } else {
                self.tone_reload[i] = Some(at);
            }
        }
    }

    /// Send the tones waiting for the unit to load theirs.
    pub(super) fn compare_tick(&mut self, now: Instant) -> Option<Duration> {
        let mut wake: Option<Duration> = None;
        for i in 0..4 {
            match self.compare.tone_writes[i] {
                // A tone backup/restore has Part 1 for now.
                Some(_) if i == 0 && self.part1_busy() => {
                    let d = Duration::from_millis(100);
                    wake = Some(wake.map_or(d, |w| w.min(d)));
                }
                Some(t) if now >= t => {
                    self.compare.tone_writes[i] = None;
                    if self.tones[i].is_loaded() {
                        self.session.seal();
                        for b in &self.tones[i].blocks {
                            self.session.write(b.addr, &b.data, false);
                        }
                    }
                }
                Some(t) => {
                    let d = t - now;
                    wake = Some(wake.map_or(d, |w| w.min(d)));
                }
                None => {}
            }
        }
        wake
    }

    /// Forget A/B (the scene on the unit is being replaced).
    pub(super) fn compare_clear(&mut self) {
        self.compare = Compare::default();
    }

    /// A scene has come in (or was sent): it is the original now.
    pub(super) fn compare_loaded(&mut self, scene: &Image) {
        self.compare = Compare {
            original: Some(Snapshot {
                scene: scene.clone(),
                tones: Default::default(),
            }),
            ..Compare::default()
        };
    }

    /// A part's tone has been read: the original's, if the part still
    /// plays the original's tone and it wasn't known yet.
    pub(super) fn compare_tone_loaded(&mut self, part: u8) {
        let i = usize::from(part - 1);
        let Some(o) = &mut self.compare.original else {
            return;
        };
        if o.tones[i].is_none()
            && self.tones[i].is_loaded()
            && tone_of(&o.scene, part) == tone_of(&self.scene, part)
        {
            o.tones[i] = Some(self.tones[i].clone());
        }
    }

    /// The scene was stored: B is now the scene as saved. Tones aren't
    /// stored with it, so B keeps the tones as they were where the
    /// selection didn't change (and doesn't know the others).
    pub(super) fn compare_saved(&mut self) {
        let scene = self.scene.clone();
        let tones = match &self.compare.original {
            Some(o) => std::array::from_fn(|i| {
                let p = i as u8 + 1;
                o.tones[i]
                    .clone()
                    .filter(|_| tone_of(&o.scene, p) == tone_of(&scene, p))
            }),
            None => Default::default(),
        };
        self.compare = Compare {
            original: Some(Snapshot { scene, tones }),
            ..Compare::default()
        };
    }

    /// While B plays, edits to the scene and tones are refused (says so).
    pub(super) fn compare_refuses(&mut self, t: Option<Target>) -> bool {
        let refuse = self.comparing() && t != Some(Target::System);
        if refuse {
            self.warn(tr("Showing the original (B): switch back to A to edit."));
        }
        refuse
    }
}

impl Editor {
    /// The scene as loaded, saved or snapshotted (B), if there is one.
    pub fn original_scene(&self) -> Option<&Image> {
        self.compare.original.as_ref().map(|s| &s.scene)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aerophone_core::image::Area;
    use aerophone_core::params::data;

    /// Run the editor (on the simulated unit) until `done` or 10 s.
    fn run(ed: &mut Editor, done: impl Fn(&Editor) -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            ed.tick();
            if done(ed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("timed out");
    }

    fn idle(ed: &Editor) -> bool {
        ed.is_online()
            && !ed.is_loading()
            && ed.session.is_idle()
            && ed.scene.is_loaded()
            && ed.tones[0].is_loaded()
            && !ed.compare_busy()
            && ed.compare.tone_writes.iter().all(Option::is_none)
    }

    fn demo() -> Editor {
        let mut ed = Editor::new();
        ed.playlist = super::super::Playlist::default();
        ed.connect_demo(None);
        run(&mut ed, idle);
        ed
    }

    fn unit(ed: &mut Editor, area: Area) -> Image {
        ed.link.as_mut().unwrap().sim_mut().unwrap().peek(area)
    }

    fn value(img: &Image, block: &str, label: &str) -> i32 {
        let b = img.block(block).unwrap();
        b.value(b.table.named(label).unwrap()).unwrap()
    }

    #[test]
    fn diff_writes_whole_parameters_only() {
        let mut a = Image::new(Area::TempScene);
        for (at, n) in a.missing_reads() {
            a.apply(at, &vec![0; n as usize]);
        }
        let mut b = a.clone();
        let i = b.index("Perf_rev").unwrap();
        let p = data().table("Perf_rev").at(2).unwrap().clone();
        b.set(i, &p, 99);
        let w = diff_writes(&a, &b);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].0, Addr(b.blocks[i].addr.0 + p.off));
        assert_eq!(w[0].1.len(), p.len());
        assert!(diff_writes(&a, &a).is_empty());
    }

    #[test]
    fn flips_between_edits_and_original() {
        let mut ed = demo();
        let rev = data().table("Perf_rev").at(2).unwrap().clone();
        let before = ed.value(Target::Scene, "Perf_rev", &rev).unwrap();
        let want = if before < 100 {
            before + 20
        } else {
            before - 20
        };
        assert!(!ed.can_compare());
        ed.set(Target::Scene, "Perf_rev", &rev, want);
        // A tone edit too.
        let lvl = ed.tones[0].blocks[0].table.named("Level").cloned();
        let tone_edit = lvl.map(|p| {
            let old = ed.tones[0].blocks[0].value(&p).unwrap();
            let new = if old > 50 { old - 30 } else { old + 30 };
            let name = ed.tones[0].blocks[0].name();
            ed.set(Target::Tone(1), name, &p, new);
            (p, old, new)
        });
        run(&mut ed, idle);
        assert!(ed.can_compare() && !ed.comparing());
        let on_unit = unit(&mut ed, Area::TempScene);
        assert_eq!(value(&on_unit, "Perf_rev", rev.label()), want);

        // B: the unit and the screen hold the original.
        ed.compare_toggle();
        assert!(ed.comparing());
        run(&mut ed, idle);
        let on_unit = unit(&mut ed, Area::TempScene);
        assert_eq!(value(&on_unit, "Perf_rev", rev.label()), before);
        assert_eq!(ed.value(Target::Scene, "Perf_rev", &rev), Some(before));
        if let Some((p, old, _)) = &tone_edit {
            let t = unit(&mut ed, Area::TempTone(1));
            assert_eq!(t.blocks[0].value(p), Some(*old));
        }
        // Edits are refused on B; the edits stay in A.
        ed.set(Target::Scene, "Perf_rev", &rev, 5);
        assert_eq!(ed.value(Target::Scene, "Perf_rev", &rev), Some(before));
        assert_eq!(value(ed.edited_scene(), "Perf_rev", rev.label()), want);

        // Back to A: the edits again.
        ed.compare_toggle();
        assert!(!ed.comparing());
        run(&mut ed, idle);
        let on_unit = unit(&mut ed, Area::TempScene);
        assert_eq!(value(&on_unit, "Perf_rev", rev.label()), want);
        assert_eq!(ed.value(Target::Scene, "Perf_rev", &rev), Some(want));
        if let Some((p, _, new)) = &tone_edit {
            let t = unit(&mut ed, Area::TempTone(1));
            assert_eq!(t.blocks[0].value(p), Some(*new));
        }
        // Undo still works on A, and back at the original there's nothing
        // to compare.
        while !ed.undo.is_empty() {
            ed.undo();
        }
        run(&mut ed, idle);
        assert!(!ed.can_compare());
    }

    #[test]
    fn changed_tone_selection_comes_back_with_its_edits() {
        let mut ed = demo();
        let orig = ed.part_tone(1).unwrap();
        // Another preset tone on part 1, then edit it.
        let other = (orig.0, orig.1, (orig.2 + 1) % 128);
        ed.choose_tone(1, other.0, other.1, other.2);
        run(&mut ed, |e| idle(e) && e.tones[0].is_loaded());
        let lvl = ed.tones[0].blocks[0].table.named("Level").cloned().unwrap();
        let name = ed.tones[0].blocks[0].name();
        let old = ed.tones[0].blocks[0].value(&lvl).unwrap();
        let new = if old > 50 { old - 30 } else { old + 30 };
        ed.set(Target::Tone(1), name, &lvl, new);
        run(&mut ed, idle);

        ed.compare_toggle();
        run(&mut ed, idle);
        let sc = unit(&mut ed, Area::TempScene);
        let b = sc.block("Perf_part_1").unwrap();
        assert_eq!((b.data[2], b.data[3], b.data[4]), orig);

        ed.compare_toggle();
        run(&mut ed, idle);
        let sc = unit(&mut ed, Area::TempScene);
        let b = sc.block("Perf_part_1").unwrap();
        assert_eq!((b.data[2], b.data[3], b.data[4]), other);
        // The unit reloaded the tone for the selection; the edit was sent after.
        let t = unit(&mut ed, Area::TempTone(1));
        assert_eq!(t.blocks[0].value(&lvl), Some(new));
        assert_eq!(ed.tones[0].blocks[0].value(&lvl), Some(new));
    }

    #[test]
    fn scene_change_and_save_reset_the_original() {
        let mut ed = demo();
        let rev = data().table("Perf_rev").at(2).unwrap().clone();
        let before = ed.value(Target::Scene, "Perf_rev", &rev).unwrap();
        ed.set(Target::Scene, "Perf_rev", &rev, (before + 10) % 128);
        run(&mut ed, idle);
        ed.compare_toggle();
        run(&mut ed, idle);
        // Saving is refused on B.
        ed.save_scene(7, "X");
        assert!(ed.comparing());
        ed.compare_toggle();
        run(&mut ed, idle);
        let n = ed.scene_name();
        ed.save_scene(7, &n);
        assert!(!ed.can_compare());
        ed.set(Target::Scene, "Perf_rev", &rev, before);
        assert!(ed.can_compare());
        ed.compare_toggle();
        run(&mut ed, idle);
        // Another scene: A/B is gone.
        ed.select_user(1);
        assert!(!ed.comparing());
        run(&mut ed, |e| {
            idle(e) && e.current_scene() == Some(aerophone_core::scene::SceneRef::User(2))
        });
        assert!(!ed.can_compare());
    }
}
