//! Scene files and backups as standard `.syx` files: a sequence of the DT1
//! messages that would set the data, so other SysEx tools can send them too.
//!
//! - A single scene is stored addressed to the Temporary Scene, so sending
//!   the file to the instrument loads it for playing (not stored).
//! - A backup stores each user scene at its own user-scene address.
//! - User tones in a backup: each tone's blocks addressed to the Temporary
//!   Tone of part 1, followed by the tone-write command (`0F 00 10 05`) that
//!   stores part 1's tone in its user tone slot.
//! - System settings in a backup: the System area's blocks, followed by the
//!   System-write command (`0F 00 10 00`).
//! - A backup starts with the instrument's Identity Reply (a universal
//!   message the instrument ignores), so the model it came from is known.
//!
//! Order in a backup: identity, System, tones, scenes, the order a restore
//! writes them in (scenes may play user tones).

use crate::image::{Area, Image};
use crate::session::{cmd, USER_TONES};
use crate::sysex::{self, Addr, Identity, Model, ROLAND};

/// Split a byte stream into SysEx messages (`F0 … F7`), ignoring anything else.
pub fn split(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<u8>> = None;
    for &b in bytes {
        match b {
            0xF0 => cur = Some(vec![b]),
            0xF7 => {
                if let Some(mut m) = cur.take() {
                    m.push(b);
                    out.push(m);
                }
            }
            _ => {
                if let Some(m) = &mut cur {
                    m.push(b);
                }
            }
        }
    }
    out
}

/// Which scene area an address falls in.
pub fn scene_area_of(a: Addr) -> Option<Area> {
    let [hi, mid, ..] = a.to_bytes();
    let n = (u16::from(hi & 0x0F) << 7) | u16::from(mid);
    match hi {
        0x01 if mid == 0 => Some(Area::TempScene),
        0x40..=0x44 => (n < 600).then_some(Area::UserScene(n)),
        0x50..=0x53 => (n < 480).then_some(Area::PresetScene(n)),
        _ => None,
    }
}

/// One scene as `.syx` bytes, addressed to the Temporary Scene.
pub fn scene_to_syx(scene: &Image, device: u8) -> Vec<u8> {
    scene.retarget(Area::TempScene).to_dt1s(device).concat()
}

/// All the scenes in a `.syx` file, each with the area it was addressed to.
pub fn scenes_from_syx(bytes: &[u8]) -> Vec<(Area, Image)> {
    let mut scenes: Vec<(Area, Image)> = Vec::new();
    for msg in split(bytes) {
        let Ok(set) = sysex::parse_dt1(&msg) else {
            continue;
        };
        let Some(area) = scene_area_of(set.addr) else {
            continue;
        };
        let i = match scenes.iter().position(|(a, _)| *a == area) {
            Some(i) => i,
            None => {
                scenes.push((area, Image::new(area)));
                scenes.len() - 1
            }
        };
        scenes[i].1.apply(set.addr, &set.data);
    }
    scenes
}

/// The first scene in a `.syx` file, as a Temporary Scene image.
pub fn scene_from_syx(bytes: &[u8]) -> Option<Image> {
    let (_, img) = scenes_from_syx(bytes).into_iter().next()?;
    Some(img.retarget(Area::TempScene))
}

/// A backup of several scenes, each at its own address.
pub fn backup_to_syx(scenes: &[Image], device: u8) -> Vec<u8> {
    scenes
        .iter()
        .flat_map(|s| s.to_dt1s(device))
        .flatten()
        .collect()
}

/// Everything a `.syx` file holds, as far as backups go.
#[derive(Debug, Clone, Default)]
pub struct BackupFile {
    /// The model the backup came from (files from before 1.3 don't say).
    pub model: Option<Model>,
    /// Scenes, each with the area it was addressed to (see [`scenes_from_syx`]).
    pub scenes: Vec<(Area, Image)>,
    /// User tones (slot 0..512, tone as a Temporary Tone part 1 image), in
    /// file order; a slot stored twice keeps the later tone.
    pub tones: Vec<(u16, Image)>,
    /// System settings: only the blocks found in the file are loaded.
    pub system: Option<Image>,
}

/// Read a backup (or a single scene file): scenes as [`scenes_from_syx`],
/// user tones (each Temporary Tone 1 image followed by a tone write) and
/// System blocks. Temporary Tone data not followed by a tone write is
/// ignored, as are other parts' tones.
pub fn read_backup(bytes: &[u8]) -> BackupFile {
    let mut out = BackupFile {
        scenes: scenes_from_syx(bytes),
        ..BackupFile::default()
    };
    let mut tone: Option<Image> = None;
    let mut system = Image::new(Area::System);
    let tone_area = Area::TempTone(1);
    let (lo, hi) = (tone_area.base().0, tone_area.base().0 + tone_area.span());
    for msg in split(bytes) {
        if let Some(id) = sysex::parse_identity(&msg) {
            out.model = Some(id.model);
            continue;
        }
        let Ok(set) = sysex::parse_dt1(&msg) else {
            continue;
        };
        if set.addr == cmd::TONE_WRITE {
            let idx = sysex::unpack_nibbles(set.data.get(1..4).unwrap_or(&[])) as u16;
            if let Some(img) = tone.take().filter(|i| i.is_loaded()) {
                if idx < USER_TONES {
                    out.tones.retain(|(n, _)| *n != idx);
                    out.tones.push((idx, img));
                }
            }
        } else if (lo..hi).contains(&set.addr.0) {
            tone.get_or_insert_with(|| Image::new(tone_area))
                .apply(set.addr, &set.data);
        } else if set.addr.0 < Area::Setup.base().0 {
            system.apply(set.addr, &set.data);
        }
    }
    if system.blocks.iter().any(|b| b.is_loaded()) {
        out.system = Some(system);
    }
    out
}

/// A user tone as `.syx` bytes: its blocks addressed to part 1's
/// Temporary Tone, then the command that stores it in user tone `idx`.
pub fn tone_to_syx(idx: u16, tone: &Image, device: u8) -> Vec<u8> {
    let mut out: Vec<u8> = tone.retarget(Area::TempTone(1)).to_dt1s(device).concat();
    out.extend(sysex::dt1(device, cmd::TONE_WRITE, &slot_nibbles(idx)));
    out
}

/// System settings as `.syx` bytes: the loaded blocks, then the command
/// that stores them.
pub fn system_to_syx(system: &Image, device: u8) -> Vec<u8> {
    let mut out: Vec<u8> = system.to_dt1s(device).concat();
    out.extend(sysex::dt1(device, cmd::SYSTEM_WRITE, &[0]));
    out
}

/// An Identity Reply naming the instrument a backup came from.
pub fn identity_reply(id: &Identity) -> Vec<u8> {
    let nn = match id.model {
        Model::Ae30 => 0x00,
        Model::Ae20 => 0x01,
        Model::Other(n) => n,
    };
    let [r0, r1, r2, r3] = id.revision;
    vec![
        0xF0, 0x7E, id.device, 0x06, 0x02, ROLAND, 0x7D, 0x03, nn, 0x00, r0, r1, r2, r3, 0xF7,
    ]
}

/// A full backup: identity (if known), System, user tones, user scenes.
pub fn backup_file(
    id: Option<&Identity>,
    system: Option<&Image>,
    tones: &[(u16, Image)],
    scenes: &[Image],
    device: u8,
) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(id) = id {
        out.extend(identity_reply(id));
    }
    if let Some(s) = system {
        out.extend(system_to_syx(s, device));
    }
    for (idx, t) in tones {
        out.extend(tone_to_syx(*idx, t, device));
    }
    out.extend(backup_to_syx(scenes, device));
    out
}

/// A slot number as the write commands take it: `0, n>>8, n>>4, n` (nibbles).
fn slot_nibbles(n: u16) -> [u8; 4] {
    [
        0,
        ((n >> 8) & 0x0F) as u8,
        ((n >> 4) & 0x0F) as u8,
        (n & 0x0F) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(area: Area, seed: u8) -> Image {
        let mut img = Image::new(area);
        for (k, (a, n)) in img.missing_reads().into_iter().enumerate() {
            let d: Vec<u8> = (0..n)
                .map(|i| (i as u8).wrapping_add(seed + k as u8) & 0x7F)
                .collect();
            img.apply(a, &d);
        }
        img
    }

    fn same(a: &Image, b: &Image) -> bool {
        a.blocks
            .iter()
            .zip(&b.blocks)
            .all(|(x, y)| x.is_loaded() == y.is_loaded() && (!x.is_loaded() || x.data == y.data))
    }

    #[test]
    fn backup_round_trip() {
        let id = Identity {
            device: 0x10,
            model: Model::Ae20,
            revision: [0, 1, 2, 3],
        };
        let mut system = filled(Area::System, 5);
        // A block the unit didn't answer stays out of the file.
        let pad = system.index("Sys_as_pad_1").unwrap();
        system.blocks[pad] = Image::new(Area::System).blocks[pad].clone();
        let tones = vec![
            (0u16, filled(Area::TempTone(1), 1)),
            // Read through another part: stored as part 1 anyway.
            (511u16, filled(Area::TempTone(3), 2)),
        ];
        let scenes = vec![filled(Area::UserScene(4), 3)];
        let bytes = backup_file(Some(&id), Some(&system), &tones, &scenes, 0x10);
        let f = read_backup(&bytes);
        assert_eq!(f.model, Some(Model::Ae20));
        let sys = f.system.unwrap();
        assert!(same(&sys, &system));
        assert!(!sys.blocks[pad].is_loaded());
        assert_eq!(f.tones.len(), 2);
        assert_eq!(f.tones[0].0, 0);
        assert_eq!(f.tones[1].0, 511);
        assert!(same(&f.tones[0].1, &tones[0].1));
        assert!(same(&f.tones[1].1, &tones[1].1.retarget(Area::TempTone(1))));
        assert_eq!(f.scenes.len(), 1);
        assert_eq!(f.scenes[0].0, Area::UserScene(4));
        assert!(same(&f.scenes[0].1, &scenes[0]));
    }

    #[test]
    fn scene_only_files_still_load() {
        // An older backup: scenes only, no identity.
        let scenes = vec![filled(Area::UserScene(0), 7), filled(Area::UserScene(9), 8)];
        let f = read_backup(&backup_to_syx(&scenes, 0x10));
        assert_eq!(f.model, None);
        assert!(f.tones.is_empty());
        assert!(f.system.is_none());
        assert_eq!(f.scenes.len(), 2);
        // A single scene file.
        let one = scene_to_syx(&filled(Area::TempScene, 1), 0x10);
        let f = read_backup(&one);
        assert_eq!(f.scenes.len(), 1);
        assert_eq!(f.scenes[0].0, Area::TempScene);
        assert!(f.tones.is_empty() && f.system.is_none());
    }

    #[test]
    fn tone_data_without_a_write_is_ignored() {
        let tone = filled(Area::TempTone(1), 4);
        let mut bytes: Vec<u8> = tone.to_dt1s(0x10).concat();
        bytes.extend(tone_to_syx(7, &filled(Area::TempTone(1), 9), 0x10));
        let f = read_backup(&bytes);
        assert_eq!(f.tones.len(), 1);
        assert_eq!(f.tones[0].0, 7);
        assert!(same(&f.tones[0].1, &filled(Area::TempTone(1), 9)));
    }
}
