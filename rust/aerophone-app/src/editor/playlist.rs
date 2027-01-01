//! The Live playlist: scenes the app keeps for a performance.
//!
//! Each entry holds a full copy of its scene. Picking an entry:
//! - unchanged: selects the scene it came from (instant);
//! - changed and already stored: selects its reserved user scene (instant);
//! - changed since it was last stored: sends the copy to the Temporary Scene,
//!   stores it in a reserved user scene and selects that.
//!
//! Reserved scenes are taken from the top of the user area (U12-50 down),
//! only from slots named "INIT SCENE", and only reused while they still
//! hold the name we stored there, so the user's own scenes are never
//! overwritten. Edits made while an entry plays are copied back into it
//! (nothing is stored until the entry is picked again).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use aerophone_core::image::{Area, Image};
use aerophone_core::scene::SceneRef;
use aerophone_core::setlist::{self, FileEntry, SetlistFile};
use aerophone_core::syx;

use super::{Editor, SETTLE, TAG_SCENE};
use crate::i18n::{tr, trn};
use crate::tr;

/// A user scene slot nobody uses.
const EMPTY: &str = "INIT SCENE";
/// How often edits to the playing entry are copied into it.
const CAPTURE_EVERY: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone)]
pub struct Entry {
    /// The scene's settings (a Temporary Scene image).
    pub scene: Image,
    /// Bank select of the scene it came from.
    pub source: Option<(u8, u8, u8)>,
    /// Its reserved user scene (0..600) and the name stored there.
    pub slot: Option<(u16, String)>,
    /// Differs from `source`.
    pub changed: bool,
    /// `slot` holds exactly `scene`.
    pub stored: bool,
    /// The song this entry is for ("" = none); shown with the scene name.
    pub song: String,
    /// Performance notes ("" = none; may have line breaks).
    pub note: String,
}

impl Entry {
    pub fn name(&self) -> String {
        self.scene.scene_name().unwrap_or_default()
    }

    /// The song name, or the scene name for an entry without one.
    pub fn title(&self) -> String {
        if self.song.is_empty() {
            self.name()
        } else {
            self.song.clone()
        }
    }

    pub fn source_ref(&self) -> Option<SceneRef> {
        self.source.map(|(m, l, p)| SceneRef::from_bank(m, l, p))
    }
}

/// A named list of entries.
#[derive(Debug, Clone, Default)]
pub struct Setlist {
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub struct Playlist {
    /// Always at least one.
    pub lists: Vec<Setlist>,
    /// The setlist shown.
    pub current: usize,
    /// The entry of the current setlist playing now.
    pub active: Option<usize>,
    /// The scene the active entry plays from.
    at: Option<SceneRef>,
    /// Reserved slots no entry uses any more: (slot, name stored there).
    spare: Vec<(u16, String)>,
    last_capture: Option<Instant>,
    /// Where it's saved; None keeps it in memory only (tests).
    dir: Option<PathBuf>,
}

impl Default for Playlist {
    fn default() -> Self {
        Playlist {
            lists: vec![Setlist {
                name: tr!("Setlist {n}", n = 1),
                entries: Vec::new(),
            }],
            current: 0,
            active: None,
            at: None,
            spare: Vec::new(),
            last_capture: None,
            dir: None,
        }
    }
}

fn slot_label(n: u16) -> String {
    format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1)
}

fn same_data(a: &Image, b: &Image) -> bool {
    a.blocks.len() == b.blocks.len()
        && a.blocks
            .iter()
            .zip(&b.blocks)
            .all(|(x, y)| x.is_loaded() == y.is_loaded() && x.data == y.data)
}

impl Playlist {
    /// The saved playlist from the OS config folder.
    pub fn load() -> Self {
        let dir = crate::paths::dirs().map(|d| d.config_dir().join("playlist"));
        let mut p = Playlist {
            dir: dir.clone(),
            ..Playlist::default()
        };
        let Some(dir) = dir else { return p };
        let Ok(text) = std::fs::read_to_string(dir.join("playlist.txt")) else {
            return p;
        };
        let scenes = |file: &str| {
            let bytes = std::fs::read(dir.join(file)).ok()?;
            syx::scene_from_syx(&bytes).filter(|s| s.is_loaded())
        };
        p.parse(&text, scenes);
        p
    }

    /// The entries of the setlist shown.
    pub fn entries(&self) -> &[Entry] {
        &self.lists[self.current].entries
    }

    pub fn entries_mut(&mut self) -> &mut Vec<Entry> {
        &mut self.lists[self.current].entries
    }

    pub fn list_name(&self) -> &str {
        &self.lists[self.current].name
    }

    /// Read `playlist.txt`; `scene` loads an entry's scene file. Files from
    /// before setlists (no `list` lines) become one setlist.
    fn parse(&mut self, text: &str, scene: impl Fn(&str) -> Option<Image>) {
        let mut lists: Vec<Setlist> = Vec::new();
        let mut current = 0;
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["list", name] => lists.push(Setlist {
                    name: name.to_string(),
                    entries: Vec::new(),
                }),
                ["current", n] => current = n.parse().unwrap_or(0),
                ["entry", file, source, slot, slot_name, changed, stored] => {
                    let Some(img) = scene(file) else { continue };
                    let source = {
                        let b: Vec<u8> = source.split(',').filter_map(|x| x.parse().ok()).collect();
                        (b.len() == 3).then(|| (b[0], b[1], b[2]))
                    };
                    let slot = slot
                        .parse::<u16>()
                        .ok()
                        .filter(|&n| n < 600)
                        .map(|n| (n, slot_name.to_string()));
                    if lists.is_empty() {
                        lists.push(Setlist {
                            name: tr!("Setlist {n}", n = 1),
                            entries: Vec::new(),
                        });
                    }
                    lists.last_mut().unwrap().entries.push(Entry {
                        scene: img,
                        source,
                        changed: *changed == "1" || source.is_none(),
                        stored: *stored == "1" && slot.is_some(),
                        slot,
                        song: String::new(),
                        note: String::new(),
                    });
                }
                // The song of the entry before (its own line, so older
                // versions still read the file).
                ["song", song] => {
                    if let Some(e) = lists.last_mut().and_then(|l| l.entries.last_mut()) {
                        e.song = song.to_string();
                    }
                }
                ["note", note] => {
                    if let Some(e) = lists.last_mut().and_then(|l| l.entries.last_mut()) {
                        e.note = setlist::unescape_note(note);
                    }
                }
                ["spare", slot, name] => {
                    if let Ok(n) = slot.parse::<u16>() {
                        if n < 600 {
                            self.spare.push((n, name.to_string()));
                        }
                    }
                }
                _ => {}
            }
        }
        if !lists.is_empty() {
            self.current = current.min(lists.len() - 1);
            self.lists = lists;
        }
    }

    fn file_name(list: usize, i: usize) -> String {
        format!("{:02}-{:03}.syx", list + 1, i + 1)
    }

    fn to_text(&self) -> String {
        let mut s = String::from("# Aerophone Editor setlists\n");
        for (l, list) in self.lists.iter().enumerate() {
            s += &format!("list\t{}\n", list.name.replace(['\t', '\n'], " "));
            for (i, e) in list.entries.iter().enumerate() {
                let source = e
                    .source
                    .map_or("-".to_string(), |(m, l, p)| format!("{m},{l},{p}"));
                let (slot, name) = e
                    .slot
                    .as_ref()
                    .map_or(("-".to_string(), ""), |(n, s)| (n.to_string(), s.as_str()));
                s += &format!(
                    "entry\t{}\t{source}\t{slot}\t{name}\t{}\t{}\n",
                    Self::file_name(l, i),
                    u8::from(e.changed),
                    u8::from(e.stored)
                );
                if !e.song.is_empty() {
                    s += &format!("song\t{}\n", e.song.replace(['\t', '\n'], " "));
                }
                if !e.note.trim().is_empty() {
                    s += &format!("note\t{}\n", setlist::escape_note(e.note.trim()));
                }
            }
        }
        s += &format!("current\t{}\n", self.current);
        for (n, name) in &self.spare {
            s += &format!("spare\t{n}\t{name}\n");
        }
        s
    }

    /// Write it to disk. Returns an error message on failure.
    fn save(&self, device: u8) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let fail = |e: std::io::Error| tr!("Couldn't save the setlists: {e}", e);
        std::fs::create_dir_all(dir).map_err(fail)?;
        let mut written = std::collections::HashSet::new();
        for (l, list) in self.lists.iter().enumerate() {
            for (i, e) in list.entries.iter().enumerate() {
                let f = Self::file_name(l, i);
                std::fs::write(dir.join(&f), syx::scene_to_syx(&e.scene, device)).map_err(fail)?;
                written.insert(f);
            }
        }
        std::fs::write(dir.join("playlist.txt"), self.to_text()).map_err(fail)?;
        // Scene files of entries since removed (and older names).
        if let Ok(rd) = std::fs::read_dir(dir) {
            for f in rd.flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                if name.ends_with(".syx") && !written.contains(&name) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        Ok(())
    }

    /// Slots held by entries of any setlist, or kept spare.
    fn reserved(&self) -> impl Iterator<Item = u16> + '_ {
        self.lists
            .iter()
            .flat_map(|l| &l.entries)
            .filter_map(|e| e.slot.as_ref().map(|s| s.0))
            .chain(self.spare.iter().map(|s| s.0))
    }

    /// User scenes moved to other slots (`to(n)`: where the scene in slot
    /// `n` went, None if it stayed): entries keep pointing at their scenes
    /// and reserved slots.
    pub fn remap_user_scenes(&mut self, to: impl Fn(u16) -> Option<u16>) {
        for e in self.lists.iter_mut().flat_map(|l| &mut l.entries) {
            if let Some(SceneRef::User(n)) = e.source_ref() {
                if let Some(m) = to(n - 1) {
                    e.source = Some((85, (m / 50) as u8, (m % 50) as u8));
                }
            }
            if let Some((n, _)) = &mut e.slot {
                *n = to(*n).unwrap_or(*n);
            }
        }
        for (n, _) in &mut self.spare {
            *n = to(*n).unwrap_or(*n);
        }
    }
}

impl Playlist {
    /// Setlist `l` as a setlist file holds it.
    pub fn to_file(&self, l: usize) -> Option<SetlistFile> {
        let list = self.lists.get(l)?;
        Some(SetlistFile {
            name: list.name.clone(),
            entries: list
                .entries
                .iter()
                .map(|e| FileEntry {
                    scene: e.scene.clone(),
                    source: e.source,
                    changed: e.changed,
                    song: e.song.clone(),
                    note: e.note.clone(),
                })
                .collect(),
        })
    }

    /// Add a setlist read from a file (named `fallback` if it has no name;
    /// a name already taken gets a number) and show it. Its entries have
    /// no reserved user scenes yet: they get one when played, as any
    /// entry. Returns the name it got.
    pub fn add_from_file(&mut self, file: SetlistFile, fallback: &str) -> String {
        let base = match file.name.trim() {
            "" => fallback.trim().to_string(),
            n => n.to_string(),
        };
        let base = if base.is_empty() {
            tr("Imported setlist").to_string()
        } else {
            base
        };
        let taken = |n: &str| self.lists.iter().any(|l| l.name == n);
        let mut name = base.clone();
        let mut k = 2;
        while taken(&name) {
            name = format!("{base} ({k})");
            k += 1;
        }
        self.lists.push(Setlist {
            name: name.clone(),
            entries: file
                .entries
                .into_iter()
                .map(|e| Entry {
                    scene: e.scene,
                    changed: e.changed || e.source.is_none(),
                    source: e.source,
                    slot: None,
                    stored: false,
                    song: e.song,
                    note: e.note,
                })
                .collect(),
        });
        self.current = self.lists.len() - 1;
        self.active = None;
        name
    }
}

impl Editor {
    /// Save the setlist shown to a setlist file (see
    /// `aerophone_core::setlist`).
    pub fn setlist_export(&mut self, path: &Path) {
        self.playlist_capture(false);
        let Some(file) = self.playlist.to_file(self.playlist.current) else {
            return;
        };
        let n = file.entries.len();
        let bytes = setlist::write(&file, self.session.device);
        self.write_file(
            path,
            &bytes,
            tr!(
                "Exported setlist \"{name}\" ({entries}) to {path}",
                name = file.name,
                entries = trn(n, "{n} entry", "{n} entries"),
                path = path.display()
            ),
        );
    }

    /// Add the setlist in a setlist file as a new setlist and show it.
    pub fn setlist_import(&mut self, path: &Path) {
        let read = match std::fs::read(path) {
            Ok(b) => setlist::read(&b),
            Err(e) => return self.warn(tr!("Couldn't read {path}: {e}", path = path.display(), e)),
        };
        let read = match read {
            Ok(r) => r,
            Err(e) => return self.warn(e),
        };
        self.playlist_capture(false);
        let n = read.list.entries.len();
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = self.playlist.add_from_file(read.list, &stem);
        self.save_playlist();
        let entries = trn(n, "{n} entry", "{n} entries");
        let msg = tr!("Imported setlist \"{name}\" ({entries})", name, entries);
        if read.damaged > 0 {
            let left_out = trn(
                read.damaged,
                "{n} damaged entry was left out",
                "{n} damaged entries were left out",
            );
            self.warn(format!("{msg}; {left_out}"));
        } else if read.cut_short {
            self.warn(format!(
                "{msg}; {}",
                tr("the file ends early, so entries may be missing")
            ));
        } else {
            self.tell(msg);
        }
    }

    pub(super) fn save_playlist(&mut self) {
        if let Err(e) = self.playlist.save(self.session.device) {
            self.warn(e);
        }
    }

    /// Does user scene `n` still hold what we stored there as `name`?
    fn slot_is_ours(&self, n: u16, name: &str) -> bool {
        self.user_names
            .get(usize::from(n))
            .is_some_and(|s| !s.is_empty() && s.trim_end() == name.trim_end())
    }

    /// A user scene entry `i` may store into: its own, a spare one, or the
    /// highest empty one.
    fn playlist_slot(&mut self, i: usize) -> Option<u16> {
        if let Some((n, name)) = self.playlist.entries()[i].slot.clone() {
            if self.slot_is_ours(n, &name) {
                return Some(n);
            }
            // Someone stored something else there; let it be.
            self.playlist.entries_mut()[i].slot = None;
        }
        // Spare slots overwritten by someone else are dropped.
        let spare = std::mem::take(&mut self.playlist.spare);
        let mut ours = spare
            .into_iter()
            .filter(|(n, name)| self.slot_is_ours(*n, name))
            .collect::<Vec<_>>()
            .into_iter();
        if let Some((n, _)) = ours.next() {
            self.playlist.spare = ours.collect();
            return Some(n);
        }
        let reserved: Vec<u16> = self.playlist.reserved().collect();
        (0..600u16)
            .rev()
            .find(|&n| self.user_names[usize::from(n)] == EMPTY && !reserved.contains(&n))
    }

    /// Add the scene playing now to the end of the playlist and make it the
    /// active entry.
    pub fn playlist_add(&mut self) {
        if !self.scene.is_loaded() {
            return self.warn(tr("The scene hasn't finished loading."));
        }
        let source = self
            .setup
            .blocks
            .first()
            .filter(|b| b.is_loaded())
            .map(|b| (b.data[0], b.data[1], b.data[2]));
        let entry = Entry {
            scene: self.scene.clone(),
            source,
            slot: None,
            changed: self.dirty || source.is_none(),
            stored: false,
            song: String::new(),
            note: String::new(),
        };
        let name = entry.name();
        self.playlist.entries_mut().push(entry);
        self.playlist.active = Some(self.playlist.entries().len() - 1);
        self.playlist.at = self.current_scene();
        self.save_playlist();
        self.tell(tr!("Added \"{name}\" to the setlist", name));
    }

    pub fn playlist_remove(&mut self, i: usize) {
        self.playlist_remove_many(&[i]);
    }

    /// Remove entries of the current setlist; their reserved user scenes
    /// become free for other entries.
    pub fn playlist_remove_many(&mut self, which: &[usize]) {
        let mut which: Vec<usize> = which
            .iter()
            .copied()
            .filter(|&i| i < self.playlist.entries().len())
            .collect();
        which.sort_unstable();
        which.dedup();
        for &i in which.iter().rev() {
            let e = self.playlist.entries_mut().remove(i);
            if let Some(slot) = e.slot {
                self.playlist.spare.push(slot);
            }
            self.playlist.active = match self.playlist.active {
                Some(a) if a == i => None,
                Some(a) if a > i => Some(a - 1),
                a => a,
            };
        }
        if !which.is_empty() {
            self.save_playlist();
        }
    }

    /// Empty the current setlist.
    pub fn playlist_clear(&mut self) {
        let all: Vec<usize> = (0..self.playlist.entries().len()).collect();
        self.playlist_remove_many(&all);
    }

    /// Show setlist `l` (keeping edits of the entry playing now; the
    /// scene keeps playing, but no entry is active).
    pub fn setlist_select(&mut self, l: usize) {
        if l >= self.playlist.lists.len() || l == self.playlist.current {
            return;
        }
        self.playlist_capture(false);
        self.playlist.current = l;
        self.playlist.active = None;
        self.save_playlist();
    }

    /// Add an empty setlist and show it.
    pub fn setlist_new(&mut self, name: &str) {
        let name = match name.trim() {
            "" => tr!("Setlist {n}", n = self.playlist.lists.len() + 1),
            n => n.to_string(),
        };
        self.playlist_capture(false);
        self.playlist.lists.push(Setlist {
            name,
            entries: Vec::new(),
        });
        self.playlist.current = self.playlist.lists.len() - 1;
        self.playlist.active = None;
        self.save_playlist();
    }

    pub fn setlist_rename(&mut self, l: usize, name: &str) {
        let name = name.trim();
        if let (Some(list), false) = (self.playlist.lists.get_mut(l), name.is_empty()) {
            list.name = name.to_string();
            self.save_playlist();
        }
    }

    /// Set the notes of entry `i` of the shown setlist ("" clears them).
    pub fn playlist_set_note(&mut self, i: usize, note: &str) {
        if let Some(e) = self.playlist.entries_mut().get_mut(i) {
            e.note = note.trim().replace('\t', " ");
            self.save_playlist();
        }
    }

    /// Name the song entry `i` of the shown setlist is for ("" clears it).
    pub fn playlist_set_song(&mut self, i: usize, song: &str) {
        if let Some(e) = self.playlist.entries_mut().get_mut(i) {
            e.song = song.trim().replace(['\t', '\n'], " ");
            self.save_playlist();
        }
    }

    /// Delete setlist `l` and its entries (there's always one left).
    pub fn setlist_delete(&mut self, l: usize) {
        if l >= self.playlist.lists.len() {
            return;
        }
        let list = self.playlist.lists.remove(l);
        self.playlist
            .spare
            .extend(list.entries.into_iter().filter_map(|e| e.slot));
        if self.playlist.lists.is_empty() {
            self.playlist.lists.push(Setlist {
                name: tr!("Setlist {n}", n = 1),
                entries: Vec::new(),
            });
        }
        if self.playlist.current == l {
            self.playlist.active = None;
        }
        if self.playlist.current >= l && self.playlist.current > 0 {
            self.playlist.current -= 1;
        }
        self.tell(tr!("Deleted setlist \"{name}\"", name = list.name));
        self.save_playlist();
    }

    /// Move entry `i` up (`-1`) or down (`1`).
    pub fn playlist_move(&mut self, i: usize, dir: i32) {
        let j = i as i32 + dir;
        let len = self.playlist.entries().len();
        if i >= len || j < 0 || j as usize >= len {
            return;
        }
        let j = j as usize;
        self.playlist.entries_mut().swap(i, j);
        self.playlist.active = match self.playlist.active {
            Some(a) if a == i => Some(j),
            Some(a) if a == j => Some(i),
            a => a,
        };
        self.save_playlist();
    }

    /// Forget an entry's changes: it plays its original scene again.
    pub fn playlist_revert(&mut self, i: usize) {
        let Some(e) = self.playlist.entries_mut().get_mut(i) else {
            return;
        };
        if e.source.is_none() {
            return;
        }
        e.changed = false;
        e.stored = false;
        let playing = self.playlist.active == Some(i);
        self.save_playlist();
        if playing {
            self.dirty = false;
            self.playlist.active = None;
            self.playlist_play(i);
        }
    }

    /// Step through the playlist by `dir` from the active entry.
    pub fn playlist_step(&mut self, dir: i32) {
        let len = self.playlist.entries().len() as i32;
        if len == 0 {
            return;
        }
        let i = match self.playlist.active {
            Some(a) => (a as i32 + dir).clamp(0, len - 1),
            None if dir < 0 => len - 1,
            None => 0,
        } as usize;
        if Some(i) != self.playlist.active {
            self.playlist_play(i);
        }
    }

    /// Play entry `i` (see the module notes).
    pub fn playlist_play(&mut self, i: usize) {
        if i >= self.playlist.entries().len() {
            return;
        }
        if self.restore.is_some() || self.backup.is_some() {
            return self.warn(tr("Wait for the backup or restore to finish first."));
        }
        // Keep the edits made to the entry playing now.
        self.playlist_capture(false);
        self.compare_clear();
        self.dirty = false;
        self.playlist.active = Some(i);
        let e = self.playlist.entries()[i].clone();
        let name = e.name();
        if !e.changed {
            if let Some((m, l, p)) = e.source.filter(|_| self.source_holds(&e)) {
                self.playlist.at = Some(SceneRef::from_bank(m, l, p));
                self.select_scene(m, l, p);
                return;
            }
        }
        if let (true, Some((n, stored_as))) = (e.stored, &e.slot) {
            if self.slot_is_ours(*n, stored_as) {
                self.playlist.at = Some(SceneRef::User(n + 1));
                self.select_user(*n);
                return;
            }
        }
        // Send the copy to the Temporary Scene; it plays once it's there.
        self.scene_reload = None;
        self.session.cancel_reads(|t| t == TAG_SCENE);
        self.pending.remove(&TAG_SCENE);
        for b in e.scene.blocks.iter().filter(|b| b.is_loaded()) {
            self.scene.apply(b.addr, &b.data);
            self.session.write(b.addr, &b.data, false);
        }
        self.undo.clear();
        self.redo.clear();
        // The copy is the original to compare edits with.
        self.compare_loaded(&e.scene);
        match self.playlist_slot(i) {
            Some(n) => {
                self.session.write_scene(n);
                self.set_user_name(n, name.clone());
                let e = &mut self.playlist.entries_mut()[i];
                e.slot = Some((n, name.clone()));
                e.stored = true;
                // Select it after the store (not merged with a select
                // queued earlier, which would go out first).
                let bank = [85, (n / 50) as u8, (n % 50) as u8];
                self.session.write(Area::Setup.base(), &bank, false);
                self.setup.apply(Area::Setup.base(), &bank);
                self.current = self.current_scene();
                self.playlist.at = self.current;
                self.tell(tr!(
                    "Stored \"{name}\" in {slot} for the setlist",
                    name,
                    slot = slot_label(n)
                ));
            }
            None => {
                self.playlist.at = self.current_scene();
                let why = if self.user_names.iter().all(|n| n.is_empty()) {
                    tr("scene names are still loading")
                } else {
                    tr("no empty user scene left")
                };
                self.tell(tr!(
                    "Playing \"{name}\" from the Temporary Scene ({why}, so it isn't stored)",
                    name,
                    why
                ));
            }
        }
        // The tones change with the scene: read them once it's all sent.
        let at = Instant::now() + self.session.queued_time() + SETTLE;
        self.tone_reload = [Some(at); 4];
        self.save_playlist();
    }

    /// Does the entry's source scene on this unit still have the entry's
    /// name? A setlist made on another Aerophone (or a slot overwritten
    /// since) points at a different scene; selecting it by number would
    /// play the wrong one and copy it over the entry, so such entries play
    /// from their own copy instead. False while the names are unknown.
    fn source_holds(&self, e: &Entry) -> bool {
        let Some((m, l, p)) = e.source else {
            return false;
        };
        let name = e.name();
        let same = |n: &str| !n.is_empty() && n.trim_end() == name.trim_end();
        match SceneRef::from_bank(m, l, p) {
            SceneRef::User(n) => self
                .user_names
                .get(usize::from(n - 1))
                .is_some_and(|s| same(s)),
            SceneRef::Preset { .. } => self
                .preset_names
                .iter()
                .any(|s| (s.msb, s.lsb, s.pc) == (m, l, p) && same(&s.name)),
            SceneRef::Unknown { .. } => false,
        }
    }

    /// Copy edits of the playing scene into the active entry. `strict`
    /// also checks the unit is still on that entry's scene (for periodic
    /// captures, which may run while a newly picked scene is coming in).
    pub(super) fn playlist_capture(&mut self, strict: bool) {
        let Some(i) = self.playlist.active else {
            return;
        };
        // While B (the original) plays, the edits are kept aside: copy those.
        if !self.dirty || !self.edited_scene().is_loaded() || self.restore.is_some() {
            return;
        }
        if strict
            && (self.scene_reload.is_some()
                || self.pending.get(&TAG_SCENE).is_some_and(|&n| n > 0)
                || self.current_scene() != self.playlist.at)
        {
            return;
        }
        let scene = self.edited_scene().clone();
        let Some(e) = self.playlist.entries_mut().get_mut(i) else {
            return;
        };
        if same_data(&e.scene, &scene) {
            return;
        }
        e.scene = scene;
        e.changed = true;
        e.stored = false;
        self.save_playlist();
    }

    /// Called every tick: keep the active entry up to date with edits.
    pub(super) fn playlist_tick(&mut self, now: Instant) -> Option<Duration> {
        if self.playlist.active.is_none() || !self.dirty {
            return None;
        }
        let due = self
            .playlist
            .last_capture
            .map_or(now, |t| t + CAPTURE_EVERY);
        if now < due {
            return Some(due - now);
        }
        self.playlist.last_capture = Some(now);
        self.playlist_capture(true);
        None
    }

    /// After the scene has been (re)loaded from the unit.
    pub(super) fn playlist_loaded(&mut self) {
        let Some(i) = self.playlist.active else {
            return;
        };
        let now = self.current_scene();
        if now != self.playlist.at {
            // Another scene was picked (library or panel).
            self.playlist.active = None;
            return;
        }
        // An unchanged entry follows its original scene.
        let Some(e) = self.playlist.entries_mut().get_mut(i) else {
            return;
        };
        if !e.changed && e.source_ref() == now && !same_data(&e.scene, &self.scene) {
            e.scene = self.scene.clone();
            self.save_playlist();
        }
    }

    /// Where an entry plays from, for display ("U03-01", "P02-14", "U12-50").
    pub fn playlist_where(&self, i: usize) -> String {
        let Some(e) = self.playlist.entries().get(i) else {
            return String::new();
        };
        match (&e.slot, e.changed, e.stored) {
            // Stored: edited, or copied over from another unit.
            (Some((n, _)), _, true) => slot_label(*n),
            (_, true, _) => tr("edited").into(),
            _ => e.source_ref().map_or_else(String::new, |r| r.to_string()),
        }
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

    fn editor() -> Editor {
        let mut ed = Editor::new();
        ed.playlist = Playlist::default();
        for (a, n) in ed.setup.missing_reads() {
            ed.setup.apply(a, &vec![0; n as usize]);
        }
        ed.setup.apply(Area::Setup.base(), &[85, 0, 0]);
        ed.user_names = vec!["Mine".to_string(); 600];
        ed.user_names[599] = EMPTY.into();
        ed.user_names[597] = EMPTY.into();
        ed
    }

    #[test]
    fn text_round_trip() {
        let mut p = Playlist::default();
        p.entries_mut().push(Entry {
            scene: scene("A"),
            source: Some((85, 2, 0)),
            slot: Some((599, "A".into())),
            changed: true,
            stored: true,
            song: "Autumn Leaves".into(),
            note: String::new(),
        });
        p.entries_mut().push(Entry {
            scene: scene("B"),
            source: None,
            slot: None,
            changed: true,
            stored: false,
            song: String::new(),
            note: String::new(),
        });
        p.spare.push((598, "Old".into()));
        let text = p.to_text();
        let mut q = Playlist::default();
        q.parse(&text, |f| {
            Some(scene(if f == "001.syx" { "A" } else { "B" }))
        });
        assert_eq!(q.entries().len(), 2);
        assert_eq!(q.entries()[0].source, Some((85, 2, 0)));
        assert_eq!(q.entries()[0].slot, Some((599, "A".into())));
        assert!(q.entries()[0].stored);
        assert_eq!(q.entries()[1].name(), "B");
        assert_eq!(q.entries()[0].song, "Autumn Leaves");
        assert_eq!(q.entries()[0].title(), "Autumn Leaves");
        assert_eq!(q.entries()[1].song, "");
        assert_eq!(q.entries()[1].title(), "B");
        assert_eq!(q.spare, [(598, "Old".into())]);
        // The song is its own line: an older version, which reads only the
        // entry lines, still loads the setlist.
        assert!(text.contains("\nsong\tAutumn Leaves\n"));
    }

    #[test]
    fn slots_are_only_empty_or_our_own() {
        let mut ed = editor();
        for n in ["A", "B", "C"] {
            ed.playlist.entries_mut().push(Entry {
                scene: scene(n),
                source: None,
                slot: None,
                changed: true,
                stored: false,
                song: String::new(),
                note: String::new(),
            });
        }
        assert_eq!(ed.playlist_slot(0), Some(599));
        ed.playlist.entries_mut()[0].slot = Some((599, "A".into()));
        ed.user_names[599] = "A".into();
        assert_eq!(ed.playlist_slot(1), Some(597), "skips the user's own 598");
        ed.playlist.entries_mut()[1].slot = Some((597, "B".into()));
        ed.user_names[597] = "B".into();
        assert_eq!(ed.playlist_slot(2), None, "no empty slot left");
        // Its own slot, while it still holds what we stored.
        assert_eq!(ed.playlist_slot(0), Some(599));
        // Overwritten by someone else: not ours any more.
        ed.user_names[599] = "Gig opener".into();
        assert_eq!(ed.playlist_slot(0), None);
        assert_eq!(ed.playlist.entries()[0].slot, None);
        // A removed entry's slot is reused.
        ed.playlist_remove(1);
        assert_eq!(ed.playlist_slot(1), Some(597));
    }

    #[test]
    fn changed_entry_is_stored_then_selected() {
        let mut ed = editor();
        ed.playlist.entries_mut().push(Entry {
            scene: scene("Solo"),
            source: Some((85, 0, 0)),
            slot: None,
            changed: true,
            stored: false,
            song: String::new(),
            note: String::new(),
        });
        ed.playlist_play(0);
        let e = &ed.playlist.entries()[0];
        assert_eq!(e.slot, Some((599, "Solo".into())));
        assert!(e.stored);
        assert_eq!(ed.user_names[599], "Solo");
        assert_eq!(ed.current_scene(), Some(SceneRef::User(600)));
        assert_eq!(ed.scene.scene_name().as_deref(), Some("Solo"));
        // Edits while it plays go back into the entry.
        ed.rename_scene("Solo 2");
        ed.playlist_capture(true);
        let e = &ed.playlist.entries()[0];
        assert!(!e.stored);
        assert_eq!(e.name(), "Solo 2");
    }

    #[test]
    fn unchanged_entry_from_another_unit_plays_its_copy() {
        let mut ed = editor();
        ed.user_names[6] = "VA Simple Sine".into();
        let entry = |name: &str| Entry {
            scene: scene(name),
            source: Some((85, 0, 6)),
            slot: None,
            changed: false,
            stored: false,
            song: String::new(),
            note: String::new(),
        };
        // Same name in U01-07: selected by number.
        ed.playlist.entries_mut().push(entry("VA Simple Sine"));
        ed.playlist_play(0);
        assert_eq!(ed.current_scene(), Some(SceneRef::User(7)));
        assert!(ed.playlist.entries()[0].slot.is_none());
        // Another scene there (made on another unit): its copy is stored
        // in a free slot and played from there, then selected next time.
        ed.playlist.entries_mut().push(entry("Fat Brass"));
        ed.playlist_play(1);
        let e = &ed.playlist.entries()[1];
        assert_eq!(e.slot, Some((599, "Fat Brass".into())));
        assert_eq!(ed.current_scene(), Some(SceneRef::User(600)));
        assert_eq!(ed.scene.scene_name().as_deref(), Some("Fat Brass"));
        assert_eq!(ed.playlist_where(1), "U12-50");
        ed.playlist_play(0);
        ed.playlist_play(1);
        assert_eq!(ed.current_scene(), Some(SceneRef::User(600)));
    }

    #[test]
    fn setlists_share_slots_and_survive_a_round_trip() {
        let mut ed = editor();
        let entry = |n: &str, slot: Option<(u16, String)>| Entry {
            scene: scene(n),
            source: Some((85, 0, 0)),
            slot,
            changed: false,
            stored: false,
            song: String::new(),
            note: String::new(),
        };
        ed.playlist
            .entries_mut()
            .push(entry("A", Some((599, "A".into()))));
        ed.user_names[599] = "A".into();
        ed.setlist_new("Friday gig");
        assert_eq!(ed.playlist.current, 1);
        ed.playlist.entries_mut().push(entry("B", None));
        ed.playlist.entries_mut().push(entry("C", None));
        // 599 belongs to setlist 1's entry: B gets the next empty one.
        assert_eq!(ed.playlist_slot(0), Some(597));
        let text = ed.playlist.to_text();
        let mut q = Playlist::default();
        q.parse(&text, |f| Some(scene(f)));
        assert_eq!(q.lists.len(), 2);
        assert_eq!(q.lists[1].name, "Friday gig");
        assert_eq!(q.current, 1);
        assert_eq!(q.lists[0].entries.len(), 1);
        assert_eq!(q.entries().len(), 2);
        // Removing and clearing.
        ed.playlist_remove_many(&[1, 0, 1]);
        assert!(ed.playlist.entries().is_empty());
        ed.setlist_select(0);
        ed.playlist_clear();
        assert_eq!(ed.playlist.spare, [(599, "A".into())]);
        ed.setlist_delete(1);
        ed.setlist_delete(0);
        assert_eq!(ed.playlist.lists.len(), 1, "always one setlist");
    }

    #[test]
    fn setlist_file_round_trip_adds_a_new_setlist() {
        let mut ed = editor();
        ed.playlist.lists[0].name = "Friday gig".into();
        ed.playlist.entries_mut().push(Entry {
            scene: scene("Solo"),
            source: Some((85, 0, 0)),
            slot: Some((599, "Solo".into())),
            changed: true,
            stored: true,
            song: "Autumn Leaves".into(),
            note: String::new(),
        });
        ed.playlist.entries_mut().push(Entry {
            scene: scene("Pad"),
            source: Some((87, 64, 3)),
            slot: None,
            changed: false,
            stored: false,
            song: String::new(),
            note: String::new(),
        });
        ed.user_names[599] = "Solo".into();
        ed.playlist.spare.push((598, "Old".into()));
        let file = ed.playlist.to_file(0).unwrap();
        let bytes = setlist::write(&file, 0x10);
        let read = setlist::read(&bytes).unwrap().list;
        // Same name: the copy gets a number; it's shown, nothing plays.
        let name = ed.playlist.add_from_file(read.clone(), "file");
        assert_eq!(name, "Friday gig (2)");
        assert_eq!(ed.playlist.add_from_file(read, "file"), "Friday gig (3)");
        assert_eq!(ed.playlist.lists.len(), 3);
        assert_eq!(ed.playlist.current, 2);
        assert_eq!(ed.playlist.active, None);
        let e = &ed.playlist.entries()[0];
        assert_eq!(
            (e.name(), e.song.as_str()),
            ("Solo".into(), "Autumn Leaves")
        );
        assert_eq!(e.source, Some((85, 0, 0)));
        assert!(e.changed);
        // No reserved slots come with it; the others' stay as they were.
        assert!(ed
            .playlist
            .entries()
            .iter()
            .all(|e| e.slot.is_none() && !e.stored));
        assert_eq!(
            ed.playlist.lists[0].entries[0].slot,
            Some((599, "Solo".into()))
        );
        assert_eq!(ed.playlist.spare, [(598, "Old".into())]);
        assert!(!ed.playlist.entries()[1].changed);
        assert_eq!(ed.playlist.entries()[1].source, Some((87, 64, 3)));
        // Played, the edited entry reserves a slot of its own as usual
        // (598 is spare but holds someone else's scene now).
        ed.playlist_play(0);
        assert_eq!(ed.playlist.entries()[0].slot, Some((597, "Solo".into())));
        assert_eq!(
            ed.playlist.lists[0].entries[0].slot,
            Some((599, "Solo".into()))
        );
        // A file without a name is named after the file.
        let unnamed = SetlistFile::default();
        assert_eq!(ed.playlist.add_from_file(unnamed, "Gig"), "Gig");
    }

    #[test]
    fn exports_and_imports_through_a_file() {
        let mut ed = editor();
        ed.playlist.entries_mut().push(Entry {
            scene: scene("Solo"),
            source: None,
            slot: None,
            changed: true,
            stored: false,
            song: "Blue Bossa".into(),
            note: String::new(),
        });
        let path = std::env::temp_dir().join(format!(
            "ae30-setlist-test-{}.{}",
            std::process::id(),
            setlist::EXT
        ));
        ed.setlist_export(&path);
        ed.setlist_import(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(ed.playlist.lists.len(), 2);
        assert_eq!(ed.playlist.list_name(), "Setlist 1 (2)");
        assert_eq!(ed.playlist.entries()[0].title(), "Blue Bossa");
        assert!(ed.status.as_ref().is_some_and(|s| !s.2), "{:?}", ed.status);
        // Not a setlist: nothing added, a warning.
        ed.setlist_import(Path::new("Cargo.toml"));
        assert_eq!(ed.playlist.lists.len(), 2);
        assert!(ed.status.as_ref().is_some_and(|s| s.2));
    }

    #[test]
    fn old_single_playlist_file_loads() {
        let mut q = Playlist::default();
        q.parse("entry\t001.syx\t85,0,1\t-\t\t0\t0\n", |f| Some(scene(f)));
        assert_eq!(q.lists.len(), 1);
        assert_eq!(q.entries()[0].source, Some((85, 0, 1)));
    }
}
