//! Backing up and restoring user tones and System settings (the scene parts
//! of a backup or restore are in `editor.rs`).
//!
//! User tones: there is no address to read a stored user tone. A tone job
//! borrows Part 1 of the Temporary Scene instead: it chooses user tone N for
//! Part 1 (Scene Part tone bank MSB 71, LSB 8-11, PC), waits for the unit to
//! load it into Part 1's Temporary Tone, and reads that.
//! - Backup: every named tone (all 512 when the names can't be read) or the
//!   tones asked for (ZENOLOGY export), each checked against its name in the
//!   tone list.
//! - Restore: per tone, its data goes to Part 1's Temporary Tone, the tone
//!   write command stores it in its slot, then the slot is chosen for Part 1
//!   and read back to compare.
//! - Before starting, Part 1's tone choice and its Temporary Tone (which may
//!   hold unsaved edits) are kept; afterwards (also when cancelled) the tone
//!   is chosen again and the kept contents written back.
//!
//! System: a backup reads the System area block by block; a restore writes
//! the blocks this model has (the AE-20 has no Thumb Pad/Motion blocks),
//! stores them with the System write command and reads them back.

use std::time::{Duration, Instant};

use aerophone_core::image::{Area, Block, Image};
use aerophone_core::session::{SERIAL_READ, USER_TONES};
use aerophone_core::sysex::{Addr, Model};

use crate::i18n::tr;
use crate::tr;

use super::{ae30_only, corrected_by_unit, differences, first_difference, Editor, TAG_LIB};

/// How long the unit gets to load a tone chosen for Part 1 before it is read.
const TONE_SETTLE: Duration = Duration::from_millis(400);
/// A tone read whose name didn't match the tone list is read again after this.
const TONE_RETRY: Duration = Duration::from_millis(1200);
/// A preset tone (ZEN-Core PR-A 1) chosen first when Part 1 already plays
/// the slot to read, so the unit loads it again.
const OTHER_TONE: [u8; 3] = [71, 72, 0];

/// Part 1 as it was before a tone job borrowed it.
#[derive(Debug, Clone)]
struct Part1 {
    sel: [u8; 3],
    /// Its Temporary Tone, for ZEN-Core tones (the only kind that has one).
    tone: Option<Image>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Backup,
    Restore,
}

#[derive(Debug)]
enum Step {
    /// Waiting for the scene (and, for a backup, the tone names).
    Start,
    /// Reading Part 1's own tone before anything else.
    SaveTone,
    /// A slot was chosen for Part 1; read it at this time.
    Settle(Instant),
    Read,
    /// Part 1's own tone is chosen again; write its kept contents at this time.
    PutBack(Instant),
    Finished,
}

/// Backing up or restoring user tones through Part 1 (see the module notes).
#[derive(Debug)]
pub struct ToneJob {
    pub mode: Mode,
    /// Slots to read or write, once known.
    slots: Option<Vec<u16>>,
    /// Restore: the tones to write, by index into `slots`.
    write: Vec<Image>,
    /// Backup: the tones read.
    pub got: Vec<(u16, Image)>,
    pub next: usize,
    /// Slots that couldn't be read or didn't read back the same.
    pub failed: Vec<(u16, String)>,
    /// Restore: values the unit set itself (see `corrected_by_unit`).
    pub corrected: usize,
    pub cancelled: bool,
    /// Part 1 couldn't be read before starting: nothing was done.
    pub not_started: Option<String>,
    saved: Option<Part1>,
    /// What Part 1 plays on the unit now.
    cur: Option<[u8; 3]>,
    step: Step,
    reading: Option<Image>,
    tries: u8,
    asked_names: bool,
}

impl ToneJob {
    fn new(mode: Mode, slots: Option<Vec<u16>>, write: Vec<Image>) -> Self {
        ToneJob {
            mode,
            slots,
            write,
            got: Vec::new(),
            next: 0,
            failed: Vec::new(),
            corrected: 0,
            cancelled: false,
            not_started: None,
            saved: None,
            cur: None,
            step: Step::Start,
            reading: None,
            tries: 0,
            asked_names: false,
        }
    }

    /// (tones finished, tones in all; 0 until the backup knows which)
    pub fn progress(&self) -> (usize, usize) {
        (self.next, self.slots.as_ref().map_or(0, Vec::len))
    }

    pub fn finished(&self) -> bool {
        matches!(self.step, Step::Finished)
    }
}

/// Reading or writing the System area for a backup or restore.
#[derive(Debug)]
pub struct SystemJob {
    pub mode: Mode,
    /// Restore: the blocks written.
    written: Option<Image>,
    /// Backup: what was read. Restore: the read-back.
    pub image: Image,
    retried: bool,
    pub done: bool,
    /// Restore: why the read-back didn't match.
    pub failed: Option<String>,
    /// Restore: values the unit set itself.
    pub corrected: usize,
    /// About a file from the other model.
    pub note: Option<String>,
}

/// Whether the tone choice bytes select user tone `idx`.
fn user_sel(idx: u16) -> [u8; 3] {
    [71, 8 + (idx / 128) as u8, (idx % 128) as u8]
}

/// System blocks only the AE-30 has.
pub fn ae30_only_block(b: &Block) -> bool {
    let n = b.name();
    n.contains("_pad_") || n.contains("_motion_")
}

/// Whether byte `off` of block `b` belongs to an AE-30-only setting.
fn ae30_only_byte(b: &Block, off: usize) -> bool {
    ae30_only_block(b)
        || b.table
            .params
            .iter()
            .find(|p| (p.off as usize..p.off as usize + p.len()).contains(&off))
            .is_some_and(|p| ae30_only(p.label()))
}

impl Editor {
    /// Whether a tone job has Part 1 (its tone choice and Temporary Tone).
    pub fn part1_busy(&self) -> bool {
        self.tone_job.as_ref().is_some_and(|j| !j.finished())
    }

    /// Whether a backup or restore is running.
    pub fn library_busy(&self) -> bool {
        self.backup.is_some() || self.restore.is_some()
    }

    fn settle(&self) -> Duration {
        if self.is_demo() {
            Duration::ZERO
        } else {
            TONE_SETTLE
        }
    }

    /// Whether reads go block by block (Bluetooth, serial links).
    pub(super) fn gentle(&self) -> bool {
        self.session.serial
            || self
                .link
                .as_ref()
                .is_some_and(|l| l.in_label.contains("Bluetooth"))
    }

    /// Ask for the missing parts of `img` (System or a Temporary Tone).
    fn read_missing(&mut self, img: &Image) {
        if img.blocks.iter().all(|b| b.missing() == b.data.len())
            && !self.gentle()
            && img.area != Area::System
        {
            self.session.read_area(TAG_LIB, img.area);
        } else {
            let reads = if self.session.serial {
                img.missing_reads_within(SERIAL_READ)
            } else {
                img.missing_reads()
            };
            self.session.read_blocks(TAG_LIB, reads);
        }
        self.pending.insert(TAG_LIB, 1);
    }

    /// Point Part 1 at a tone on the unit only (the editor's copy of the
    /// scene keeps Part 1's own choice).
    fn choose_part1(&mut self, sel: [u8; 3]) {
        let Some(b) = self.scene.block("Perf_part_1") else {
            return;
        };
        self.session.write(Addr(b.addr.0 + 2), &sel, false);
    }

    /// Place incoming data in a running job's image.
    pub(super) fn library_data(&mut self, addr: Addr, bytes: &[u8]) {
        if let Some(j) = &mut self.sys_job {
            j.image.apply(addr, bytes);
        }
        if let Some(img) = self.tone_job.as_mut().and_then(|j| j.reading.as_mut()) {
            img.apply(addr, bytes);
        }
    }

    /// When a job's timer runs out.
    pub(super) fn library_wake(&self, now: Instant) -> Option<Duration> {
        match self.tone_job.as_ref()?.step {
            Step::Settle(t) | Step::PutBack(t) => Some(t.saturating_duration_since(now)),
            Step::Start => Some(Duration::from_millis(50)),
            _ => None,
        }
    }

    // ---- System ------------------------------------------------------------

    /// Read the whole System area for a backup.
    pub(super) fn start_system_backup(&mut self) {
        let image = Image::new(Area::System);
        self.read_missing(&image);
        self.sys_job = Some(SystemJob {
            mode: Mode::Backup,
            written: None,
            image,
            retried: false,
            done: false,
            failed: None,
            corrected: 0,
            note: None,
        });
    }

    /// Write System settings from a backup made on model `from`, store them
    /// and read them back. Only blocks this model has are written; from an
    /// AE-20's file, the AE-30 keeps its own Thumb Pad/Motion settings.
    pub(super) fn start_system_restore(&mut self, file: &Image, from: Option<Model>) {
        let this = self.model();
        let ae20 = |m: Option<Model>| m == Some(Model::Ae20);
        let mut written = Image::new(Area::System);
        for (k, b) in file.blocks.iter().enumerate() {
            if !b.is_loaded() || (ae30_only_block(b) && (ae20(this) || ae20(from))) {
                continue;
            }
            let mut data = b.data.clone();
            if ae20(from) && !ae20(this) {
                if let Some(cur) = self.system.blocks.get(k).filter(|c| c.is_loaded()) {
                    for p in b.table.params.iter().filter(|p| ae30_only(p.label())) {
                        let r = p.off as usize..p.off as usize + p.len();
                        data[r.clone()].copy_from_slice(&cur.data[r]);
                    }
                }
            }
            written.apply(b.addr, &data);
        }
        let note = match (from, this) {
            (Some(Model::Ae30), Some(Model::Ae20)) => Some(
                tr("the System settings came from an AE-30; the AE-20 has no Thumb Pad or Motion controller, so those were left out")
                    .to_string(),
            ),
            (Some(Model::Ae20), Some(Model::Ae30)) => Some(
                tr("the System settings came from an AE-20; the Thumb Pad and Motion settings were kept as they were")
                    .to_string(),
            ),
            _ => None,
        };
        for b in written.blocks.iter().filter(|b| b.is_loaded()) {
            self.session.write(b.addr, &b.data, false);
        }
        self.session.write_system();
        let mut image = Image::new(Area::System);
        // Only the written blocks are read back: mark the others as present.
        let skip: Vec<(Addr, Vec<u8>)> = written
            .blocks
            .iter()
            .filter(|b| !b.is_loaded())
            .map(|b| (b.addr, vec![0; b.data.len()]))
            .collect();
        for (a, d) in skip {
            image.apply(a, &d);
        }
        self.read_missing(&image);
        self.sys_job = Some(SystemJob {
            mode: Mode::Restore,
            written: Some(written),
            image,
            retried: false,
            done: false,
            failed: None,
            corrected: 0,
            note,
        });
    }

    /// A System read finished: retry what's missing once, then compare
    /// (restore) and hand over to the backup or restore.
    fn system_read_done(&mut self) {
        let ae20 = self.model() == Some(Model::Ae20);
        let Some(j) = &mut self.sys_job else { return };
        if !j.image.is_loaded() && !j.retried {
            j.retried = true;
            let img = j.image.clone();
            self.read_missing(&img);
            return;
        }
        j.done = true;
        if let Some(w) = &j.written {
            let real: Vec<(usize, usize)> = differences(w, &j.image)
                .into_iter()
                .filter(|&(k, i)| !(ae20 && ae30_only_byte(&w.blocks[k], i)))
                .collect();
            if !real.is_empty() {
                j.failed = first_difference(w, &j.image);
            }
            j.corrected = corrected_by_unit(w, &j.image);
        }
        let job = self.sys_job.take().unwrap();
        match job.mode {
            Mode::Backup => self.backup_system_done(job),
            Mode::Restore => self.restore_system_done(job),
        }
    }

    // ---- tones -------------------------------------------------------------

    /// Back up user tones `slots`, or the named ones (all 512 when the names
    /// can't be read on this link).
    pub(super) fn start_tone_backup(&mut self, slots: Option<Vec<u16>>) {
        self.tone_job = Some(ToneJob::new(Mode::Backup, slots, Vec::new()));
        self.claim_part1();
    }

    /// Restore user tones (slot, tone).
    pub(super) fn start_tone_restore(&mut self, tones: Vec<(u16, Image)>) {
        let (slots, write) = tones.into_iter().unzip();
        self.tone_job = Some(ToneJob::new(Mode::Restore, Some(slots), write));
        self.claim_part1();
    }

    /// Stop the editor's own reads of Part 1's tone while a job has it.
    fn claim_part1(&mut self) {
        let tag = super::TAG_TONE + 1;
        self.tone_reload[0] = None;
        self.session.cancel_reads(|t| t != tag);
        // A read already running would put Part 1's own tone into the job's.
        self.session.abort(tag);
        self.pending.remove(&tag);
        self.pending.remove(&(tag | 1 << 32));
    }

    /// Stop the tone job: Part 1 is put back first.
    pub(super) fn cancel_tones(&mut self) {
        let Some(j) = &mut self.tone_job else { return };
        if j.finished() {
            return;
        }
        j.cancelled = true;
        if matches!(j.step, Step::Read | Step::SaveTone) {
            self.session.cancel_reads(|t| t != TAG_LIB);
            self.session.abort(TAG_LIB);
            self.pending.remove(&TAG_LIB);
        }
        if matches!(
            self.tone_job.as_ref().unwrap().step,
            Step::Start | Step::Settle(_) | Step::Read | Step::SaveTone
        ) {
            self.put_back_part1(Instant::now());
        }
    }

    /// Timers: start, read after settling, finish putting Part 1 back.
    pub(super) fn tone_tick(&mut self, now: Instant) {
        let Some(j) = &self.tone_job else { return };
        match j.step {
            Step::Start => self.tone_start(now),
            Step::Settle(t) if now >= t => {
                let img = Image::new(Area::TempTone(1));
                self.read_missing(&img);
                let j = self.tone_job.as_mut().unwrap();
                j.reading = Some(img);
                j.step = Step::Read;
            }
            Step::PutBack(t) if now >= t => self.tone_put_back_done(),
            _ => {}
        }
    }

    fn tone_start(&mut self, now: Instant) {
        if !self.scene.is_loaded() || self.pending.get(&super::TAG_SCENE).is_some_and(|&n| n > 0) {
            return;
        }
        let j = self.tone_job.as_mut().unwrap();
        if j.slots.is_none() {
            // Backup: which tones, from the names.
            match &self.user_tones {
                None => {
                    if !j.asked_names {
                        j.asked_names = true;
                        self.load_user_tones();
                    }
                    return;
                }
                Some(names) => {
                    let all = self.tone_names_unknown;
                    j.slots = Some(
                        (0..USER_TONES)
                            .filter(|&n| {
                                let name = names[usize::from(n)].trim();
                                all || (!name.is_empty() && name != "INIT TONE")
                            })
                            .collect(),
                    );
                }
            }
        }
        let sel = self.part_tone(1).map(|(m, l, p)| [m, l, p]).unwrap();
        let editable = self.tone_editable(1);
        let j = self.tone_job.as_mut().unwrap();
        j.cur = Some(sel);
        j.saved = Some(Part1 { sel, tone: None });
        if editable {
            if self.tones[0].is_loaded() {
                j.saved.as_mut().unwrap().tone = Some(self.tones[0].clone());
            } else {
                // Read Part 1's tone as it is now, to put it back afterwards.
                let img = Image::new(Area::TempTone(1));
                j.reading = Some(img.clone());
                j.step = Step::SaveTone;
                self.read_missing(&img);
                return;
            }
        }
        self.tone_begin(now);
    }

    /// Start on the next slot, or put Part 1 back after the last.
    fn tone_begin(&mut self, now: Instant) {
        let settle = self.settle();
        let j = self.tone_job.as_mut().unwrap();
        let slots = j.slots.as_deref().unwrap_or_default();
        let Some(&slot) = slots.get(j.next) else {
            return self.put_back_part1(now);
        };
        j.tries = 0;
        if j.mode == Mode::Restore {
            let img = j.write[j.next].retarget(Area::TempTone(1));
            for b in img.blocks.iter().filter(|b| b.is_loaded()) {
                self.session.write(b.addr, &b.data, false);
            }
            self.session.write_tone(1, slot);
        }
        self.select_slot(slot);
        self.tone_job.as_mut().unwrap().step = Step::Settle(now + settle);
    }

    /// Choose user tone `slot` for Part 1, so the unit loads it (by way of
    /// another tone if Part 1 already plays it).
    fn select_slot(&mut self, slot: u16) {
        let sel = user_sel(slot);
        let j = self.tone_job.as_mut().unwrap();
        let again = j.cur == Some(sel);
        j.cur = Some(sel);
        if again {
            self.choose_part1(OTHER_TONE);
        }
        self.choose_part1(sel);
    }

    /// A Temporary Tone 1 read finished.
    fn tone_read_done(&mut self) {
        let now = Instant::now();
        let settle = self.settle();
        let names = self.user_tones.clone();
        let names_known = !self.tone_names_unknown;
        let Some(j) = &mut self.tone_job else { return };
        let img = j
            .reading
            .take()
            .unwrap_or_else(|| Image::new(Area::TempTone(1)));
        if !img.is_loaded() && j.tries == 0 && !j.cancelled {
            j.tries = 1;
            j.reading = Some(img.clone());
            self.read_missing(&img);
            return;
        }
        if matches!(j.step, Step::SaveTone) {
            if img.is_loaded() {
                j.saved.as_mut().unwrap().tone = Some(img);
                return self.tone_begin(now);
            }
            // Without Part 1's tone it couldn't be put back: don't start.
            j.not_started = Some(tr("Part 1's tone couldn't be read").into());
            j.saved = None;
            j.step = Step::Finished;
            return self.tone_job_done();
        }
        if !matches!(j.step, Step::Read) {
            return;
        }
        let slot = j.slots.as_ref().unwrap()[j.next];
        match j.mode {
            Mode::Backup => {
                let want = names
                    .as_ref()
                    .and_then(|n| n.get(usize::from(slot)))
                    .map(|n| n.trim().to_string())
                    .filter(|n| names_known && !n.is_empty());
                let got = img.scene_name().unwrap_or_default();
                if !img.is_loaded() {
                    j.failed.push((slot, tr("not read completely").into()));
                } else if want.as_ref().is_some_and(|w| *w != got.trim()) {
                    if j.tries < 2 {
                        // The unit may not have loaded it yet: read again later.
                        j.tries = 2;
                        j.step = Step::Settle(now + TONE_RETRY.max(settle));
                        return;
                    }
                    j.failed.push((
                        slot,
                        tr!(
                            "read \"{got}\" instead of \"{want}\"",
                            got,
                            want = want.unwrap()
                        ),
                    ));
                } else {
                    j.got.push((slot, img));
                }
            }
            Mode::Restore => {
                let written = j.write[j.next].retarget(Area::TempTone(1));
                if let Some(d) = first_difference(&written, &img) {
                    j.failed.push((slot, d));
                } else {
                    j.corrected += corrected_by_unit(&written, &img);
                }
                if let (Some(n), Some(t)) = (written.scene_name(), &mut self.user_tones) {
                    t[usize::from(slot)] = n;
                }
            }
        }
        let j = self.tone_job.as_mut().unwrap();
        j.next += 1;
        if j.cancelled {
            return self.put_back_part1(now);
        }
        self.tone_begin(now);
    }

    /// Choose Part 1's own tone again; its contents follow once loaded.
    fn put_back_part1(&mut self, now: Instant) {
        let settle = self.settle();
        let Some(j) = &mut self.tone_job else { return };
        let Some(saved) = j.saved.clone() else {
            j.step = Step::Finished;
            return self.tone_job_done();
        };
        let changed = j.cur != Some(saved.sel);
        j.cur = Some(saved.sel);
        j.reading = None;
        if changed {
            self.choose_part1(saved.sel);
            self.tone_job.as_mut().unwrap().step = Step::PutBack(now + settle);
        } else {
            self.tone_put_back_done();
        }
    }

    fn tone_put_back_done(&mut self) {
        let Some(j) = &mut self.tone_job else { return };
        j.step = Step::Finished;
        match j.saved.as_ref().and_then(|s| s.tone.clone()) {
            Some(img) => {
                for b in img.blocks.iter().filter(|b| b.is_loaded()) {
                    self.session.write(b.addr, &b.data, false);
                }
                self.tones[0] = img;
            }
            None => self.load_tone(1),
        }
        self.tone_job_done();
    }

    /// Hand the finished tone job to the backup or restore.
    fn tone_job_done(&mut self) {
        let Some(job) = self.tone_job.take() else {
            return;
        };
        match job.mode {
            Mode::Backup => self.backup_tones_done(job),
            Mode::Restore => self.restore_tones_done(job),
        }
    }

    /// A read with [`TAG_LIB`] finished.
    pub(super) fn library_read_done(&mut self) {
        if self.sys_job.is_some() {
            self.system_read_done();
        } else if self.tone_job.is_some() {
            self.tone_read_done();
        }
    }
}
