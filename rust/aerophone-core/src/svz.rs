//! ZEN-Core tone files (`.svz`), as ZENOLOGY and other ZEN-Core instruments
//! export them, so a tone can be edited in ZENOLOGY and brought back.
//!
//! The file is a small container: a 16-byte header (`SVZa`, a version, a
//! model tag), a table of 16-byte entries (tag, platform, offset, size) and
//! the blocks. Each block starts with (record count, record size, data
//! offset, 0) and a CRC-32 per record, which the instruments check on
//! import. A tone file has three blocks: `DIFa` (constant), `PATa` (the
//! tone, 1632 bytes) and `MDLa` (the tone again plus 416 bytes the AE-30
//! has no parameters for). See ConvertWithMoss's
//! `documentation/design/ZENCORE_FORMAT.md` for the container.
//!
//! The tone record holds the same parameters as the instrument's Temporary
//! Tone, in the same order, as little-endian numbers (the values, not the
//! SysEx encoding). `data/svz_tone.json` maps each parameter to its place;
//! it was worked out on an AE-30 (2026-12-01) by aligning a ZENOLOGY export
//! with the SysEx readout and checking with probe tones. Three minor
//! parameters (Velocity Control, PMT Level Curve, Portamento Curve Type)
//! have no known place: export keeps the template's values for them, and
//! import leaves the instrument's.
//!
//! ZENOLOGY's `.bin` tone export is a bank of 128 tones (see [`write_bank`]
//! and `bank_tones`); the unused slots hold ZENOLOGY's "INITIAL TONE"
//! (`data/zenology_blank_slot.bin`, taken from a ZENOLOGY export), and
//! tones written into a bank are based on it rather than on the `.svz`
//! template, so what the AE-30 has no parameters for gets ZENOLOGY's
//! defaults.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::image::{Area, Image};

/// A tone file whose tone bytes are replaced on export (from a ZENOLOGY
/// export, renamed "INIT TONE").
const TEMPLATE: &[u8] = include_bytes!("../data/svz_template.svz");
const MAP_JSON: &str = include_str!("../data/svz_tone.json");

#[derive(Debug, Deserialize)]
struct Field {
    block: String,
    off: u32,
    pos: usize,
    w: usize,
    signed: bool,
}

#[derive(Debug, Deserialize)]
struct MfxRule {
    pos: usize,
    stride: usize,
    count: usize,
}

#[derive(Debug, Deserialize)]
struct Map {
    record_size: usize,
    mfx_params: MfxRule,
    fields: Vec<Field>,
}

fn map() -> &'static Map {
    static MAP: OnceLock<Map> = OnceLock::new();
    MAP.get_or_init(|| serde_json::from_str(MAP_JSON).expect("svz_tone.json"))
}

/// One block of the container.
#[derive(Debug, Clone, Copy)]
struct Section {
    tag: [u8; 4],
    /// Where the block starts in the file.
    off: usize,
    count: usize,
    unit: usize,
    /// Where its records start, relative to `off`.
    data: usize,
}

impl Section {
    fn record(&self, i: usize) -> std::ops::Range<usize> {
        let start = self.off + self.data + i * self.unit;
        start..start + self.unit
    }

    /// The CRC-32 of record `i` is stored here (fixed blocks of a `.svz`).
    fn crc_at(&self, i: usize) -> Option<usize> {
        (self.data == 16 + 4 * self.count).then_some(self.off + 16 + 4 * i)
    }
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

fn sections(b: &[u8]) -> Result<Vec<Section>, String> {
    if b.get(..4) != Some(b"SVZa") {
        return Err("not a ZEN-Core .svz file".into());
    }
    let mut out = Vec::new();
    let mut i = 16;
    let mut first = usize::MAX;
    while i < first && i + 16 <= b.len() {
        let tag: [u8; 4] = b[i..i + 4].try_into().unwrap();
        let off = u32_at(b, i + 8).ok_or("short file")?;
        first = first.min(off);
        let count = u32_at(b, off).ok_or("short file")?;
        let unit = u32_at(b, off + 4).ok_or("short file")?;
        let data = u32_at(b, off + 8).ok_or("short file")?;
        let s = Section {
            tag,
            off,
            count,
            unit,
            data,
        };
        if unit > 0 && s.record(count.saturating_sub(1)).end > b.len() {
            return Err("the file is cut short".into());
        }
        out.push(s);
        i += 16;
    }
    Ok(out)
}

fn section(secs: &[Section], tag: &[u8; 4]) -> Option<Section> {
    secs.iter().find(|s| &s.tag == tag).copied()
}

/// The tone records in a ZEN-Core file: a `.svz` (its first `PATa`
/// record, and how many it holds) or a ZENOLOGY `.bin` (every tone of the
/// bank in an `EXTa` block).
fn tone_records(b: &[u8]) -> Result<(Vec<Vec<u8>>, usize), String> {
    let secs = sections(b)?;
    if let Some(ext) = section(&secs, b"EXTa") {
        let tones = bank_tones(b, ext)?;
        let n = tones.len();
        return Ok((tones, n));
    }
    let pat = section(&secs, b"PATa").ok_or("the file has no tone in it")?;
    if pat.count == 0 || pat.unit < map().record_size {
        return Err("the file has no tone in it".into());
    }
    let rec = &b[pat.record(0)];
    if let Some(at) = pat.crc_at(0) {
        if u32_at(b, at) != Some(crc32(rec) as usize) {
            return Err("the tone in the file is damaged (checksum)".into());
        }
    }
    Ok((vec![rec.to_vec()], pat.count))
}

/// The first tone in a ZEN-Core file and how many tones it holds.
fn tone_record(b: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let (mut recs, count) = tone_records(b)?;
    Ok((recs.swap_remove(0), count))
}

/// The name ZENOLOGY gives the unused slots of a bank.
const BLANK: &[u8] = b"INITIAL TONE    ";
/// An unused slot of a ZENOLOGY bank, as ZENOLOGY writes it (16-byte
/// prefix, the INITIAL TONE record, the rest of the slot).
const BLANK_SLOT: &[u8] = include_bytes!("../data/zenology_blank_slot.bin");
/// How many tones a ZENOLOGY `.bin` bank holds.
pub const BANK_TONES: usize = 128;
/// The bank's header after its `SVDx` magic: header size, slot size, slot
/// count, then 2 and zeros (as ZENOLOGY writes it).
const BANK_HEAD: [u32; 7] = [32, BLANK_SLOT.len() as u32, BANK_TONES as u32, 2, 0, 0, 0];

/// A ZENOLOGY `.bin` export: an `EXTa` block whose one chunk is
/// `RC001` + flag + u32 size + padding to 0x20, then a zlib stream of an
/// `SVDx` bank: a 32-byte header (magic, header size, slot size, slot
/// count) and slots of a 16-byte prefix followed by the tone record. An
/// exported tone sits in a bank of 128 whose other slots are blank. The
/// block's entry ends with the CRC-32 of the zlib stream (not checked here).
fn bank_tones(b: &[u8], ext: Section) -> Result<Vec<Vec<u8>>, String> {
    let bad = || "the ZENOLOGY file isn't in a known form".to_string();
    let chunk = ext.off + u32_at(b, ext.off + 16 + 4).ok_or_else(bad)?;
    let zipped = b.get(chunk + 0x20..).ok_or_else(bad)?;
    let bank = miniz_oxide::inflate::decompress_to_vec_zlib(zipped)
        .map_err(|_| "the ZENOLOGY file is damaged".to_string())?;
    if bank.get(..4) != Some(b"SVDx") {
        return Err(bad());
    }
    let head = u32_at(&bank, 4).ok_or_else(bad)?;
    let size = u32_at(&bank, 8).ok_or_else(bad)?;
    let count = u32_at(&bank, 12).ok_or_else(bad)?;
    let need = map().record_size;
    if size < 16 + need {
        return Err(bad());
    }
    let tones: Vec<Vec<u8>> = (0..count)
        .filter_map(|k| bank.get(head + k * size + 16..head + k * size + 16 + need))
        .filter(|t| &t[..16] != BLANK)
        .map(<[u8]>::to_vec)
        .collect();
    if tones.is_empty() {
        return Err("the ZENOLOGY file holds no tone".into());
    }
    Ok(tones)
}

/// A ZENOLOGY `.bin` tone bank holding `tones` (loaded tone images) in its
/// first slots, the rest blank, as ZENOLOGY's own export writes it; it
/// imports in ZENOLOGY (and other ZEN-Core instruments) as a bank. Only the
/// first [`BANK_TONES`] tones fit; any more are left out.
pub fn write_bank(tones: &[&Image]) -> Vec<u8> {
    let mut bank = b"SVDx".to_vec();
    for v in BANK_HEAD {
        bank.extend(v.to_le_bytes());
    }
    for k in 0..BANK_TONES {
        let start = bank.len();
        bank.extend_from_slice(BLANK_SLOT);
        if let Some(tone) = tones.get(k) {
            // On ZENOLOGY's INITIAL TONE: what the AE-30 has no
            // parameters for gets ZENOLOGY's defaults.
            let rec = record(&BLANK_SLOT[16..16 + map().record_size], tone);
            bank[start + 16..start + 16 + rec.len()].copy_from_slice(&rec);
        }
    }
    let zipped = miniz_oxide::deflate::compress_to_vec_zlib(&bank, 6);
    let mut chunk = b"RC001\x01\0\0".to_vec();
    chunk.extend((bank.len() as u32).to_le_bytes());
    chunk.resize(0x20, 0);
    let chunk_len = (chunk.len() + zipped.len()) as u32;
    let mut f = b"SVZa\x01\0RC001\x01\0\0\0\0".to_vec();
    // The table: one entry (tag, platform, offset, size).
    f.extend(b"EXTaZCOR");
    f.extend(32u32.to_le_bytes());
    f.extend((32 + chunk_len).to_le_bytes());
    // The block: (count, unit, data offset, 0), then its one chunk
    // (count, offset, size, CRC-32 of the zlib stream).
    for v in [1u32, 0, 32, 0, 1, 32, chunk_len, crc32(&zipped)] {
        f.extend(v.to_le_bytes());
    }
    f.extend(chunk);
    f.extend(zipped);
    f
}

/// Every tone in a ZEN-Core file (a `.svz` or a ZENOLOGY `.bin` bank), each
/// read into a blank Temporary Tone 1 image (see [`read_into`]).
pub fn read_all(b: &[u8]) -> Result<Vec<Image>, String> {
    let (recs, _) = tone_records(b)?;
    Ok(recs
        .iter()
        .map(|rec| {
            let mut img = blank_tone(1);
            set_from_record(&mut img, rec);
            img
        })
        .collect())
}

fn read_field(rec: &[u8], pos: usize, w: usize, signed: bool) -> i32 {
    match (w, signed) {
        (1, false) => i32::from(rec[pos]),
        (1, true) => i32::from(rec[pos] as i8),
        (_, false) => i32::from(u16::from_le_bytes([rec[pos], rec[pos + 1]])),
        (_, true) => i32::from(i16::from_le_bytes([rec[pos], rec[pos + 1]])),
    }
}

fn write_field(rec: &mut [u8], pos: usize, w: usize, value: i32) {
    if w == 1 {
        rec[pos] = value as u8;
    } else {
        rec[pos..pos + 2].copy_from_slice(&(value as u16).to_le_bytes());
    }
}

/// The MFX parameters whose meaning depends on the effect type, by slot.
fn mfx_slots(img: &Image) -> Option<(usize, Vec<&'static crate::Param>)> {
    let i = img.index("PCMEX_mfx")?;
    let table = img.blocks[i].table;
    let slots = (0..map().mfx_params.count)
        .filter_map(|k| {
            let off = 16 + 4 * k as u32;
            table.params.iter().find(|p| p.generic && p.off == off)
        })
        .collect();
    Some((i, slots))
}

/// The tone's name in a `.svz` file.
pub fn tone_name(b: &[u8]) -> Result<String, String> {
    let (rec, _) = tone_record(b)?;
    Ok(crate::image::ascii(&rec[..16]))
}

/// Set `tone` (a loaded tone image) to the first tone in `b`, a `.svz` or
/// a ZENOLOGY `.bin`.
/// Parameters the file has no place for keep their values. Returns the
/// tone's name and how many tones the file holds.
pub fn read_into(tone: &mut Image, b: &[u8]) -> Result<(String, usize), String> {
    let (rec, count) = tone_record(b)?;
    set_from_record(tone, &rec);
    Ok((crate::image::ascii(&rec[..16]), count))
}

/// Set the parameters of `tone` that the tone record has a place for.
fn set_from_record(tone: &mut Image, rec: &[u8]) {
    for f in &map().fields {
        let Some(i) = tone.index(&f.block) else {
            continue;
        };
        let Some(p) = tone.blocks[i].table.at(f.off) else {
            continue;
        };
        let v = read_field(rec, f.pos, f.w, f.signed);
        tone.set(i, p, v);
    }
    if let Some((i, slots)) = mfx_slots(tone) {
        let rule = &map().mfx_params;
        for (k, p) in slots.into_iter().enumerate() {
            let v = read_field(rec, rule.pos + rule.stride * k, 2, true);
            tone.set(i, p, v);
        }
    }
}

/// `base` (a tone record) with the values of `tone` (a loaded tone image)
/// in it.
fn record(base: &[u8], tone: &Image) -> Vec<u8> {
    let mut rec = base.to_vec();
    for f in &map().fields {
        let Some(b) = tone.block(&f.block) else {
            continue;
        };
        let Some(v) = b.table.at(f.off).and_then(|p| p.get(&b.data)) else {
            continue;
        };
        write_field(&mut rec, f.pos, f.w, v);
    }
    if let Some((i, slots)) = mfx_slots(tone) {
        let rule = &map().mfx_params;
        let data = &tone.blocks[i].data;
        for (k, p) in slots.into_iter().enumerate() {
            if let Some(v) = p.get(data) {
                write_field(&mut rec, rule.pos + rule.stride * k, 2, v);
            }
        }
    }
    rec
}

/// A `.svz` file holding `tone` (a loaded tone image).
pub fn write(tone: &Image) -> Vec<u8> {
    let mut out = TEMPLATE.to_vec();
    let secs = sections(&out).expect("template");
    let pat = section(&secs, b"PATa").expect("template PATa");
    let rec = record(&TEMPLATE[pat.record(0)], tone);
    // PATa holds the tone; MDLa holds it again, followed by its own bytes.
    for s in &secs {
        if &s.tag == b"PATa" || &s.tag == b"MDLa" {
            let r = s.record(0);
            out[r.start..r.start + rec.len()].copy_from_slice(&rec);
        }
        if let Some(at) = s.crc_at(0) {
            let crc = crc32(&out[s.record(0)]);
            out[at..at + 4].copy_from_slice(&crc.to_le_bytes());
        }
    }
    out
}

/// A tone image with every block loaded (zeros), to read a file into.
pub fn blank_tone(part: u8) -> Image {
    let mut img = Image::new(Area::TempTone(part));
    let blocks: Vec<_> = img.blocks.iter().map(|b| (b.addr, b.data.len())).collect();
    for (at, len) in blocks {
        img.apply(at, &vec![0; len]);
    }
    img
}

/// CRC-32 (IEEE, as zlib computes it).
fn crc32(data: &[u8]) -> u32 {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, &b| {
        t[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(img: &Image, block: &str, name: &str) -> i32 {
        let b = img.block(block).unwrap();
        b.value(b.table.named(name).unwrap()).unwrap()
    }

    #[test]
    fn crc_matches_zlib() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn template_is_a_valid_tone_file() {
        assert_eq!(tone_name(TEMPLATE).unwrap(), "INIT TONE");
    }

    #[test]
    fn reads_values_from_a_zenology_export() {
        // The template is a ZENOLOGY export ("Darkness", renamed); these
        // values are what the AE-30 showed after importing that file.
        let mut img = blank_tone(1);
        let (name, count) = read_into(&mut img, TEMPLATE).unwrap();
        assert_eq!((name.as_str(), count), ("INIT TONE", 1));
        assert_eq!(value(&img, "PCMEX_common", "Category"), 42);
        assert_eq!(value(&img, "PCMEX_common", "Level"), 50);
        assert_eq!(value(&img, "PCMEX_common", "Portamento Time"), 73);
        assert_eq!(value(&img, "PCMEX_ptl_1", "TVF Cutoff Frequency"), 549);
        assert_eq!(value(&img, "PCMEX_ptl_1", "Wave Number L"), 427);
        assert_eq!(value(&img, "PCMEX_ptl_1", "Pan"), -64);
        assert_eq!(value(&img, "PCMEX_mfx", "MFX Type"), 37);
        let mfx = img.block("PCMEX_mfx").unwrap();
        let delay = mfx.table.params.iter().find(|p| p.generic).unwrap();
        assert_eq!(mfx.value(delay), Some(0)); // Delay L sync switch
        let msec = mfx
            .table
            .params
            .iter()
            .find(|p| p.generic && p.off == 20)
            .unwrap();
        assert_eq!(mfx.value(msec), Some(500));
    }

    #[test]
    fn round_trips() {
        let mut img = blank_tone(2);
        read_into(&mut img, TEMPLATE).unwrap();
        let file = write(&img);
        assert_eq!(file, TEMPLATE, "reading and writing back changes nothing");
        // A changed value ends up in the file, with valid checksums.
        let i = img.index("PCMEX_ptl_3").unwrap();
        let p = img.blocks[i].table.named("TVF Cutoff Frequency").unwrap();
        img.set(i, p, 777);
        let i = img.index("PCMEX_common").unwrap();
        img.set_bytes(i, 0, &crate::image::name_bytes("Round Trip"));
        let file = write(&img);
        assert_eq!(tone_name(&file).unwrap(), "Round Trip");
        let mut back = blank_tone(1);
        read_into(&mut back, &file).unwrap();
        assert_eq!(value(&back, "PCMEX_ptl_3", "TVF Cutoff Frequency"), 777);
    }

    /// A ZENOLOGY `.bin` export holding `tone` in a bank of `slots`.
    fn zenology_bin(tone: &[u8], slots: usize) -> Vec<u8> {
        const SLOT: usize = 23168;
        let mut bank = b"SVDx".to_vec();
        for v in [32u32, SLOT as u32, slots as u32, 2, 0, 0, 0] {
            bank.extend(v.to_le_bytes());
        }
        for k in 0..slots {
            let mut slot = vec![0u8; SLOT];
            slot[16..16 + 16].copy_from_slice(BLANK);
            if k == 0 {
                slot[16..16 + tone.len()].copy_from_slice(tone);
            }
            bank.extend(slot);
        }
        let zipped = miniz_oxide::deflate::compress_to_vec_zlib(&bank, 6);
        let mut chunk = b"RC001\x01\0\0".to_vec();
        chunk.extend((bank.len() as u32).to_le_bytes());
        chunk.resize(0x20, 0);
        chunk.extend(zipped);
        let mut f = b"SVZa\x01\0RC001\x01\0\0\0\0".to_vec();
        f.extend(b"EXTaZCOR");
        f.extend(32u32.to_le_bytes());
        f.extend((32 + chunk.len() as u32).to_le_bytes());
        for v in [1u32, 0, 32, 0, 1, 32, chunk.len() as u32, 0] {
            f.extend(v.to_le_bytes());
        }
        f.extend(chunk);
        f
    }

    #[test]
    fn reads_a_zenology_bin_bank() {
        let secs = sections(TEMPLATE).unwrap();
        let pat = section(&secs, b"PATa").unwrap();
        let mut tone = TEMPLATE[pat.record(0)].to_vec();
        tone[..16].copy_from_slice(b"Hard Lead       ");
        let file = zenology_bin(&tone, 128);
        assert_eq!(tone_name(&file).unwrap(), "Hard Lead");
        let mut img = blank_tone(1);
        let (name, count) = read_into(&mut img, &file).unwrap();
        assert_eq!((name.as_str(), count), ("Hard Lead", 1));
        assert_eq!(value(&img, "PCMEX_ptl_1", "TVF Cutoff Frequency"), 549);
        // A bank of blank slots only has no tone to import.
        let empty = zenology_bin(BLANK, 4);
        assert!(tone_name(&empty).is_err());
    }

    /// `n` different tones: named, with a cutoff and an MFX value each.
    fn tones(n: usize) -> Vec<Image> {
        (0..n)
            .map(|k| {
                let mut img = blank_tone(1);
                read_into(&mut img, TEMPLATE).unwrap();
                let i = img.index("PCMEX_common").unwrap();
                img.set_bytes(i, 0, &crate::image::name_bytes(&format!("Tone {k}")));
                let i = img.index("PCMEX_ptl_1").unwrap();
                let p = img.blocks[i].table.named("TVF Cutoff Frequency").unwrap();
                img.set(i, p, 100 + k as i32);
                img
            })
            .collect()
    }

    #[test]
    fn writes_a_zenology_bank() {
        let tones = tones(5);
        let refs: Vec<&Image> = tones.iter().collect();
        let file = write_bank(&refs);
        let back = read_all(&file).unwrap();
        assert_eq!(back.len(), 5);
        for (k, (a, b)) in tones.iter().zip(&back).enumerate() {
            assert_eq!(b.scene_name().unwrap(), format!("Tone {k}"));
            assert_eq!(
                value(b, "PCMEX_ptl_1", "TVF Cutoff Frequency"),
                100 + k as i32
            );
            // Every parameter with a place in the record comes back.
            assert_eq!(write(a), write(b));
        }
        // The single-tone reader sees the first and the count.
        let mut img = blank_tone(2);
        assert_eq!(read_into(&mut img, &file).unwrap(), ("Tone 0".into(), 5));
        // The block's CRC-32 is that of the zlib stream; sizes add up.
        let secs = sections(&file).unwrap();
        let ext = section(&secs, b"EXTa").unwrap();
        let size = u32_at(&file, 16 + 12).unwrap();
        assert_eq!(32 + size, file.len());
        let chunk_len = u32_at(&file, ext.off + 16 + 8).unwrap();
        assert_eq!(ext.off + 32 + chunk_len, file.len());
        let crc = u32_at(&file, ext.off + 16 + 12).unwrap();
        assert_eq!(crc, crc32(&file[ext.off + 32 + 0x20..]) as usize);
        let bank = miniz_oxide::inflate::decompress_to_vec_zlib(&file[ext.off + 64..]).unwrap();
        assert_eq!(u32_at(&file, ext.off + 32 + 8), Some(bank.len()));
        assert_eq!(bank.len(), 32 + BANK_TONES * BLANK_SLOT.len());
        // Unused slots are ZENOLOGY's blank ones.
        assert_eq!(&bank[bank.len() - BLANK_SLOT.len()..], BLANK_SLOT);
    }

    #[test]
    fn a_bank_holds_128_tones() {
        let tones = tones(130);
        let refs: Vec<&Image> = tones.iter().collect();
        let back = read_all(&write_bank(&refs)).unwrap();
        assert_eq!(back.len(), BANK_TONES);
        assert_eq!(back[127].scene_name().unwrap(), "Tone 127");
    }

    /// Compare with a real ZENOLOGY export (`AE30_ZENOLOGY_BIN=file.bin
    /// cargo test -p aerophone-core -- --ignored zenology_file`): the bank
    /// written from its tone differs only in bytes no AE-30 parameter is
    /// known for (2026-12-28, a one-tone export made in ZENOLOGY: 2 bytes
    /// of the record at 0x94, and 2 in the rest of the slot).
    #[test]
    #[ignore]
    fn matches_a_zenology_file() {
        let path = std::env::var("AE30_ZENOLOGY_BIN").expect("AE30_ZENOLOGY_BIN");
        let real = std::fs::read(path).unwrap();
        let tones = read_all(&real).unwrap();
        let refs: Vec<&Image> = tones.iter().collect();
        let ours = write_bank(&refs);
        assert_eq!(
            ours[..64],
            real[..64]
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    // Sizes and CRC depend on the compression.
                    if (28..32).contains(&i) || (56..64).contains(&i) {
                        ours[i]
                    } else {
                        b
                    }
                })
                .collect::<Vec<u8>>()[..]
        );
        let unzip = |f: &[u8]| miniz_oxide::inflate::decompress_to_vec_zlib(&f[96..]).unwrap();
        let (a, b) = (unzip(&ours), unzip(&real));
        assert_eq!(a.len(), b.len());
        let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        eprintln!(
            "{} bytes differ: {:?}",
            diff.len(),
            &diff[..diff.len().min(40)]
        );
        assert!(diff.len() <= 8);
        assert_eq!(read_all(&ours).unwrap().len(), tones.len());
    }

    #[test]
    fn rejects_other_files() {
        assert!(tone_name(b"MThd....").is_err());
        // A changed byte inside the tone record fails its checksum.
        let mut bad = TEMPLATE.to_vec();
        bad[0x74 + 20 + 100] ^= 0xFF;
        assert!(tone_name(&bad).is_err());
    }
}
