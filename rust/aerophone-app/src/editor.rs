//! The editor's state and its conversation with the instrument, without any
//! GUI code: the window calls [`Editor::tick`] every frame and the
//! `set_*`/`select_*`/`save_*` methods on user actions.
//!
//! Editing model: every change is written straight into the instrument's
//! Temporary Scene / Temporary Tone, so you hear it at once. Nothing is
//! stored until "Save to user scene", which sends Roland's write command.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use aerophone_core::image::{name_bytes, Area, Image};
use aerophone_core::params::{data, Param};
use aerophone_core::scene::SceneRef;
use aerophone_core::session::{Event, SceneName, Session, SERIAL_READ, USER_TONES};
use aerophone_core::svz;
use aerophone_core::sysex::{Addr, Identity, Model};
use aerophone_core::syx;

use crate::i18n::{tr, trn};
use crate::midi::{self, Link, Waker};
use crate::tr;

mod clipboard;
mod compare;
mod diff;
mod favorites;
mod library;
mod organize;
mod playlist;
mod print;
mod variation;
pub use clipboard::{Clip, Section, CONTROLLERS};
pub use diff::{DiffRow, DiffSource};
pub use favorites::{parse_tags, Favorites, Item, Mark};
pub use library::{SystemJob, ToneJob};
pub use organize::{slot_label, Organize, SlotOp};
pub use playlist::{Entry, Playlist};
pub use variation::{Rng, VaryGroup, VARY_GROUPS};

const TAG_SETUP: u64 = 1;
const TAG_SCENE: u64 = 2;
const TAG_SYSTEM: u64 = 3;
const TAG_TONE: u64 = 10; // + part
const TAG_BACKUP: u64 = 100;
const TAG_RESTORE: u64 = 200;
/// Reads of a tone or System backup/restore (see `library`).
const TAG_LIB: u64 = 300;

/// Edits to the same setting this close together undo as one step.
const UNDO_MERGE: Duration = Duration::from_millis(1200);
/// How much breath history the monitor keeps.
pub const BREATH_LOG: Duration = Duration::from_secs(30);
/// The instrument needs a moment to load a newly chosen scene or tone.
const SETTLE: Duration = Duration::from_millis(300);

/// Which local copy an edit applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Scene,
    Tone(u8),
    System,
}

impl Target {
    pub fn area(self) -> Area {
        match self {
            Target::Scene => Area::TempScene,
            Target::Tone(p) => Area::TempTone(p),
            Target::System => Area::System,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Edit {
    pub target: Target,
    pub addr: Addr,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
    pub label: String,
    at: Instant,
    /// Edits with the same nonzero group undo and redo together (a paste).
    group: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conn {
    Offline,
    Connecting,
    Online(Identity),
    Failed(String),
}

/// A backup of user scenes in progress.
///
/// Reading stored scenes: one RQ1 starting at a user scene makes the AE-30
/// stream that scene and many following ones (in bursts, ~1.3 s per scene),
/// so the backup keeps everything that arrives and, when the stream ends,
/// starts again at the first scene still missing. A scene the stream won't
/// deliver is read block by block, and skipped if that fails too.
#[derive(Debug)]
pub struct Backup {
    pub path: std::path::PathBuf,
    /// Scenes to save (0-based), in order.
    pub want: Vec<u16>,
    /// Also back up the user tones / System settings (read before the scenes).
    pub tones: bool,
    pub system: bool,
    /// The tones to read (None: the named ones).
    tone_slots: Option<Vec<u16>>,
    /// A ZENOLOGY tone bank instead of a `.syx` backup.
    pub zenology: bool,
    phase: Phase,
    tone_images: Vec<(u16, Image)>,
    /// Tones that couldn't be read, and why.
    pub tone_failed: Vec<(u16, String)>,
    tone_note: Option<String>,
    system_image: Option<Image>,
    cancelled: bool,
    images: Vec<Option<Image>>,
    start: Option<u16>,
    block_mode: bool,
    gave_up: Vec<u16>,
    pub started: Instant,
    /// Reading scenes to move, swap or copy (see `organize`).
    pub organize: Option<Organize>,
}

impl Backup {
    fn loaded(&self, n: u16) -> bool {
        self.images[usize::from(n)]
            .as_ref()
            .is_some_and(Image::is_loaded)
    }

    /// (scenes finished, scenes wanted); see [`Editor::backup_progress`]
    /// for the whole backup.
    pub fn progress(&self) -> (usize, usize) {
        let done = self
            .want
            .iter()
            .filter(|&&n| self.loaded(n) || self.gave_up.contains(&n))
            .count();
        (done, self.want.len())
    }

    fn next_missing(&self) -> Option<u16> {
        self.want
            .iter()
            .copied()
            .find(|&n| !self.loaded(n) && !self.gave_up.contains(&n))
    }
}

/// What a backup or restore is working on, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    System,
    Tones,
    Scenes,
}

/// What to back up.
#[derive(Debug, Clone, Default)]
pub struct BackupWhat {
    /// User scenes (0-based).
    pub scenes: Vec<u16>,
    /// The user tones with names (all 512 if the names can't be read).
    pub tones: bool,
    /// Instead, exactly these user tones (0-based), named or not.
    pub tone_slots: Option<Vec<u16>>,
    pub system: bool,
    /// Write the tones as a ZENOLOGY `.bin` bank (at most
    /// [`svz::BANK_TONES`]; scenes and System aren't read) instead of a
    /// `.syx` backup.
    pub zenology: bool,
}

/// What to restore, from a backup file.
#[derive(Debug, Clone, Default)]
pub struct RestoreWhat {
    /// (target user scene 0..600, scene)
    pub scenes: Vec<(u16, Image)>,
    /// (user tone slot 0..512, tone)
    pub tones: Vec<(u16, Image)>,
    pub system: Option<Image>,
    /// The model the file came from, if it says.
    pub from: Option<Model>,
}

/// Writing scenes back to user slots, each checked by reading it back.
///
/// Per scene: its blocks go to the Temporary Scene (DT1), the scene-write
/// command stores it in the target slot, then the slot is read back block
/// by block and compared byte for byte with what was sent.
#[derive(Debug)]
pub struct Restore {
    /// (target user scene 0..600, scene data), in order.
    pub items: Vec<(u16, Image)>,
    pub next: usize,
    verify: Option<Image>,
    retried: bool,
    /// The read-back differed and the differences were written directly
    /// into the stored scene; this read-back is the second check.
    patched: bool,
    /// Bytes the store command changed and the patch put right.
    pub patched_bytes: usize,
    /// Values invalid in the file that the AE-30 replaced with valid ones.
    pub corrected: usize,
    /// Target slots whose read-back didn't match, with the first differing block.
    pub failed: Vec<(u16, String)>,
    pub started: Instant,
    /// The scene the AE-30 was on before, to return to afterwards.
    return_to: Option<(u8, u8, u8)>,
    phase: Phase,
    /// System settings and tones still to write (before the scenes).
    system: Option<Image>,
    from: Option<Model>,
    tones: Vec<(u16, Image)>,
    tone_count: usize,
    /// How the System and tone parts went.
    pub system_done: Option<SystemJob>,
    pub tones_done: Option<ToneJob>,
    /// The Temporary Scene was used for staging scenes.
    scenes_started: bool,
    cancelled: bool,
    /// Writing scenes to their new slots (see `organize`).
    pub organize: Option<Organize>,
}

/// Where each scene in a `.syx` file goes: backed-up user scenes return to
/// their own slots, unless `start` (0-based) is given, which places the
/// scenes one after another from that slot. Single scene files (addressed to
/// the Temporary Scene) need `start`.
pub fn restore_plan(
    file: Vec<(Area, Image)>,
    start: Option<u16>,
) -> Result<Vec<(u16, Image)>, String> {
    let mut out = Vec::new();
    for (i, (area, img)) in file.into_iter().enumerate() {
        if !img.is_loaded() {
            return Err(tr!("scene {n} in the file is incomplete", n = i + 1));
        }
        let slot = match (start, area) {
            (Some(s), _) => s + i as u16,
            (None, Area::UserScene(n)) => n,
            (None, _) => {
                return Err(
                    tr("this file isn't a user-scene backup: choose a slot to start at").into(),
                )
            }
        };
        if slot >= 600 {
            return Err(tr!(
                "not enough slots: scene {n} would go past U12-50",
                n = i + 1
            ));
        }
        out.push((slot, img));
    }
    Ok(out)
}

/// Whether a byte of a written block is one the AE-30 may rewrite as it
/// takes the data, without changing the sound, so a read-back difference
/// there isn't an error:
/// - values outside their documented range, which it replaces with valid ones;
/// - parameters of an effect whose type is Thru/Off (type 0), which it
///   resets to its own defaults (seen in factory INIT scenes).
fn invalid_in_file(b: &aerophone_core::image::Block, off: usize) -> bool {
    let Some(p) = b
        .table
        .params
        .iter()
        .filter(|p| p.fx.is_none())
        .find(|p| (p.off as usize..p.off as usize + p.len()).contains(&off))
    else {
        return false;
    };
    let type_off = match b.entry.table.as_str() {
        "Perf_mfx" | "Perf_ifx" | "PCMEX_mfx" => Some(0),
        "Perf_cho" | "Perf_dly" | "Perf_rev" => Some(1),
        _ => None,
    };
    if p.generic && type_off.is_some_and(|t| b.data.get(t) == Some(&0)) {
        return true;
    }
    p.raw(&b.data)
        .is_some_and(|raw| raw < p.min + p.vofs || raw > p.max.max(p.min) + p.vofs)
}

/// Bytes where a read-back differs from what was written, as
/// (block index, offset), leaving out values that were invalid in the file.
pub fn differences(written: &Image, read: &Image) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (k, (w, r)) in written.blocks.iter().zip(&read.blocks).enumerate() {
        if !w.is_loaded() {
            continue;
        }
        for (i, (a, b)) in w.data.iter().zip(&r.data).enumerate() {
            if (!r.is_loaded() || a != b) && !invalid_in_file(w, i) {
                out.push((k, i));
            }
        }
    }
    out
}

/// How many bytes differ only because the file held invalid values.
pub fn corrected_by_unit(written: &Image, read: &Image) -> usize {
    written
        .blocks
        .iter()
        .zip(&read.blocks)
        .filter(|(w, r)| w.is_loaded() && r.is_loaded())
        .map(|(w, r)| {
            w.data
                .iter()
                .zip(&r.data)
                .enumerate()
                .filter(|&(i, (a, b))| a != b && invalid_in_file(w, i))
                .count()
        })
        .sum()
}

/// A readable description of the first real difference, if any.
pub fn first_difference(written: &Image, read: &Image) -> Option<String> {
    let (k, i) = *differences(written, read).first()?;
    let (w, r) = (&written.blocks[k], &read.blocks[k]);
    Some(if !r.is_loaded() {
        tr!("{block} not read back", block = w.name())
    } else {
        tr!(
            "{block} byte {offset}: wrote {wrote}, read {read}",
            block = w.name(),
            offset = format!("{i:#04x}"),
            wrote = format!("{:02X}", w.data[i]),
            read = format!("{:02X}", r.data[i])
        )
    })
}

pub struct Editor {
    link: Option<Link>,
    pub session: Session,
    pub conn: Conn,
    pub setup: Image,
    pub scene: Image,
    pub tones: Vec<Image>,
    pub system: Image,
    /// User scene names, 600 slots ("" = not known yet).
    pub user_names: Vec<String>,
    /// Preset scenes in panel order.
    pub preset_names: Vec<SceneName>,
    /// User tone names, 512 slots, once listed.
    pub user_tones: Option<Vec<String>>,
    /// The user tone names can't be read on this link (the unit sends the
    /// whole list in one burst; see [`Editor::serial_link`]): `user_tones`
    /// then holds empty names, and an empty name doesn't mean an unused slot.
    pub tone_names_unknown: bool,
    pub undo: Vec<Edit>,
    pub redo: Vec<Edit>,
    /// The Temporary Scene has changes not saved to a user scene.
    pub dirty: bool,
    pub status: Option<(String, Instant, bool)>,
    pub backup: Option<Backup>,
    pub restore: Option<Restore>,
    /// The tone / System part of a backup or restore, while it runs.
    tone_job: Option<ToneJob>,
    sys_job: Option<SystemJob>,
    /// Breath controller value and when it last moved (from the unit's MIDI out).
    pub breath: (u8, Instant),
    /// The breath values of the last [`BREATH_LOG`] (breath monitor).
    pub breath_log: std::collections::VecDeque<(Instant, u8)>,
    pub note: Option<u8>,
    /// Pitch bend from the unit (-8192..8191) and when it last moved.
    pub bend: (i16, Instant),
    pub last_rx: Option<Instant>,
    /// Channel messages from the unit, for pedal/MIDI control (`control.rs`);
    /// the app takes them each frame (only the latest are kept).
    pub channel_in: Vec<Vec<u8>>,
    /// The Live screen's playlist.
    pub playlist: Playlist,
    /// While in demo mode: the real setlists and cached preset names.
    saved_playlist: Option<Playlist>,
    /// Favorites and tags of scenes and tones.
    pub favorites: Favorites,
    /// While in demo mode: the real favorites (the demo's aren't saved).
    saved_favorites: Option<Favorites>,
    /// Port checks in a row that didn't find the link's ports.
    port_misses: u8,
    saved_presets: Option<Vec<SceneName>>,
    pending: HashMap<u64, usize>,
    scene_reload: Option<Instant>,
    tone_reload: [Option<Instant>; 4],
    current: Option<SceneRef>,
    loading_names: bool,
    /// Serial links: read the scene names once the scene (and so its tone
    /// reads) has loaded.
    names_after_scene: bool,
    /// When the user tone names were last asked for.
    tone_list_asked: Option<Instant>,
    /// A/B compare (see `compare`).
    compare: compare::Compare,
    /// Copied scene sections and tones (see `clipboard`).
    pub clipboard: Option<Clip>,
    /// The last group number of edits that undo together.
    edit_groups: u64,
    /// Scenes read or opened for Compare Scenes (see `diff`).
    peeks: diff::Peeks,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    pub fn new() -> Self {
        let now = Instant::now();
        Editor {
            link: None,
            session: Session::default(),
            conn: Conn::Offline,
            setup: Image::new(Area::Setup),
            scene: Image::new(Area::TempScene),
            tones: (1..=4).map(|p| Image::new(Area::TempTone(p))).collect(),
            system: Image::new(Area::System),
            user_names: vec![String::new(); 600],
            preset_names: load_preset_cache(),
            user_tones: None,
            tone_names_unknown: false,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            status: None,
            backup: None,
            restore: None,
            tone_job: None,
            sys_job: None,
            breath: (0, now),
            breath_log: Default::default(),
            note: None,
            bend: (0, now),
            last_rx: None,
            channel_in: Vec::new(),
            playlist: Playlist::load(),
            saved_playlist: None,
            favorites: Favorites::load(),
            saved_favorites: None,
            port_misses: 0,
            saved_presets: None,
            pending: HashMap::new(),
            scene_reload: None,
            tone_reload: [None; 4],
            current: None,
            loading_names: false,
            names_after_scene: false,
            tone_list_asked: None,
            compare: compare::Compare::default(),
            clipboard: None,
            edit_groups: 0,
            peeks: diff::Peeks::default(),
        }
    }

    // ---- connection --------------------------------------------------------

    pub fn connect(&mut self, port: Option<&str>, waker: Option<Waker>) {
        self.disconnect();
        let hints: Vec<&str> = match port {
            Some(p) => vec![p],
            None => midi::DEFAULT_PORT_HINTS.to_vec(),
        };
        #[cfg(windows)]
        let opened = Link::open_within(&hints, waker, Duration::from_secs(5));
        #[cfg(not(windows))]
        let opened = Link::open(&hints, waker);
        match opened {
            Ok(link) => {
                if serial_link(&link.in_label) {
                    self.session.serial = true;
                    self.session.gap_percent = 300;
                }
                // Developer aid: `AE30_PACE=200` doubles the gap between
                // messages (for testing slow links).
                if let Some(p) = std::env::var("AE30_PACE").ok().and_then(|v| v.parse().ok()) {
                    self.session.gap_percent = p;
                }
                log(format_args!(
                    "connect {} (pace {}%{})",
                    link.in_label,
                    self.session.gap_percent,
                    if self.session.serial { ", serial" } else { "" }
                ));
                self.link = Some(link);
                self.conn = Conn::Connecting;
                self.session.identify();
            }
            Err(e) => {
                log(format_args!("connect failed: {e}"));
                self.conn = Conn::Failed(e);
            }
        }
    }

    /// Demo mode: connect to a simulated AE-30. Everything works on its
    /// memory and nothing is sent over MIDI. Setlists live in memory only.
    pub fn connect_demo(&mut self, waker: Option<Waker>) {
        self.disconnect();
        self.link = Some(Link::demo());
        // A ready-made setlist (never saved: it has no folder).
        let mut demo = Playlist::default();
        demo.lists[0].name = "Demo Gig".into();
        demo.lists[0].entries = aerophone_core::sim::demo_setlist()
            .into_iter()
            .zip(DEMO_SONGS.iter().chain(std::iter::repeat(&"")))
            .map(|((source, scene), song)| playlist::Entry {
                scene,
                source: Some(source),
                slot: None,
                changed: false,
                stored: false,
                song: song.to_string(),
                note: String::new(),
            })
            .collect();
        self.saved_playlist = Some(std::mem::replace(&mut self.playlist, demo));
        // A few marks to show what they do (in memory only).
        let mut demo_marks = Favorites::default();
        for (item, star, tags) in [
            (Item::UserScene(0), true, "sax, ballad"),
            (Item::UserScene(4), true, "lead"),
            (Item::UserScene(6), false, "ballad"),
            (Item::PresetTone(71, 72, 0), true, ""),
        ] {
            let _ = demo_marks.set_tags("AE-30", item, "", tags);
            if star {
                let _ = demo_marks.toggle_star("AE-30", item, "");
            }
        }
        self.saved_favorites = Some(std::mem::replace(&mut self.favorites, demo_marks));
        self.saved_presets = Some(std::mem::take(&mut self.preset_names));
        self.conn = Conn::Connecting;
        self.session.identify();
        if let Some(w) = waker {
            w();
        }
    }

    pub fn is_demo(&self) -> bool {
        self.link.as_ref().is_some_and(Link::is_demo)
    }

    pub fn disconnect(&mut self) {
        self.port_misses = 0;
        self.tone_list_asked = None;
        self.compare_clear();
        self.names_after_scene = false;
        if let Some(p) = self.saved_playlist.take() {
            self.playlist = p;
        }
        if let Some(f) = self.saved_favorites.take() {
            self.favorites = f;
        }
        if let Some(p) = self.saved_presets.take() {
            // Leaving demo mode: forget the simulated unit's names.
            self.preset_names = p;
            self.user_names.iter_mut().for_each(String::clear);
            self.user_tones = None;
        }
        if self.tone_names_unknown {
            // Placeholder names; a better link may read the real ones.
            self.user_tones = None;
            self.tone_names_unknown = false;
        }
        self.link = None;
        self.session = Session::default();
        self.pending.clear();
        self.conn = Conn::Offline;
        self.backup = None;
        self.restore = None;
        self.tone_job = None;
        self.sys_job = None;
        self.peeks = diff::Peeks {
            file: self.peeks.file.take(),
            ..Default::default()
        };
    }

    pub fn is_online(&self) -> bool {
        matches!(self.conn, Conn::Online(_))
    }

    /// Drop the link when its MIDI ports are gone (USB unplugged, Bluetooth
    /// disconnected). Nothing else notices while the unit is idle. The
    /// Failed state makes the app look for the AE-30 again.
    pub fn check_ports(&mut self) {
        let Some(link) = self.link.as_ref().filter(|l| !l.is_demo()) else {
            return;
        };
        let Ok((ins, outs)) = midi::list_ports() else {
            return;
        };
        if ins.contains(&link.in_label) && outs.contains(&link.out_label) {
            self.port_misses = 0;
            return;
        }
        // Missing once can be a glitch (Bluetooth MIDI); letting
        // go of the port then made the system close the connection for real.
        self.port_misses += 1;
        log(format_args!(
            "port \"{}\" missing ({}x): in {ins:?}",
            link.in_label, self.port_misses
        ));
        if self.port_misses < 2 {
            return;
        }
        // English: the welcome screen tells "no MIDI…" errors apart; it shows
        // its own translated headline with this as the details.
        let e = format!("no MIDI port \"{}\" any more (disconnected)", link.in_label);
        self.disconnect();
        self.conn = Conn::Failed(e);
    }

    pub fn port_name(&self) -> Option<&str> {
        self.link.as_ref().map(|l| l.in_label.as_str())
    }

    pub fn model(&self) -> Option<Model> {
        match &self.conn {
            Conn::Online(id) => Some(id.model),
            _ => None,
        }
    }

    /// The connected model's name for messages ("AE-30" until known).
    pub fn device_name(&self) -> &'static str {
        match self.model() {
            Some(Model::Ae20) => "AE-20",
            _ => "AE-30",
        }
    }

    /// Settings for the AE-30's Thumb Pad and Motion controller, which the
    /// AE-20 doesn't have: hidden while an AE-20 is connected. (It still
    /// keeps them in memory, so reads and backups are unchanged.)
    pub fn hides(&self, p: &Param) -> bool {
        self.model() == Some(Model::Ae20) && ae30_only(p.label())
    }

    /// Controllers-tab entries the connected model doesn't have.
    pub fn hides_controller(&self, key: &str) -> bool {
        self.model() == Some(Model::Ae20) && matches!(key, "pad_1" | "motion_1")
    }

    pub fn is_loading(&self) -> bool {
        self.pending.values().any(|&n| n > 0) || self.loading_names
    }

    pub fn tell(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now(), false));
    }

    pub fn warn(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now(), true));
    }

    /// Do pending MIDI work. Returns how soon to call again.
    pub fn tick(&mut self) -> Option<Duration> {
        let now = Instant::now();
        if let Some(link) = &mut self.link {
            match link.pump(&mut self.session) {
                Ok(other) => {
                    for m in other {
                        self.channel_message(&m, now);
                    }
                }
                Err(e) => {
                    self.disconnect();
                    self.conn = Conn::Failed(e);
                    return None;
                }
            }
        }
        if self.session.received_count > 0 {
            self.last_rx = Some(now);
        }
        for ev in self.session.take_events() {
            self.event(ev, now);
        }
        self.check_backup();
        self.tone_tick(now);
        // Flush what the events queued.
        if let Some(link) = &mut self.link {
            let _ = link.pump(&mut self.session);
        }
        if self.scene_reload.is_some_and(|t| now >= t) {
            self.scene_reload = None;
            self.load_scene();
        }
        for p in 0..4 {
            if self.tone_reload[p].is_some_and(|t| now >= t) {
                self.tone_reload[p] = None;
                self.load_tone(p as u8 + 1);
            }
        }
        let mut wake = self.session.next_wake(now);
        if let Some(d) = self.library_wake(now) {
            wake = Some(wake.map_or(d, |w| w.min(d)));
        }
        if let Some(d) = self.playlist_tick(now) {
            wake = Some(wake.map_or(d, |w| w.min(d)));
        }
        if let Some(d) = self.compare_tick(now) {
            wake = Some(wake.map_or(d, |w| w.min(d)));
        }
        for t in self
            .tone_reload
            .iter()
            .chain([&self.scene_reload])
            .flatten()
        {
            let d = t.saturating_duration_since(now);
            wake = Some(wake.map_or(d, |w| w.min(d)));
        }
        wake
    }

    fn channel_message(&mut self, m: &[u8], now: Instant) {
        if self.channel_in.len() >= 256 {
            self.channel_in.remove(0);
        }
        self.channel_in.push(m.to_vec());
        match (m.first().map(|s| s & 0xF0), m.get(1), m.get(2)) {
            (Some(0xB0), Some(&2 | &11), Some(&v)) => {
                self.breath = (v, now);
                self.breath_log.push_back((now, v));
                while self
                    .breath_log
                    .front()
                    .is_some_and(|(t, _)| now.duration_since(*t) > BREATH_LOG)
                {
                    self.breath_log.pop_front();
                }
            }
            (Some(0xE0), Some(&lsb), Some(&msb)) => {
                self.bend = (((i16::from(msb) << 7) | i16::from(lsb)) - 8192, now)
            }
            (Some(0x90), Some(&n), Some(&v)) if v > 0 => self.note = Some(n),
            (Some(0x80), Some(&n), _) | (Some(0x90), Some(&n), Some(0)) if self.note == Some(n) => {
                self.note = None;
            }
            _ => {}
        }
    }

    fn done(&mut self, tag: u64) -> bool {
        match self.pending.get_mut(&tag) {
            Some(n) if *n > 0 => {
                *n -= 1;
                *n == 0
            }
            _ => false,
        }
    }

    fn event(&mut self, ev: Event, now: Instant) {
        match &ev {
            Event::Data { .. } => {}
            Event::SceneNames { user, bank, scenes } => log(format_args!(
                "names {} bank {bank}: {}",
                if *user { "user" } else { "preset" },
                scenes.len()
            )),
            Event::UserToneNames(n) => log(format_args!("user tone names: {}", n.len())),
            e => log(format_args!("{e:?}")),
        }
        match ev {
            Event::Identity(id) => {
                self.session.device = id.device;
                let first = !self.is_online();
                self.conn = Conn::Online(id);
                if first {
                    self.load_everything();
                }
            }
            Event::IdentityTimeout => {
                // Let go of the port, so the app keeps looking and tries
                // again (a Bluetooth instrument may need a moment after
                // pairing). Holding on to it stopped all retries.
                self.disconnect();
                self.conn = Conn::Failed(
                    tr("The Aerophone didn't answer. Is it on, with its USB driver mode set to Generic?")
                        .into(),
                );
            }
            Event::Data { addr, data } => self.data(addr, &data, now),
            // Serial links (Bluetooth MIDI on Windows) can stop receiving for
            // good while the port stays listed: reconnect instead of carrying
            // on without answers.
            Event::ReadDone { received: 0, .. } if self.session.serial => self.lost(),
            Event::SceneNames {
                user: true,
                ref scenes,
                ..
            } if self.session.serial && scenes.is_empty() => self.lost(),
            Event::ReadDone { tag, .. } => {
                if !self.done(tag) {
                    return;
                }
                match tag {
                    TAG_SCENE => self.finish_image(TAG_SCENE),
                    TAG_SETUP => self.finish_image(TAG_SETUP),
                    TAG_SYSTEM => self.finish_image(TAG_SYSTEM),
                    t if (TAG_TONE + 1..=TAG_TONE + 4).contains(&t) => self.finish_image(t),
                    TAG_BACKUP => self.backup_next(),
                    TAG_RESTORE => self.restore_check(),
                    TAG_LIB => self.library_read_done(),
                    diff::TAG_PEEK => self.peek_done(),
                    _ => {}
                }
            }
            Event::SceneNames { user, bank, scenes } => {
                if user {
                    let model = self.device_name();
                    for s in scenes {
                        let n = usize::from(s.lsb) * 50 + usize::from(s.pc);
                        if let Some(slot) = self.user_names.get_mut(n) {
                            slot.clone_from(&s.name);
                            // A mark on a slot that now holds another scene goes.
                            self.favorites
                                .slot_named(model, Item::UserScene(n as u16), &s.name);
                        }
                    }
                } else {
                    if bank == 0 {
                        self.preset_names.clear();
                    }
                    self.preset_names.extend(scenes);
                    if bank == 11 && !self.is_demo() {
                        save_preset_cache(&self.preset_names);
                    }
                }
                if !user && bank == 11 || user && bank == 11 && !self.preset_names.is_empty() {
                    self.loading_names = false;
                }
            }
            Event::UserToneNames(names) => {
                let model = self.device_name();
                for (i, n) in names.iter().enumerate() {
                    self.favorites
                        .slot_named(model, Item::UserTone(i as u16), n);
                }
                self.user_tones = Some(names);
            }
        }
    }

    /// Place incoming data, and react to changes made on the instrument.
    fn data(&mut self, addr: Addr, bytes: &[u8], now: Instant) {
        // While restoring, the Temporary Scene is a staging area: don't
        // reload it (that would interleave reads with the writes).
        // A tone backup borrows Part 1 the same way.
        let restoring = self.restore.is_some() || self.part1_busy();
        if let Some(r) = &mut self.restore {
            if let Some(v) = &mut r.verify {
                v.apply(addr, bytes);
            }
        }
        self.library_data(addr, bytes);
        self.peek_data(addr, bytes);
        let before = self.current_scene();
        self.setup.apply(addr, bytes);
        if self.setup.is_loaded() && !restoring {
            let after = self.current_scene();
            if before.is_some() && after != before {
                // The scene was changed on the instrument (or by us).
                self.current = after;
                self.scene_reload = Some(now + SETTLE);
                self.compare_clear();
            }
        }
        let tone_before: Vec<_> = (1..=4).map(|p| self.part_tone(p)).collect();
        if !self.scene.apply(addr, bytes).is_empty() && self.scene.is_loaded() && !restoring {
            for p in 1..=4u8 {
                if self.part_tone(p) != tone_before[usize::from(p - 1)] {
                    self.tone_reload[usize::from(p - 1)] = Some(now + SETTLE);
                }
            }
        }
        // While a tone job has Part 1, its Temporary Tone holds other
        // tones; the editor's copy keeps Part 1's own (put back afterwards).
        let skip = usize::from(self.part1_busy());
        for t in self.tones.iter_mut().skip(skip) {
            t.apply(addr, bytes);
        }
        self.system.apply(addr, bytes);
        if let Some(b) = &mut self.backup {
            if let Some(Area::UserScene(n)) = syx::scene_area_of(addr) {
                b.images[usize::from(n)]
                    .get_or_insert_with(|| Image::new(Area::UserScene(n)))
                    .apply(addr, bytes);
            }
        }
    }

    // ---- loading -----------------------------------------------------------

    fn image_mut(&mut self, tag: u64) -> &mut Image {
        match tag {
            TAG_SETUP => &mut self.setup,
            TAG_SCENE => &mut self.scene,
            TAG_SYSTEM => &mut self.system,
            t => &mut self.tones[(t - TAG_TONE - 1) as usize],
        }
    }

    /// Read an area with one streamed request; `finish_image` follows up.
    fn stream(&mut self, tag: u64) {
        self.session.cancel_reads(|t| t != tag);
        // Over Bluetooth, ask block by block: a streamed area comes back as
        // one fast burst, which can make an AE-20 drop its Bluetooth link.
        // Paced requests also pace the replies.
        let serial = self.session.serial;
        let gentle = self.gentle();
        let img = self.image_mut(tag);
        img.invalidate();
        let area = img.area;
        if gentle {
            let blocks = if serial {
                img.missing_reads_within(SERIAL_READ)
            } else {
                img.missing_reads()
            };
            self.session.read_blocks(tag, blocks);
        } else {
            self.session.read_area(tag, area);
        }
        self.pending.insert(tag, 1);
    }

    /// After a streamed read: fetch any blocks that didn't arrive.
    fn finish_image(&mut self, tag: u64) {
        let serial = self.session.serial;
        let img = self.image_mut(tag);
        let reads = if serial {
            img.missing_reads_within(SERIAL_READ)
        } else {
            img.missing_reads()
        };
        if !reads.is_empty() && !self.pending.contains_key(&(tag | 1 << 32)) {
            self.pending.insert(tag | 1 << 32, 1);
            self.pending.insert(tag, reads.len());
            for (a, n) in reads {
                self.session.read(tag, a, n);
            }
            return;
        }
        self.pending.remove(&(tag | 1 << 32));
        match tag {
            TAG_SETUP => {
                self.current = self.current_scene();
            }
            TAG_SCENE => {
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                let scene = self.scene.clone();
                self.compare_loaded(&scene);
                for p in 1..=4 {
                    self.load_tone(p);
                }
                if std::mem::take(&mut self.names_after_scene) {
                    self.load_names();
                }
                self.playlist_loaded();
            }
            t if (TAG_TONE + 1..=TAG_TONE + 4).contains(&t) => {
                self.compare_tone_loaded((t - TAG_TONE) as u8);
            }
            _ => {}
        }
    }

    fn load_everything(&mut self) {
        self.stream(TAG_SETUP);
        self.load_scene();
        self.stream(TAG_SYSTEM);
        if self.session.serial {
            // Reading 600 names one by one takes about half a minute: get
            // the scene's tones first (`finish_image` starts the names).
            self.names_after_scene = true;
        } else {
            self.load_names();
        }
    }

    pub fn load_scene(&mut self) {
        // Keep edits made to a playlist entry before they're replaced.
        self.playlist_capture(false);
        self.compare_clear();
        self.stream(TAG_SCENE);
        for t in &mut self.tones {
            t.invalidate();
        }
    }

    /// Read a part's temporary tone, if it is a ZEN-Core tone (the only
    /// kind whose insides are editable).
    ///
    /// Serial links (Bluetooth MIDI on Windows) take about 3 s per tone, so
    /// there the tone is only forgotten here and read when the Tone page
    /// shows it ([`Editor::want_tone`]); a scene change then waits for the
    /// scene alone.
    pub fn load_tone(&mut self, part: u8) {
        if part == 1 && self.part1_busy() {
            // A tone backup/restore has Part 1; it puts the tone back.
            return;
        }
        let tag = TAG_TONE + u64::from(part);
        if self.tone_editable(part) && !self.session.serial {
            self.stream(tag);
        } else {
            self.tones[usize::from(part - 1)].invalidate();
            self.pending.remove(&tag);
            self.session.cancel_reads(|t| t != tag);
        }
    }

    /// The Tone page shows `part`: read its tone if it isn't loaded or
    /// being read (serial links load tones only on demand).
    pub fn want_tone(&mut self, part: u8) {
        let tag = TAG_TONE + u64::from(part);
        if self.is_online()
            && !(part == 1 && self.part1_busy())
            && self.tone_editable(part)
            && !self.tones[usize::from(part - 1)].is_loaded()
            && !self.pending.get(&tag).is_some_and(|&n| n > 0)
        {
            self.stream(tag);
        }
    }

    pub fn load_names(&mut self) {
        self.loading_names = true;
        for bank in 0..12 {
            self.session.list_scenes(true, bank);
        }
        if self.preset_names.is_empty() {
            for bank in 0..12 {
                self.session.list_scenes(false, bank);
            }
        }
    }

    pub fn load_user_tones(&mut self) {
        // Asked already (callers may ask every frame until the names come).
        if self
            .tone_list_asked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        self.tone_list_asked = Some(Instant::now());
        if self.session.serial {
            // The unit sends all 512 names in one burst, which stops a
            // serial link from receiving; go by slot number instead.
            self.user_tones = Some(vec![String::new(); usize::from(USER_TONES)]);
            self.tone_names_unknown = true;
            return;
        }
        self.session.list_user_tones();
    }

    /// The instrument stopped answering on a serial link: let go of it so
    /// the app looks for it again.
    fn lost(&mut self) {
        log(format_args!("no answer: link lost"));
        self.disconnect();
        self.conn = Conn::Failed(
            tr("The Aerophone stopped answering over Bluetooth. Reconnecting… (if this keeps happening, switch it off and on, or connect it by USB)")
                .into(),
        );
    }

    /// Favorites and tags are kept per model.
    pub fn fav_model(&self) -> &'static str {
        self.device_name()
    }

    /// The favorite/tags mark on `item`, which holds `name` (user slots).
    pub fn mark(&self, item: Item, name: &str) -> Option<&Mark> {
        self.favorites.get(self.fav_model(), item, name)
    }

    pub fn toggle_favorite(&mut self, item: Item, name: &str) {
        let model = self.fav_model();
        if let Err(e) = self.favorites.toggle_star(model, item, name) {
            self.warn(e);
        }
    }

    /// Set `item`'s tags from comma-separated text.
    pub fn set_tags(&mut self, item: Item, name: &str, text: &str) {
        let model = self.fav_model();
        if let Err(e) = self.favorites.set_tags(model, item, name, text) {
            self.warn(e);
        }
    }

    /// A user scene slot now holds `name` (a mark on it goes if that's
    /// another scene; see `favorites`).
    fn set_user_name(&mut self, n: u16, name: String) {
        let model = self.device_name();
        self.favorites.slot_named(model, Item::UserScene(n), &name);
        self.user_names[usize::from(n)] = name;
    }

    // ---- reading values ----------------------------------------------------

    pub fn image(&self, t: Target) -> &Image {
        match t {
            Target::Scene => &self.scene,
            Target::Tone(p) => &self.tones[usize::from(p - 1)],
            Target::System => &self.system,
        }
    }

    fn image_of(&mut self, t: Target) -> &mut Image {
        match t {
            Target::Scene => &mut self.scene,
            Target::Tone(p) => &mut self.tones[usize::from(p - 1)],
            Target::System => &mut self.system,
        }
    }

    pub fn current_scene(&self) -> Option<SceneRef> {
        let b = self.setup.blocks.first()?;
        if !b.is_loaded() {
            return None;
        }
        Some(SceneRef::from_bank(b.raw(0)?, b.raw(1)?, b.raw(2)?))
    }

    pub fn scene_name(&self) -> String {
        self.scene.scene_name().unwrap_or_default()
    }

    /// (MSB, LSB, PC) of a part's tone.
    pub fn part_tone(&self, part: u8) -> Option<(u8, u8, u8)> {
        let b = self.scene.block(&format!("Perf_part_{part}"))?;
        b.is_loaded()
            .then(|| (b.raw(2).unwrap(), b.raw(3).unwrap(), b.raw(4).unwrap()))
    }

    pub fn tone_editable(&self, part: u8) -> bool {
        (1..=4).contains(&part) && matches!(self.part_tone(part), Some((71, _, _)))
    }

    /// A readable name for a part's tone.
    pub fn tone_label(&self, part: u8) -> String {
        let Some((msb, lsb, pc)) = self.part_tone(part) else {
            return "…".into();
        };
        if msb == 71 && (8..=11).contains(&lsb) {
            let idx = usize::from(lsb - 8) * 128 + usize::from(pc);
            if let Some(n) = self.user_tones.as_ref().and_then(|t| t.get(idx)) {
                if !n.is_empty() {
                    return n.clone();
                }
            }
            let t = &self.tones[usize::from(part - 1)];
            if let Some(n) = t.scene_name() {
                return n;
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

    pub fn value(&self, t: Target, block: &str, p: &Param) -> Option<i32> {
        self.image(t).block(block)?.value(p)
    }

    // ---- editing -----------------------------------------------------------

    fn record(&mut self, target: Target, addr: Addr, old: Vec<u8>, new: Vec<u8>, label: &str) {
        let now = Instant::now();
        self.redo.clear();
        if let Some(last) = self.undo.last_mut() {
            if last.target == target
                && last.addr == addr
                && last.new.len() == new.len()
                && now.duration_since(last.at) < UNDO_MERGE
            {
                last.new = new;
                last.at = now;
                return;
            }
        }
        self.undo.push(Edit {
            target,
            addr,
            old,
            new,
            label: label.to_string(),
            at: now,
            group: 0,
        });
        if self.undo.len() > 500 {
            self.undo.remove(0);
        }
    }

    /// A number for a group of edits that undo together.
    fn next_group(&mut self) -> u64 {
        self.edit_groups += 1;
        self.edit_groups
    }

    /// Add one edit of a group to the undo list (never merged).
    fn push_edit(
        &mut self,
        target: Target,
        addr: Addr,
        old: Vec<u8>,
        new: Vec<u8>,
        label: &str,
        group: u64,
    ) {
        self.redo.clear();
        self.undo.push(Edit {
            target,
            addr,
            old,
            new,
            label: label.to_string(),
            at: Instant::now(),
            group,
        });
        if self.undo.len() > 500 {
            self.undo.remove(0);
        }
    }

    /// While a tone backup/restore has Part 1, its tone can't be edited or
    /// changed (says so).
    fn part1_locked(&mut self, t: Target, block: &str) -> bool {
        let locked = self.part1_busy() && (t == Target::Tone(1) || block == "Perf_part_1");
        if locked {
            self.warn(tr(
                "Part 1 is in use by the tone backup/restore until it finishes.",
            ));
        }
        locked
    }

    /// Change a parameter: locally, on the instrument, and in the undo list.
    pub fn set(&mut self, t: Target, block: &str, p: &Param, value: i32) {
        if self.compare_refuses(Some(t)) || self.part1_locked(t, block) {
            return;
        }
        let img = self.image_of(t);
        let Some(i) = img.index(block) else { return };
        let start = p.off as usize;
        let old = img.blocks[i].data[start..start + p.len()].to_vec();
        let (addr, bytes) = img.set(i, p, value);
        if old == bytes {
            return;
        }
        self.session.write(addr, &bytes, true);
        if t != Target::System {
            self.dirty = true;
        }
        self.record(t, addr, old, bytes, p.label());
    }

    /// Write raw bytes into a block (names, tone selection).
    pub fn set_bytes(&mut self, t: Target, block: &str, off: u32, bytes: &[u8], label: &str) {
        if self.compare_refuses(Some(t)) || self.part1_locked(t, block) {
            return;
        }
        let img = self.image_of(t);
        let Some(i) = img.index(block) else { return };
        let o = off as usize;
        let old = img.blocks[i].data[o..o + bytes.len()].to_vec();
        if old == bytes {
            return;
        }
        let addr = img.set_bytes(i, off, bytes);
        self.session.write(addr, bytes, true);
        self.dirty = true;
        self.record(t, addr, old, bytes.to_vec(), label);
    }

    pub fn rename_scene(&mut self, name: &str) {
        self.set_bytes(
            Target::Scene,
            "Perf_common",
            0,
            &name_bytes(name),
            tr("Scene name"),
        );
    }

    pub fn rename_tone(&mut self, part: u8, name: &str) {
        self.set_bytes(
            Target::Tone(part),
            "PCMEX_common",
            0,
            &name_bytes(name),
            tr("Tone name"),
        );
    }

    /// Point a part at another tone.
    pub fn choose_tone(&mut self, part: u8, msb: u8, lsb: u8, pc: u8) {
        if self.compare_refuses(None) {
            return;
        }
        self.set_bytes(
            Target::Scene,
            &format!("Perf_part_{part}"),
            2,
            &[msb, lsb, pc],
            tr("Tone"),
        );
        if (1..=4).contains(&part) {
            self.tone_reload[usize::from(part - 1)] = Some(Instant::now() + SETTLE);
        }
    }

    fn apply_edit(&mut self, e: &Edit, bytes: &[u8]) {
        let img = self.image_of(e.target);
        img.apply(e.addr, bytes);
        self.session.write(e.addr, bytes, true);
    }

    pub fn undo(&mut self) {
        if !self.undo.is_empty() && self.compare_refuses(None) {
            return;
        }
        while let Some(e) = self.undo.pop() {
            let old = e.old.clone();
            self.apply_edit(&e, &old);
            self.tell(tr!("Undid {what}", what = e.label));
            let group = e.group;
            self.redo.push(e);
            if group == 0 || self.undo.last().is_none_or(|l| l.group != group) {
                break;
            }
        }
    }

    pub fn redo(&mut self) {
        if !self.redo.is_empty() && self.compare_refuses(None) {
            return;
        }
        while let Some(e) = self.redo.pop() {
            let new = e.new.clone();
            self.apply_edit(&e, &new);
            self.tell(tr!("Redid {what}", what = e.label));
            let group = e.group;
            self.undo.push(e);
            if group == 0 || self.redo.last().is_none_or(|l| l.group != group) {
                break;
            }
        }
    }

    // ---- scenes ------------------------------------------------------------

    pub fn select_scene(&mut self, msb: u8, lsb: u8, pc: u8) {
        if self.part1_busy() || self.restore.is_some() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        self.compare_clear();
        self.session.select_scene(msb, lsb, pc);
        // Reflect it locally; the reload follows from the Setup change.
        let before = self.current_scene();
        self.setup.apply(Area::Setup.base(), &[msb, lsb, pc]);
        if self.current_scene() != before {
            self.current = self.current_scene();
            self.scene_reload = Some(Instant::now() + SETTLE);
        }
    }

    pub fn select_user(&mut self, n: u16) {
        self.select_scene(85, (n / 50) as u8, (n % 50) as u8);
    }

    /// Step through the current list (user or preset) by `dir`.
    pub fn step_scene(&mut self, dir: i32) {
        match self.current_scene() {
            Some(SceneRef::User(n)) => {
                let n = (i32::from(n) - 1 + dir).rem_euclid(600) as u16;
                self.select_user(n);
            }
            Some(SceneRef::Preset { category, program }) => {
                let lsb = category + 63;
                let i = self
                    .preset_names
                    .iter()
                    .position(|s| s.lsb == lsb && s.pc == program - 1);
                if let Some(i) = i {
                    let len = self.preset_names.len() as i32;
                    let s = &self.preset_names[(i as i32 + dir).rem_euclid(len) as usize];
                    let (m, l, p) = (s.msb, s.lsb, s.pc);
                    self.select_scene(m, l, p);
                }
            }
            _ => {}
        }
    }

    /// Store the Temporary Scene (with `name`) into user scene `n` (0..600).
    pub fn save_scene(&mut self, n: u16, name: &str) {
        if self.compare_refuses(None) {
            return;
        }
        if name != self.scene_name() {
            self.rename_scene(name);
        }
        self.session.write_scene(n);
        self.forget_peeks();
        self.compare_saved();
        let model = self.device_name();
        let item = Item::UserScene(n);
        if self.current_scene() == Some(SceneRef::User(n + 1)) {
            // Saved over itself (maybe renamed): its mark stays.
            let old = self.user_names[usize::from(n)].clone();
            self.favorites.renamed(model, item, &old, name);
        }
        self.set_user_name(n, name.trim_end().to_string());
        self.dirty = false;
        self.tell(tr!(
            "Saved \"{name}\" to user scene {num} ({slot})",
            name = name.trim_end(),
            num = format!("{:03}", n + 1),
            slot = format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1)
        ));
        // Re-read the setup to see where the unit now is.
        self.scene_reload = None;
        self.stream(TAG_SETUP);
    }

    /// Store part `part`'s tone into user tone `idx` (0..512) and point the part at it.
    pub fn save_tone(&mut self, part: u8, idx: u16, name: &str) {
        if self.compare_refuses(None) {
            return;
        }
        if self.part1_busy() {
            return self.warn(tr("Wait for the tone backup or restore to finish first."));
        }
        let model = self.device_name();
        let item = Item::UserTone(idx);
        if self.part_tone(part) == Some((71, 8 + (idx / 128) as u8, (idx % 128) as u8)) {
            // Saved over itself (maybe renamed): its mark stays.
            let old = self.tone_label(part);
            self.favorites.renamed(model, item, &old, name);
        }
        self.favorites.slot_named(model, item, name);
        self.rename_tone(part, name);
        self.session.write_tone(part, idx);
        if let Some(t) = &mut self.user_tones {
            t[usize::from(idx)] = name.trim_end().to_string();
        }
        let (lsb, pc) = (8 + (idx / 128) as u8, (idx % 128) as u8);
        self.scene.apply(
            Addr(
                self.scene
                    .block(&format!("Perf_part_{part}"))
                    .unwrap()
                    .addr
                    .0
                    + 2,
            ),
            &[71, lsb, pc],
        );
        self.tell(tr!(
            "Saved tone \"{name}\" to user tone {n}",
            name = name.trim_end(),
            n = idx + 1
        ));
    }

    /// Save part `part`'s tone as a ZEN-Core `.svz` file (ZENOLOGY and
    /// other ZEN-Core instruments open it; see `aerophone_core::svz`).
    pub fn export_tone_svz(&mut self, part: u8, path: &Path) {
        let tone = &self.tones[usize::from(part - 1)];
        if !tone.is_loaded() {
            return self.warn(tr("The tone hasn't finished loading."));
        }
        match std::fs::write(path, svz::write(tone)) {
            Ok(()) => self.tell(tr!("Exported the tone to {path}", path = path.display())),
            Err(e) => self.warn(tr!("Couldn't write {path}: {e}", path = path.display(), e)),
        }
    }

    /// Load the tone in a `.svz` file onto part `part` (its Temporary Tone;
    /// Save Tone stores it). Settings the file has no place for keep their
    /// values.
    pub fn import_tone_svz(&mut self, part: u8, path: &Path) {
        if self.compare_refuses(None) {
            return;
        }
        if part == 1 && self.part1_busy() {
            return self.warn(tr("Wait for the tone backup or restore to finish first."));
        }
        let p = usize::from(part - 1);
        if !self.tone_editable(part) {
            return self.warn(tr!(
                "Part {part} plays a tone that can't be edited. Choose a ZEN-Core tone for it first.",
                part
            ));
        }
        if !self.tones[p].is_loaded() {
            return self.warn(tr("The tone hasn't finished loading."));
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return self.warn(tr!("Couldn't read {path}: {e}", path = path.display(), e)),
        };
        let mut img = self.tones[p].clone();
        let (name, count) = match svz::read_into(&mut img, &bytes) {
            Ok(r) => r,
            Err(e) => {
                return self.warn(tr!("Couldn't import {path}: {e}", path = path.display(), e))
            }
        };
        for (new, old) in img.blocks.iter().zip(&self.tones[p].blocks) {
            if new.data != old.data {
                self.session.write(new.addr, &new.data, false);
            }
        }
        self.tones[p] = img;
        let target = Target::Tone(part);
        self.undo.retain(|e| e.target != target);
        self.redo.retain(|e| e.target != target);
        self.tell(if count > 1 {
            tr!(
                "Loaded \"{name}\" onto part {part} (the file holds {count} tones; this is the first). Save Tone… keeps it.",
                name,
                part,
                count
            )
        } else {
            tr!(
                "Loaded \"{name}\" onto part {part}. Save Tone… keeps it.",
                name,
                part
            )
        });
    }

    pub fn export_scene(&mut self, path: &Path) {
        if !self.scene.is_loaded() {
            return self.warn(tr("The scene hasn't finished loading."));
        }
        match std::fs::write(path, syx::scene_to_syx(&self.scene, self.session.device)) {
            Ok(()) => self.tell(tr!("Exported to {path}", path = path.display())),
            Err(e) => self.warn(tr!("Couldn't write {path}: {e}", path = path.display(), e)),
        }
    }

    /// Load a `.syx` scene into the Temporary Scene (not stored until saved).
    pub fn import_scene(&mut self, path: &Path) {
        if self.compare_refuses(None) {
            return;
        }
        if self.part1_busy() || self.restore.is_some() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return self.warn(tr!("Couldn't read {path}: {e}", path = path.display(), e)),
        };
        let Some(img) = syx::scene_from_syx(&bytes) else {
            return self.warn(tr("That file has no Aerophone scene in it."));
        };
        for b in img.blocks.iter().filter(|b| b.is_loaded()) {
            self.scene.apply(b.addr, &b.data);
            self.session.write(b.addr, &b.data, false);
        }
        self.dirty = true;
        self.undo.clear();
        self.redo.clear();
        for t in &mut self.tone_reload {
            *t = Some(Instant::now() + SETTLE);
        }
        self.tell(tr!(
            "Loaded \"{name}\" — save it to a user scene to keep it",
            name = img.scene_name().unwrap_or_default()
        ));
    }

    // ---- restore -----------------------------------------------------------

    /// Write `items` (target user scene 0..600, scene) to the AE-30, checking
    /// each by reading it back. Uses the Temporary Scene as a staging area,
    /// so unsaved edits there are lost.
    pub fn start_restore(&mut self, items: Vec<(u16, Image)>) {
        self.start_restore_with(RestoreWhat {
            scenes: items,
            ..RestoreWhat::default()
        });
    }

    /// Restore System settings, then user tones, then scenes (which may
    /// play those tones), each checked by reading it back.
    pub fn start_restore_with(&mut self, what: RestoreWhat) {
        if what.scenes.is_empty() && what.tones.is_empty() && what.system.is_none() {
            return self.warn(tr("Nothing to restore."));
        }
        if self.library_busy() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        let return_to = self
            .setup
            .blocks
            .first()
            .filter(|b| b.is_loaded())
            .map(|b| (b.data[0], b.data[1], b.data[2]));
        self.scene_reload = None;
        self.tone_reload = [None; 4];
        self.compare_clear();
        self.forget_peeks();
        self.restore = Some(Restore {
            items: what.scenes,
            next: 0,
            verify: None,
            retried: false,
            patched: false,
            patched_bytes: 0,
            corrected: 0,
            failed: Vec::new(),
            started: Instant::now(),
            return_to,
            phase: Phase::System,
            system: what.system,
            from: what.from,
            tone_count: what.tones.len(),
            tones: what.tones,
            system_done: None,
            tones_done: None,
            scenes_started: false,
            cancelled: false,
            organize: None,
        });
        self.restore_continue();
    }

    /// Start the next part of the restore: System, tones, scenes.
    fn restore_continue(&mut self) {
        let Some(r) = &mut self.restore else { return };
        if r.phase == Phase::System {
            if let Some(img) = r.system.take() {
                let from = r.from;
                return self.start_system_restore(&img, from);
            }
            r.phase = Phase::Tones;
        }
        if r.phase == Phase::Tones {
            if !r.tones.is_empty() {
                let tones = std::mem::take(&mut r.tones);
                return self.start_tone_restore(tones);
            }
            r.phase = Phase::Scenes;
        }
        self.restore_next();
    }

    fn restore_system_done(&mut self, job: SystemJob) {
        let Some(r) = &mut self.restore else { return };
        r.system_done = Some(job);
        r.phase = Phase::Tones;
        if r.cancelled {
            return self.finish_restore();
        }
        self.restore_continue();
    }

    fn restore_tones_done(&mut self, job: ToneJob) {
        let Some(r) = &mut self.restore else { return };
        let cancelled = r.cancelled || job.cancelled;
        r.tones_done = Some(job);
        r.phase = Phase::Scenes;
        if cancelled {
            r.cancelled = true;
            return self.finish_restore();
        }
        self.restore_continue();
    }

    /// (items finished, items in all): System counts as one, then tones, scenes.
    pub fn restore_progress(&self) -> Option<(usize, usize)> {
        let r = self.restore.as_ref()?;
        let sys_total =
            usize::from(r.system.is_some() || r.system_done.is_some() || self.sys_job.is_some());
        let sys_done = usize::from(r.system_done.is_some());
        let tones_done = match (&r.tones_done, &self.tone_job) {
            (Some(j), _) => j.next,
            (None, Some(j)) if j.mode == library::Mode::Restore => j.next,
            _ => 0,
        };
        Some((
            sys_done + tones_done + r.next,
            sys_total + r.tone_count + r.items.len(),
        ))
    }

    pub fn restore_eta(&self) -> Option<Duration> {
        let r = self.restore.as_ref()?;
        eta(r.started, self.restore_progress()?, 2)
    }

    pub fn cancel_restore(&mut self) {
        let Some(r) = &mut self.restore else { return };
        r.cancelled = true;
        if self.part1_busy() {
            // Finishes once Part 1 is put back.
            return self.cancel_tones();
        }
        self.session
            .cancel_reads(|t| t != TAG_RESTORE && t != TAG_LIB);
        self.session.abort(TAG_RESTORE);
        self.session.abort(TAG_LIB);
        self.pending.remove(&TAG_RESTORE);
        self.pending.remove(&TAG_LIB);
        self.sys_job = None;
        self.finish_restore();
    }

    fn restore_next(&mut self) {
        let Some(r) = &mut self.restore else { return };
        let Some((slot, img)) = r.items.get(r.next) else {
            return self.finish_restore();
        };
        r.scenes_started = true;
        let slot = *slot;
        // 1. Stage the scene in the Temporary Scene.
        let staged = img.retarget(Area::TempScene);
        for b in staged.blocks.iter().filter(|b| b.is_loaded()) {
            self.session.write(b.addr, &b.data, false);
        }
        // 2. Store it.
        self.session.write_scene(slot);
        // 3. Read the slot back (sent after the writes; the unit answers in order).
        let verify = Image::new(Area::UserScene(slot));
        let reads = verify.missing_reads();
        r.verify = Some(verify);
        r.retried = false;
        r.patched = false;
        self.session.read_blocks(TAG_RESTORE, reads);
        self.pending.insert(TAG_RESTORE, 1);
    }

    fn restore_check(&mut self) {
        let Some(r) = &mut self.restore else { return };
        let (slot, written) = &r.items[r.next];
        let slot = *slot;
        let v = r.verify.as_ref().unwrap();
        if !v.is_loaded() && !r.retried {
            r.retried = true;
            let reads = v.missing_reads();
            self.session.read_blocks(TAG_RESTORE, reads);
            self.pending.insert(TAG_RESTORE, 1);
            return;
        }
        if let Some(diff) = first_difference(written, v) {
            if !r.patched && v.is_loaded() {
                // The AE-30's store command changes a few values (Mono/Poly
                // "Tone" becomes "Poly" in parts 3-5). Write the differing
                // bytes straight into the stored scene (Roland's map allows
                // DT1 to user scenes; tested to survive power-off), then
                // check again.
                let patches: Vec<(Addr, u8)> = differences(written, v)
                    .into_iter()
                    .map(|(k, i)| {
                        (
                            Addr(v.blocks[k].addr.0 + i as u32),
                            written.blocks[k].data[i],
                        )
                    })
                    .collect();
                r.patched = true;
                r.patched_bytes += patches.len();
                for (a, b) in patches {
                    self.session.write(a, &[b], false);
                }
                let again = Image::new(Area::UserScene(slot));
                let reads = again.missing_reads();
                r.verify = Some(again);
                self.session.read_blocks(TAG_RESTORE, reads);
                self.pending.insert(TAG_RESTORE, 1);
                return;
            }
            r.failed.push((slot, diff));
        }
        r.corrected += corrected_by_unit(written, r.verify.as_ref().unwrap());
        if let Some(name) = written.scene_name() {
            self.user_names[usize::from(slot)] = name;
        }
        r.next += 1;
        r.verify = None;
        self.restore_next();
    }

    fn finish_restore(&mut self) {
        let Some(mut r) = self.restore.take() else {
            return;
        };
        if let Some(o) = r.organize.take() {
            self.organize_done(&r, &o);
            return self.restore_return(&r);
        }
        let secs = r.started.elapsed().as_secs();
        let dev = self.device_name();
        // What was written.
        let mut parts = Vec::new();
        let mut problems = Vec::new();
        let mut notes = Vec::new();
        if let Some(s) = &r.system_done {
            parts.push(tr("System settings").to_string());
            if let Some(why) = &s.failed {
                problems.push(tr!(
                    "System settings didn't read back the same ({why})",
                    why
                ));
            }
            if s.corrected > 0 {
                notes.push(tr!(
                    "{n} System values were set by the {dev} itself",
                    n = s.corrected,
                    dev
                ));
            }
            notes.extend(s.note.clone());
        }
        if let Some(t) = &r.tones_done {
            if let Some(why) = &t.not_started {
                problems.push(tr!("no tones were written: {why}", why));
            } else if t.next > 0 {
                parts.push(trn(t.next, "{n} tone", "{n} tones"));
            }
            if let Some((slot, why)) = t.failed.first() {
                problems.push(tr!(
                    "{tones} didn't read back the same (first: user tone {n}, {why})",
                    tones = trn(t.failed.len(), "{n} tone", "{n} tones"),
                    n = slot + 1,
                    why
                ));
            }
            if t.corrected > 0 {
                notes.push(tr!(
                    "{n} tone values were set by the {dev} itself",
                    n = t.corrected,
                    dev
                ));
            }
        }
        if r.next > 0 || r.tone_count + usize::from(r.system_done.is_some()) == 0 {
            parts.push(trn(r.next, "{n} scene", "{n} scenes"));
        }
        if let Some((slot, why)) = r.failed.first() {
            problems.push(tr!(
                "{scenes} didn't read back the same (first: {num}, {why})",
                scenes = trn(r.failed.len(), "{n} scene", "{n} scenes"),
                num = format!("{:03}", slot + 1),
                why
            ));
        }
        if r.patched_bytes > 0 {
            notes.push(tr!(
                "{n} values the {dev} changed on saving were put back",
                n = r.patched_bytes,
                dev
            ));
        }
        if r.corrected > 0 {
            notes.push(tr!(
                "{n} settings of unused effects or out-of-range values were set by the {dev} itself",
                n = r.corrected,
                dev
            ));
        }
        let what = join_and(&parts);
        let time = format!("{}:{:02}", secs / 60, secs % 60);
        if r.cancelled {
            self.warn(if what.is_empty() {
                tr("Restore stopped before anything was restored").to_string()
            } else {
                tr!("Restore stopped after {what}", what)
            });
        } else if problems.is_empty() && notes.is_empty() {
            self.tell(tr!("Restored and checked {what} in {time}", what, time));
        } else if problems.is_empty() {
            self.tell(tr!(
                "Restored and checked {what} in {time} ({notes})",
                what,
                time,
                notes = notes.join("; ")
            ));
        } else {
            self.warn(tr!(
                "Restored {what}; {problems}",
                what,
                problems = problems.join("; ")
            ));
        }
        self.restore_return(&r);
    }

    /// After writing scenes: back to the scene the unit was on (this also
    /// reloads the editor).
    fn restore_return(&mut self, r: &Restore) {
        if r.scenes_started {
            match r.return_to {
                Some((m, l, p)) => {
                    self.session.select_scene(m, l, p);
                    self.scene_reload = Some(Instant::now() + SETTLE);
                }
                None => self.load_scene(),
            }
            self.dirty = false;
        }
    }

    // ---- backup ------------------------------------------------------------

    /// Back up user scenes `want` (0-based) to `path`.
    pub fn start_backup(&mut self, path: std::path::PathBuf, want: Vec<u16>) {
        self.start_backup_with(
            path,
            BackupWhat {
                scenes: want,
                ..BackupWhat::default()
            },
        );
    }

    /// Back up System settings, user tones and user scenes (as chosen) to
    /// one `.syx` file.
    pub fn start_backup_with(&mut self, path: std::path::PathBuf, mut what: BackupWhat) {
        if what.zenology {
            what.scenes.clear();
            what.system = false;
            what.tones = true;
            if let Some(t) = &mut what.tone_slots {
                t.truncate(svz::BANK_TONES);
            }
        }
        if what.tone_slots.as_ref().is_some_and(Vec::is_empty) {
            what.tones = false;
        }
        if what.scenes.is_empty() && !what.tones && !what.system {
            return self.warn(tr("Nothing to back up."));
        }
        if self.library_busy() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        self.backup = Some(Backup {
            path,
            want: what.scenes,
            tones: what.tones,
            system: what.system,
            tone_slots: what.tone_slots,
            zenology: what.zenology,
            phase: Phase::System,
            tone_images: Vec::new(),
            tone_failed: Vec::new(),
            tone_note: None,
            system_image: None,
            cancelled: false,
            images: vec![None; 600],
            start: None,
            block_mode: false,
            gave_up: Vec::new(),
            started: Instant::now(),
            organize: None,
        });
        self.backup_continue();
    }

    /// Start the next part of the backup: System, tones, scenes.
    fn backup_continue(&mut self) {
        let Some(b) = &mut self.backup else { return };
        if b.phase == Phase::System {
            if b.system {
                return self.start_system_backup();
            }
            b.phase = Phase::Tones;
        }
        if b.phase == Phase::Tones {
            if b.tones {
                let slots = b.tone_slots.clone();
                return self.start_tone_backup(slots);
            }
            b.phase = Phase::Scenes;
        }
        if b.want.is_empty() {
            return self.finish_backup();
        }
        self.backup_next();
    }

    fn backup_system_done(&mut self, job: SystemJob) {
        let Some(b) = &mut self.backup else { return };
        if job.image.blocks.iter().any(|b| b.is_loaded()) {
            b.system_image = Some(job.image);
        }
        b.phase = Phase::Tones;
        self.backup_continue();
    }

    fn backup_tones_done(&mut self, job: ToneJob) {
        let Some(b) = &mut self.backup else { return };
        if job.cancelled || b.cancelled {
            let msg = if b.zenology {
                tr("Export cancelled")
            } else {
                tr("Backup cancelled")
            };
            self.backup = None;
            return self.tell(msg);
        }
        b.tone_images = job.got;
        b.tone_failed = job.failed;
        b.tone_note = job.not_started;
        b.phase = Phase::Scenes;
        self.backup_continue();
    }

    /// The user scenes that have names other than INIT SCENE.
    pub fn named_scenes(&self) -> Vec<u16> {
        (0..600u16)
            .filter(|&n| {
                let name = &self.user_names[usize::from(n)];
                !name.is_empty() && name != "INIT SCENE"
            })
            .collect()
    }

    /// How many user tones a backup reads: the named ones, or all 512 when
    /// names can't be read on this link (None until the names are in).
    pub fn tones_to_back_up(&self) -> Option<usize> {
        let names = self.user_tones.as_ref()?;
        if self.tone_names_unknown {
            return Some(usize::from(USER_TONES));
        }
        Some(
            names
                .iter()
                .filter(|n| !n.trim().is_empty() && n.trim() != "INIT TONE")
                .count(),
        )
    }

    /// (items finished, items in all): System counts as one, then tones, scenes.
    pub fn backup_progress(&self) -> Option<(usize, usize)> {
        let b = self.backup.as_ref()?;
        let (sd, st) = b.progress();
        let sys = (
            usize::from(b.system && b.phase > Phase::System),
            usize::from(b.system),
        );
        let tones = match b.phase {
            _ if !b.tones => (0, 0),
            Phase::System => (0, self.tones_to_back_up().unwrap_or(0)),
            Phase::Tones => match &self.tone_job {
                Some(j) if j.progress().1 > 0 => j.progress(),
                _ => (0, self.tones_to_back_up().unwrap_or(0)),
            },
            Phase::Scenes => {
                let n = b.tone_images.len() + b.tone_failed.len();
                (n, n)
            }
        };
        let scenes = if b.phase == Phase::Scenes {
            (sd, st)
        } else {
            (0, st)
        };
        Some((sys.0 + tones.0 + scenes.0, sys.1 + tones.1 + scenes.1))
    }

    pub fn backup_eta(&self) -> Option<Duration> {
        let b = self.backup.as_ref()?;
        eta(b.started, self.backup_progress()?, 3)
    }

    pub fn cancel_backup(&mut self) {
        let Some(b) = &mut self.backup else { return };
        b.cancelled = true;
        let organizing = b.organize.is_some();
        if self.part1_busy() {
            // Finishes once Part 1 is put back.
            return self.cancel_tones();
        }
        self.backup = None;
        self.sys_job = None;
        self.session
            .cancel_reads(|t| t != TAG_BACKUP && t != TAG_LIB);
        self.session.abort(TAG_BACKUP);
        self.session.abort(TAG_LIB);
        self.pending.remove(&TAG_BACKUP);
        self.pending.remove(&TAG_LIB);
        self.tell(if organizing {
            tr("Nothing was changed.")
        } else {
            tr("Backup cancelled")
        });
    }

    /// Read the next scene still missing, block by block (requests sent
    /// back to back); a scene that stays incomplete after a second try is
    /// skipped and reported.
    fn backup_next(&mut self) {
        let Some(b) = &mut self.backup else { return };
        if b.phase != Phase::Scenes {
            return;
        }
        let Some(n) = b.next_missing() else {
            return self.finish_backup();
        };
        if b.start == Some(n) {
            if b.block_mode {
                b.gave_up.push(n);
                b.block_mode = false;
                return self.backup_next();
            }
            b.block_mode = true; // second try: only what's missing
        } else {
            b.start = Some(n);
            b.block_mode = false;
        }
        let img = b.images[usize::from(n)].get_or_insert_with(|| Image::new(Area::UserScene(n)));
        let reads = img.missing_reads();
        self.session.read_blocks(TAG_BACKUP, reads);
        self.pending.insert(TAG_BACKUP, 1);
    }

    /// Called every tick: finish as soon as every wanted scene is in.
    fn check_backup(&mut self) {
        if self
            .backup
            .as_ref()
            .is_some_and(|b| b.phase == Phase::Scenes && b.next_missing().is_none())
        {
            self.session.abort(TAG_BACKUP);
            self.pending.remove(&TAG_BACKUP);
            self.finish_backup();
        }
    }

    fn finish_backup(&mut self) {
        let Some(mut b) = self.backup.take() else {
            return;
        };
        if let Some(o) = b.organize.take() {
            return self.organize_read(b, o);
        }
        if b.zenology {
            return self.finish_zenology(b);
        }
        let mut scenes = Vec::new();
        for &n in &b.want {
            if let Some(img) = &b.images[usize::from(n)] {
                if let Some(name) = img.scene_name() {
                    self.set_user_name(n, name);
                }
                scenes.push(img.clone());
            }
        }
        let id = match &self.conn {
            Conn::Online(id) => Some(id.clone()),
            _ => None,
        };
        let bytes = syx::backup_file(
            id.as_ref(),
            b.system_image.as_ref(),
            &b.tone_images,
            &scenes,
            self.session.device,
        );
        let secs = b.started.elapsed().as_secs();
        let mut parts = Vec::new();
        if b.system_image.is_some() {
            parts.push(tr("System settings").to_string());
        }
        if b.tones {
            parts.push(trn(b.tone_images.len(), "{n} user tone", "{n} user tones"));
        }
        if !b.want.is_empty() {
            parts.push(trn(scenes.len(), "{n} user scene", "{n} user scenes"));
        }
        let mut problems = Vec::new();
        if b.system && b.system_image.is_none() {
            problems.push(tr("the System settings couldn't be read").to_string());
        }
        if let Some(why) = &b.tone_note {
            problems.push(tr!("no tones were read: {why}", why));
        }
        if let Some((slot, why)) = b.tone_failed.first() {
            problems.push(tr!(
                "{tones} couldn't be read (first: user tone {n}, {why})",
                tones = trn(b.tone_failed.len(), "{n} tone", "{n} tones"),
                n = slot + 1,
                why
            ));
        }
        if let Some(n) = b.gave_up.first() {
            problems.push(tr!(
                "{scenes} couldn't be read completely (first: {num})",
                scenes = trn(b.gave_up.len(), "{n} scene", "{n} scenes"),
                num = format!("{:03}", n + 1)
            ));
        }
        match std::fs::write(&b.path, bytes) {
            Ok(()) if problems.is_empty() => self.tell(tr!(
                "Backed up {what} to {path} in {time}",
                what = join_and(&parts),
                path = b.path.display(),
                time = format!("{}:{:02}", secs / 60, secs % 60)
            )),
            Ok(()) => self.warn(tr!(
                "Backed up to {path}, but {problems}",
                path = b.path.display(),
                problems = problems.join("; ")
            )),
            Err(e) => self.warn(tr!(
                "Couldn't write {path}: {e}",
                path = b.path.display(),
                e
            )),
        }
    }

    /// A tone backup for ZENOLOGY: write the tones read as a `.bin` bank.
    fn finish_zenology(&mut self, b: Backup) {
        if let Some(why) = &b.tone_note {
            return self.warn(tr!("No tones were exported: {why}", why));
        }
        if b.tone_images.is_empty() {
            return self.warn(tr("No tones were exported: none could be read."));
        }
        let tones: Vec<&Image> = b.tone_images.iter().map(|(_, t)| t).collect();
        let n = tones.len();
        let tones_n = trn(n, "{n} user tone", "{n} user tones");
        let msg = match b.tone_failed.first() {
            None => tr!(
                "Exported {tones} for ZENOLOGY to {path}",
                tones = tones_n,
                path = b.path.display()
            ),
            Some((slot, why)) => tr!(
                "Exported {tones} for ZENOLOGY to {path}, but {failed} couldn't be read (first: user tone {n}, {why})",
                tones = tones_n,
                path = b.path.display(),
                failed = trn(b.tone_failed.len(), "{n} tone", "{n} tones"),
                n = slot + 1,
                why
            ),
        };
        let ok = b.tone_failed.is_empty();
        if self.write_file(&b.path, &svz::write_bank(&tones), msg.clone()) && !ok {
            self.warn(msg);
        }
    }

    /// Write user tones from a backup file (slot, tone) as a ZENOLOGY
    /// `.bin` bank, without the instrument. At most [`svz::BANK_TONES`].
    pub fn export_zenology(&mut self, path: &Path, tones: &[(u16, Image)]) {
        let tones: Vec<&Image> = tones
            .iter()
            .map(|(_, t)| t)
            .filter(|t| t.is_loaded())
            .take(svz::BANK_TONES)
            .collect();
        if tones.is_empty() {
            return self.warn(tr("There are no complete tones to export."));
        }
        let msg = tr!(
            "Exported {tones} for ZENOLOGY to {path}",
            tones = trn(tones.len(), "{n} user tone", "{n} user tones"),
            path = path.display()
        );
        self.write_file(path, &svz::write_bank(&tones), msg);
    }

    /// Write an exported file and say `done`, or why it failed. Returns
    /// whether it was written.
    pub(crate) fn write_file(&mut self, path: &Path, bytes: &[u8], done: String) -> bool {
        match std::fs::write(path, bytes) {
            Ok(()) => {
                self.tell(done);
                true
            }
            Err(e) => {
                self.warn(tr!("Couldn't write {path}: {e}", path = path.display(), e));
                false
            }
        }
    }
}

/// Estimated time left once `min` items are done.
fn eta(started: Instant, (done, total): (usize, usize), min: usize) -> Option<Duration> {
    (done >= min && total >= done).then(|| {
        started
            .elapsed()
            .mul_f64((total - done) as f64 / done as f64)
    })
}

/// "a", "a and b", "a, b and c" (in the interface's language).
fn join_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [a] => a.clone(),
        [first, rest @ .., last] => {
            let list = rest
                .iter()
                .fold(first.clone(), |a, b| tr!("{a}, {b}", a, b));
            tr!("{a} and {b}", a = list, b = last)
        }
    }
}

// ---- preset name cache (presets never change, and listing them is slow) ----

fn cache_path() -> Option<std::path::PathBuf> {
    let dirs = crate::paths::dirs()?;
    Some(dirs.cache_dir().join("preset-scenes.txt"))
}

/// Labels of settings for the Thumb Pad and Motion controller (AE-30 only).
fn ae30_only(label: &str) -> bool {
    let l = label.to_lowercase();
    l.contains("motion") || l.contains("thumb") || l.ends_with("select pad")
}

/// Whether the port `label` needs [`Session::serial`]: Bluetooth MIDI on
/// Windows stops receiving altogether when replies arrive quickly (verified
/// with an AE-20, 2026-11-28; port "AE-20 (Bluetooth MIDI IN)").
/// `AE30_SERIAL=1|0` forces it on or off.
pub fn serial_link(label: &str) -> bool {
    match std::env::var("AE30_SERIAL").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => cfg!(windows) && label.contains("Bluetooth"),
    }
}

/// Song names for the demo setlist's entries.
const DEMO_SONGS: [&str; 5] = [
    "Opening Number",
    "Blue in the Evening",
    "Uptown Shuffle",
    "Slow Waltz",
    "Last Call",
];

/// Developer aid: `AE30_LOG=1` prints connection steps with the seconds
/// since start to stderr.
pub fn log(args: std::fmt::Arguments) {
    use std::sync::OnceLock;
    static ON: OnceLock<Option<Instant>> = OnceLock::new();
    if let Some(t0) = ON.get_or_init(|| std::env::var_os("AE30_LOG").map(|_| Instant::now())) {
        eprintln!("[ae30 {:7.2}] {args}", t0.elapsed().as_secs_f32());
    }
}

fn load_preset_cache() -> Vec<SceneName> {
    let Some(text) = cache_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| {
            let mut it = l.splitn(4, '\t');
            Some(SceneName {
                msb: it.next()?.parse().ok()?,
                lsb: it.next()?.parse().ok()?,
                pc: it.next()?.parse().ok()?,
                name: it.next()?.to_string(),
            })
        })
        .collect()
}

fn save_preset_cache(list: &[SceneName]) {
    let Some(p) = cache_path() else { return };
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let text: String = list
        .iter()
        .map(|s| format!("{}\t{}\t{}\t{}\n", s.msb, s.lsb, s.pc, s.name))
        .collect();
    let _ = std::fs::write(p, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(area: Area, v: u8) -> Image {
        let mut img = Image::new(area);
        for (a, n) in img.missing_reads() {
            img.apply(a, &vec![v; n as usize]);
        }
        img
    }

    #[test]
    fn restore_plan_places_scenes() {
        let file = vec![
            (Area::UserScene(7), filled(Area::UserScene(7), 64)),
            (Area::UserScene(9), filled(Area::UserScene(9), 64)),
        ];
        let own: Vec<u16> = restore_plan(file.clone(), None)
            .unwrap()
            .iter()
            .map(|x| x.0)
            .collect();
        assert_eq!(own, [7, 9]);
        let moved: Vec<u16> = restore_plan(file, Some(100))
            .unwrap()
            .iter()
            .map(|x| x.0)
            .collect();
        assert_eq!(moved, [100, 101]);
        let single = vec![(Area::TempScene, filled(Area::TempScene, 64))];
        assert!(restore_plan(single.clone(), None).is_err());
        assert!(restore_plan(single, Some(599)).is_ok());
        let two = vec![
            (Area::TempScene, filled(Area::TempScene, 64)),
            (Area::TempScene, filled(Area::TempScene, 64)),
        ];
        assert!(restore_plan(two, Some(599)).is_err(), "runs past U12-50");
    }

    #[test]
    fn checking_ignores_what_the_unit_sets_itself() {
        let mut written = filled(Area::UserScene(0), 64);
        let i = written.index("Perf_mfx_1").unwrap();
        written.blocks[i].data[0] = 0; // MFX type Thru
        let mut read = written.clone();
        // Unused effect parameters rewritten by the unit: not a difference.
        read.blocks[i].data[0x16] = 0x0F;
        assert!(differences(&written, &read).is_empty());
        assert_eq!(corrected_by_unit(&written, &read), 1);
        // A real change elsewhere is.
        let p = read.index("Perf_part_3").unwrap();
        read.blocks[p].data[0x24] = 1;
        written.blocks[p].data[0x24] = 2;
        assert_eq!(differences(&written, &read), [(p, 0x24)]);
        assert!(first_difference(&written, &read)
            .unwrap()
            .contains("Perf_part_3"));
    }
}
