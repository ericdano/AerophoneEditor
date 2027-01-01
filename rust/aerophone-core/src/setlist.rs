//! Setlist files (`.aesetlist`): one setlist in one file, to move it to
//! another computer or device.
//!
//! Plain UTF-8 text, one item per line, fields separated by tabs (names
//! have tabs and line breaks replaced by spaces):
//!
//! ```text
//! Aerophone Editor setlist<TAB>1          magic + format version
//! name<TAB>Friday gig                     the setlist's name
//! entry<TAB>85,2,0<TAB>1                  an entry: bank select of the scene it
//!                                         came from ("-" = none), edited since (0/1)
//! song<TAB>Autumn Leaves                  optional: the entry's song name
//! note<TAB>Intro 8 bars\nKey of F       optional: notes (\n = line break,
//!                                         \\ = backslash)
//! syx<TAB>F041100000…F7                   its scene, one SysEx message per line
//! syx<TAB>…                               (hex; DT1s to the Temporary Scene,
//! …                                        as an exported scene .syx)
//! entry<TAB>…                             the next entry
//! end                                     the file is complete
//! ```
//!
//! Lines belong to the `entry` above them. Readers skip lines they don't
//! know, so later versions may add line types without breaking older
//! readers; the version only goes up for changes they couldn't skip.
//! Entries whose scene is incomplete (a damaged file) are left out and
//! counted. Reserved user scene slots aren't saved: they belong to the
//! instrument the setlist was made with.

use crate::image::{Area, Image};
use crate::syx;

/// The file name extension.
pub const EXT: &str = "aesetlist";
/// The first line starts with this.
const MAGIC: &str = "Aerophone Editor setlist";
/// The format version written.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct FileEntry {
    /// The scene (a Temporary Scene image).
    pub scene: Image,
    /// Bank select of the scene it came from.
    pub source: Option<(u8, u8, u8)>,
    /// Differs from `source`.
    pub changed: bool,
    /// "" = none.
    pub song: String,
    /// Performance notes, may have line breaks ("" = none).
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct SetlistFile {
    pub name: String,
    pub entries: Vec<FileEntry>,
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// Notes on one line: line breaks as `\n`, backslashes doubled.
pub fn escape_note(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace('\n', "\\n")
        .replace(['\t', '\r'], " ")
}

/// The other way round.
pub fn unescape_note(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The file for `list`; scenes are addressed with device ID `device`.
pub fn write(list: &SetlistFile, device: u8) -> Vec<u8> {
    let mut s = format!("{MAGIC}\t{VERSION}\nname\t{}\n", clean(&list.name));
    for e in &list.entries {
        let source = e
            .source
            .map_or("-".to_string(), |(m, l, p)| format!("{m},{l},{p}"));
        s += &format!("entry\t{source}\t{}\n", u8::from(e.changed));
        if !e.song.is_empty() {
            s += &format!("song\t{}\n", clean(&e.song));
        }
        if !e.note.trim().is_empty() {
            s += &format!("note\t{}\n", escape_note(e.note.trim()));
        }
        let syx = syx::scene_to_syx(&e.scene, device);
        for msg in syx::split(&syx) {
            s += &format!("syx\t{}\n", hex(&msg));
        }
    }
    s += "end\n";
    s.into_bytes()
}

/// What [`read`] found.
#[derive(Debug, Clone, Default)]
pub struct Read {
    pub list: SetlistFile,
    /// Entries left out because their scene was incomplete.
    pub damaged: usize,
    /// The file ends before its `end` line.
    pub cut_short: bool,
}

/// Read a setlist file.
pub fn read(bytes: &[u8]) -> Result<Read, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r'));
    let first = lines.next().unwrap_or_default();
    let Some(version) = first.strip_prefix(MAGIC) else {
        return Err("That isn't an Aerophone Editor setlist file.".into());
    };
    if version.trim().parse::<u32>().is_err() {
        return Err("That setlist file is damaged (no version).".into());
    }
    let mut out = Read {
        cut_short: true,
        ..Read::default()
    };
    // The entry being read and its scene's SysEx.
    let mut cur: Option<(FileEntry, Vec<u8>)> = None;
    let finish = |cur: &mut Option<(FileEntry, Vec<u8>)>, out: &mut Read| {
        if let Some((mut e, bytes)) = cur.take() {
            match syx::scene_from_syx(&bytes).filter(Image::is_loaded) {
                Some(scene) => {
                    e.scene = scene;
                    out.list.entries.push(e);
                }
                None => out.damaged += 1,
            }
        }
    };
    for line in lines {
        let (key, rest) = line.split_once('\t').unwrap_or((line, ""));
        match key {
            "name" => out.list.name = rest.trim().to_string(),
            "entry" => {
                finish(&mut cur, &mut out);
                let mut f = rest.split('\t');
                let source = f.next().and_then(|s| {
                    let b: Vec<u8> = s.split(',').filter_map(|x| x.parse().ok()).collect();
                    (b.len() == 3).then(|| (b[0], b[1], b[2]))
                });
                let changed = f.next() != Some("0") || source.is_none();
                cur = Some((
                    FileEntry {
                        scene: Image::new(Area::TempScene),
                        source,
                        changed,
                        song: String::new(),
                        note: String::new(),
                    },
                    Vec::new(),
                ));
            }
            "song" => {
                if let Some((e, _)) = &mut cur {
                    e.song = rest.trim().to_string();
                }
            }
            "note" => {
                if let Some((e, _)) = &mut cur {
                    e.note = unescape_note(rest);
                }
            }
            "syx" => {
                // A damaged line leaves the scene incomplete.
                if let (Some((_, bytes)), Some(msg)) = (&mut cur, unhex(rest)) {
                    bytes.extend(msg);
                }
            }
            "end" => {
                out.cut_short = false;
                break;
            }
            _ => {}
        }
    }
    finish(&mut cur, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(name: &str, level: u8) -> Image {
        let mut img = Image::new(Area::TempScene);
        for (a, n) in img.missing_reads() {
            img.apply(a, &vec![level; n as usize]);
        }
        let i = img.index("Perf_common").unwrap();
        img.set_bytes(i, 0, &crate::image::name_bytes(name));
        img
    }

    fn list() -> SetlistFile {
        SetlistFile {
            name: "Friday\tgig".into(),
            entries: vec![
                FileEntry {
                    scene: scene("Solo", 1),
                    source: Some((85, 2, 0)),
                    changed: true,
                    song: "Autumn Leaves – Ä".into(),
                    note: "Intro 8 bars\nKey of F \\ n\tok".into(),
                },
                FileEntry {
                    scene: scene("Pad", 2),
                    source: Some((87, 64, 3)),
                    changed: false,
                    song: String::new(),
                    note: String::new(),
                },
                FileEntry {
                    scene: scene("Mine", 3),
                    source: None,
                    changed: true,
                    song: "Line\nbreak".into(),
                    note: String::new(),
                },
            ],
        }
    }

    #[test]
    fn round_trips() {
        let l = list();
        let bytes = write(&l, 0x10);
        let r = read(&bytes).unwrap();
        assert_eq!((r.damaged, r.cut_short), (0, false));
        assert_eq!(r.list.name, "Friday gig");
        assert_eq!(r.list.entries.len(), 3);
        assert_eq!(r.list.entries[0].note, "Intro 8 bars\nKey of F \\ n ok");
        assert_eq!(r.list.entries[1].note, "");
        for (a, b) in l.entries.iter().zip(&r.list.entries) {
            assert_eq!(a.source, b.source);
            assert_eq!(a.changed, b.changed);
            assert!(a
                .scene
                .blocks
                .iter()
                .zip(&b.scene.blocks)
                .all(|(x, y)| x.data == y.data));
        }
        assert_eq!(r.list.entries[0].song, "Autumn Leaves – Ä");
        assert_eq!(r.list.entries[2].song, "Line break");
        assert_eq!(r.list.entries[1].scene.scene_name().unwrap(), "Pad");
        // Windows line ends (a file passed through a text tool) still read.
        let crlf = String::from_utf8(bytes).unwrap().replace('\n', "\r\n");
        assert_eq!(read(crlf.as_bytes()).unwrap().list.entries.len(), 3);
    }

    #[test]
    fn skips_unknown_lines_and_damaged_entries() {
        let text = String::from_utf8(write(&list(), 0x10)).unwrap();
        // A later version's extra line, and a damaged scene in entry 2.
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        lines.insert(2, "colour\tred".into());
        let second = lines
            .iter()
            .position(|l| l.starts_with("entry\t87"))
            .unwrap();
        lines.remove(second + 3);
        let r = read(lines.join("\n").as_bytes()).unwrap();
        assert_eq!(r.list.entries.len(), 2);
        assert_eq!(r.damaged, 1);
        // Cut short: the entries complete so far.
        let cut = &text[..text.find("entry\t-").unwrap()];
        let r = read(cut.as_bytes()).unwrap();
        assert_eq!((r.list.entries.len(), r.cut_short), (2, true));
    }

    #[test]
    fn rejects_other_files() {
        assert!(read(b"F0 41").is_err());
        assert!(read(&[0xF0, 0x41, 0x10, 0xF7]).is_err());
        assert!(read(b"Aerophone Editor setlist\n").is_err());
    }
}
