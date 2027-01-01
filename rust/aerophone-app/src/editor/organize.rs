//! Organizing user scenes: move (shifting the ones in between), swap, or
//! copy a scene to another slot.
//!
//! Nothing here writes on its own: the scenes involved are first read
//! like a backup (and saved as a safety backup in the config folder's
//! `backups/`, except in demo mode), then written to their new slots by
//! the restore (stage in the Temporary Scene, scene-write, read back,
//! patch, re-check). Once every scene is in place, favorites/tags and
//! setlist entries follow the scenes they were on (move, swap); a copy
//! leaves them where they are.

use std::path::PathBuf;
use std::time::SystemTime;

use aerophone_core::image::Area;
use aerophone_core::syx;

use super::{Backup, BackupWhat, Conn, Editor, Restore};
use crate::i18n::{tr, trn};
use crate::tr;

/// What to do with a user scene (slots 0..600).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotOp {
    /// Put `from` at `to`; the scenes in between shift by one towards `from`.
    Move {
        from: u16,
        to: u16,
    },
    Swap(u16, u16),
    /// Copy `from` over `to` (the scene in `to` is replaced).
    Copy {
        from: u16,
        to: u16,
    },
}

impl SlotOp {
    /// (target slot, the slot whose scene goes there), for every slot that
    /// changes.
    pub fn moves(self) -> Vec<(u16, u16)> {
        match self {
            SlotOp::Copy { from, to } if from != to => vec![(to, from)],
            SlotOp::Swap(a, b) if a != b => vec![(a, b), (b, a)],
            SlotOp::Move { from, to } if from < to => {
                let mut v: Vec<(u16, u16)> = (from..to).map(|t| (t, t + 1)).collect();
                v.push((to, from));
                v
            }
            SlotOp::Move { from, to } if from > to => {
                let mut v = vec![(to, from)];
                v.extend((to + 1..=from).map(|t| (t, t - 1)));
                v
            }
            _ => Vec::new(),
        }
    }

    /// The slots to read first: everything whose scene moves or is replaced.
    pub fn reads(self) -> Vec<u16> {
        let mut v: Vec<u16> = self.moves().into_iter().flat_map(|(t, s)| [t, s]).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Where the scene now in `n` ends up (None: it stays, or is copied).
    pub fn new_place(self, n: u16) -> Option<u16> {
        if matches!(self, SlotOp::Copy { .. }) {
            return None;
        }
        self.moves()
            .into_iter()
            .find(|&(_, s)| s == n)
            .map(|(t, _)| t)
    }

    /// Scenes written.
    pub fn writes(self) -> usize {
        self.moves().len()
    }
}

/// "U01-05"
pub fn slot_label(n: u16) -> String {
    format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1)
}

/// The folder safety backups go in.
pub fn backup_dir() -> Option<PathBuf> {
    crate::paths::dirs().map(|d| d.config_dir().join("backups"))
}

/// `before-organize-2026-12-31-203015.syx` (UTC).
fn safety_name() -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let t = secs % 86_400;
    format!(
        "before-organize-{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}.syx",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

/// Days since 1970-01-01 → (year, month, day) (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// An organize job that is running: what it does, and where the safety
/// backup went.
#[derive(Debug, Clone)]
pub struct Organize {
    pub op: SlotOp,
    pub safety: Option<PathBuf>,
}

impl Editor {
    /// Move, swap or copy user scenes (see [`SlotOp`]). Unsaved edits to
    /// the Temporary Scene are lost (it's used for staging).
    pub fn start_organize(&mut self, op: SlotOp) {
        if !self.is_online() {
            return self.warn(tr("Connect the Aerophone first."));
        }
        if self.library_busy() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        if op.moves().is_empty() {
            return self.warn(tr("Nothing to do: that's the same slot."));
        }
        let path = backup_dir()
            .map(|d| d.join(safety_name()))
            .unwrap_or_else(|| PathBuf::from(safety_name()));
        self.start_backup_with(
            path,
            BackupWhat {
                scenes: op.reads(),
                ..BackupWhat::default()
            },
        );
        if let Some(b) = &mut self.backup {
            b.organize = Some(Organize { op, safety: None });
        }
    }

    /// (steps done, steps in all) of an organize job: reads, then writes.
    pub fn organize_progress(&self) -> Option<(usize, usize)> {
        if let Some(b) = &self.backup {
            let o = b.organize.as_ref()?;
            let (done, reads) = b.progress();
            return Some((done, reads + o.op.writes()));
        }
        let r = self.restore.as_ref()?;
        let o = r.organize.as_ref()?;
        let reads = o.op.reads().len();
        Some((reads + r.next, reads + o.op.writes()))
    }

    pub fn organizing(&self) -> bool {
        self.backup.as_ref().is_some_and(|b| b.organize.is_some())
            || self.restore.as_ref().is_some_and(|r| r.organize.is_some())
    }

    /// The scenes are in: save the safety backup, then write them to their
    /// new places.
    pub(super) fn organize_read(&mut self, b: Backup, mut o: Organize) {
        if b.cancelled {
            return self.tell(tr("Nothing was changed."));
        }
        if let Some(n) = b.gave_up.first() {
            return self.warn(tr!(
                "Couldn't read {slot}, so nothing was changed.",
                slot = slot_label(*n)
            ));
        }
        let scene = |n: u16| b.images[usize::from(n)].as_ref().filter(|i| i.is_loaded());
        if !self.is_demo() {
            let scenes: Vec<_> = b.want.iter().filter_map(|&n| scene(n).cloned()).collect();
            let id = match &self.conn {
                Conn::Online(id) => Some(id.clone()),
                _ => None,
            };
            let bytes = syx::backup_file(id.as_ref(), None, &[], &scenes, self.session.device);
            if let Some(dir) = b.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&b.path, bytes) {
                return self.warn(tr!(
                    "Couldn't save the safety backup ({e}), so nothing was changed.",
                    e
                ));
            }
            o.safety = Some(b.path.clone());
        }
        let mut items = Vec::new();
        for (t, s) in o.op.moves() {
            let Some(img) = scene(s) else {
                return self.warn(tr!(
                    "Couldn't read {slot}, so nothing was changed.",
                    slot = slot_label(s)
                ));
            };
            items.push((t, img.retarget(Area::UserScene(t))));
        }
        self.start_restore(items);
        let Some(r) = &mut self.restore else { return };
        // Come back to the scene that was playing, wherever it went.
        if let Some((85, l, p)) = r.return_to {
            if let Some(m) = o.op.new_place(u16::from(l) * 50 + u16::from(p)) {
                r.return_to = Some((85, (m / 50) as u8, (m % 50) as u8));
            }
        }
        r.organize = Some(o);
    }

    /// The writes finished (or stopped): say how it went, and let marks and
    /// setlist entries follow their scenes.
    pub(super) fn organize_done(&mut self, r: &Restore, o: &Organize) {
        let op = o.op;
        let complete = !r.cancelled && r.failed.is_empty() && r.next == r.items.len();
        let safety = o.safety.as_ref().map(|p| p.display().to_string());
        if !complete {
            let why = match r.failed.first() {
                Some((slot, why)) => tr!(
                    "{slot} didn't read back the same ({why})",
                    slot = slot_label(*slot),
                    why
                ),
                None => tr!(
                    "stopped after {scenes}",
                    scenes = trn(r.next, "{n} scene", "{n} scenes")
                ),
            };
            return self.warn(match safety {
                Some(f) => tr!(
                    "Organizing didn't finish: {why}. Restore… with the safety backup {file} puts the scenes back.",
                    why,
                    file = f
                ),
                None => tr!("Organizing didn't finish: {why}.", why),
            });
        }
        let model = self.device_name();
        if !matches!(op, SlotOp::Copy { .. }) {
            self.favorites.move_user_scenes(model, &op.moves());
            self.playlist.remap_user_scenes(|n| op.new_place(n));
            self.save_playlist();
        }
        let name = |n: u16| {
            let s = self.user_names[usize::from(n)].trim_end().to_string();
            if s.is_empty() {
                slot_label(n)
            } else {
                format!("“{s}”")
            }
        };
        let msg = match op {
            SlotOp::Move { from, to } => tr!(
                "Moved {name} to {to}; {n} other scenes moved up or down one slot",
                name = name(to),
                to = slot_label(to),
                n = from.abs_diff(to)
            ),
            SlotOp::Swap(a, b) => tr!("Swapped {a} and {b}", a = slot_label(a), b = slot_label(b)),
            SlotOp::Copy { from, to } => tr!(
                "Copied {name} from {from} to {to}",
                name = name(to),
                from = slot_label(from),
                to = slot_label(to)
            ),
        };
        self.tell(msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Item;

    #[test]
    fn moves_shift_the_scenes_in_between() {
        assert_eq!(
            SlotOp::Move { from: 2, to: 5 }.moves(),
            vec![(2, 3), (3, 4), (4, 5), (5, 2)]
        );
        assert_eq!(
            SlotOp::Move { from: 5, to: 2 }.moves(),
            vec![(2, 5), (3, 2), (4, 3), (5, 4)]
        );
        assert_eq!(SlotOp::Move { from: 5, to: 2 }.reads(), vec![2, 3, 4, 5]);
        assert_eq!(SlotOp::Move { from: 5, to: 2 }.new_place(3), Some(4));
        assert_eq!(SlotOp::Move { from: 5, to: 2 }.new_place(5), Some(2));
        assert_eq!(SlotOp::Move { from: 5, to: 2 }.new_place(6), None);
        assert!(SlotOp::Move { from: 4, to: 4 }.moves().is_empty());
    }

    #[test]
    fn swap_and_copy() {
        assert_eq!(SlotOp::Swap(1, 9).moves(), vec![(1, 9), (9, 1)]);
        assert_eq!(SlotOp::Swap(1, 9).new_place(1), Some(9));
        assert_eq!(SlotOp::Copy { from: 1, to: 9 }.moves(), vec![(9, 1)]);
        assert_eq!(SlotOp::Copy { from: 1, to: 9 }.reads(), vec![1, 9]);
        assert_eq!(SlotOp::Copy { from: 1, to: 9 }.new_place(1), None);
    }

    /// Run the editor (on the simulated unit) until `done` or 20 s.
    fn run(ed: &mut Editor, done: impl Fn(&Editor) -> bool) {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(20) {
            ed.tick();
            if done(ed) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("timed out");
    }

    fn unit_name(ed: &mut Editor, n: u16) -> String {
        let img = ed
            .link
            .as_mut()
            .unwrap()
            .sim_mut()
            .unwrap()
            .peek(Area::UserScene(n));
        img.scene_name().unwrap().trim_end().to_string()
    }

    #[test]
    fn organizes_scenes_on_the_simulator() {
        let mut ed = Editor::new();
        ed.connect_demo(None);
        run(&mut ed, |ed| {
            ed.is_online() && !ed.is_loading() && ed.scene.is_loaded() && ed.session.is_idle()
        });
        let names: Vec<String> = (0..6).map(|n| unit_name(&mut ed, n)).collect();
        let model = ed.device_name();
        ed.favorites
            .toggle_star(model, Item::UserScene(1), &names[1])
            .unwrap();
        ed.playlist.entries_mut()[0].source = Some((85, 0, 1));
        // Move U01-02 to U01-05: 3, 4, 5 move up one.
        ed.start_organize(SlotOp::Move { from: 1, to: 4 });
        assert!(ed.organizing());
        run(&mut ed, |ed| !ed.library_busy() && ed.session.is_idle());
        let after: Vec<String> = (0..6).map(|n| unit_name(&mut ed, n)).collect();
        assert_eq!(after, [0, 2, 3, 4, 1, 5].map(|i| names[i].clone()));
        assert_eq!(ed.user_names[4].trim_end(), names[1]);
        assert!(ed.favorites.starred(model, Item::UserScene(4), &names[1]));
        assert!(!ed.favorites.starred(model, Item::UserScene(1), &names[2]));
        assert_eq!(ed.playlist.entries()[0].source, Some((85, 0, 4)));
        let (msg, _, warn) = ed.status.clone().unwrap();
        assert!(!warn, "{msg}");
        // Swap and copy.
        ed.start_organize(SlotOp::Swap(0, 5));
        run(&mut ed, |ed| !ed.library_busy() && ed.session.is_idle());
        assert_eq!(unit_name(&mut ed, 0), names[5]);
        assert_eq!(unit_name(&mut ed, 5), names[0]);
        ed.start_organize(SlotOp::Copy { from: 0, to: 2 });
        run(&mut ed, |ed| !ed.library_busy() && ed.session.is_idle());
        assert_eq!(unit_name(&mut ed, 2), names[5]);
        assert_eq!(unit_name(&mut ed, 0), names[5]);
    }

    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_818), (2026, 12, 31));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }
}
