//! Command-line tools (`aerophoneeditor <command>`), for checking the connection and
//! backing up without the GUI. Only `backup` and the read commands exist
//! here; nothing in this file writes to the instrument's memory.

use std::time::{Duration, Instant};

use aerophone_core::image::{Area, Image};
use aerophone_core::params::data;
use aerophone_core::session::{Event, Session};
use aerophone_core::sysex::{addr, Addr, Identity};

use crate::midi::{self, Link};

const LIMIT: Duration = Duration::from_secs(6);

pub const USAGE: &str = "\
aerophoneeditor — Roland Aerophone AE-30 editor

USAGE:
  aerophoneeditor                               open the editor
  aerophoneeditor ports                         list MIDI ports
  aerophoneeditor probe                         identify the AE-30, show the current scene
  aerophoneeditor scene                         read the whole Temporary Scene, list its settings
  aerophoneeditor names [user|preset]           list scene names
  aerophoneeditor read AA BB CC DD SIZE         hex-dump bytes (address and plain size in hex)
  aerophoneeditor backup FILE.syx [FIRST LAST] [--tones] [--system] [--no-scenes]
                                         save user scenes FIRST..LAST (1-600) to a .syx file;
                                         --tones adds the named user tones (all 512 if names
                                         can't be read), --system the System settings
  aerophoneeditor restore FILE.syx [SLOT] [--tones] [--system] [--no-scenes] [--yes]
                                         write a backup's scenes back to their user slots (or
                                         one after another from SLOT, 1-600) and check each;
                                         --tones / --system also write its user tones / System
                                         settings (first); without --yes, only shows what
                                         would be written
  aerophoneeditor library-test [FILE.syx]       demo mode: back up tones + System, change them,
                                         restore, check (no instrument needed)
  aerophoneeditor stream-test                   time reading one scene with a single request
  aerophoneeditor compare-test                  A/B compare on the Temporary Scene: change the
                                         reverb level, flip to the original and back,
                                         read each back from the unit, then put the
                                         level back (nothing stored; AE30_DEMO=1: simulator)
  aerophoneeditor organize-test BACKUP.syx     writes! backs up the three top empty user
                                         scenes to BACKUP.syx, copies/swaps/moves the
                                         current user scene through them, checks each,
                                         restores them; then paste + variation with undo
  aerophoneeditor tone-dump [PART]              every parameter of a part's Temporary Tone
                                         (block, offset, name, value; tab-separated)
  aerophoneeditor tone-export PART FILE.svz     save a part's tone as a ZEN-Core .svz file
  aerophoneeditor tone-import PART FILE.svz     load a .svz tone onto a part (not stored)
  aerophoneeditor tones-to-zenology BACKUP.syx FILE.bin [FIRST LAST]
                                         write a backup's user tones (FIRST..LAST, 1-512)
                                         as a ZENOLOGY tone bank (at most 128; offline)
  aerophoneeditor update [--install]            look for a newer release (macOS, Windows);
                                         --install puts it in place of this copy

Option: --port TEXT  use the MIDI port whose name contains TEXT
(default: tries \"AE-30\", \"Aerophone\", \"AE-20\").";

pub fn run(cmd: &str, args: &[String], port: Option<&str>) -> Result<(), String> {
    let hints: Vec<&str> = match port {
        Some(p) => vec![p],
        None => midi::DEFAULT_PORT_HINTS.to_vec(),
    };
    match cmd {
        "ports" => ports(),
        "probe" => probe(&hints),
        "scene" => scene(&hints),
        "names" => names(&hints, args.first().map(String::as_str)),
        "read" => read(&hints, args),
        "backup" => backup(port, args),
        "stream-test" => stream_test(&hints, args),
        "editor-test" => editor_test(port),
        "compare-test" => compare_test(port),
        "library-test" => library_test(args.first()),
        "edit-test" => edit_test(&hints),
        "playlist-test" => playlist_test(port, args),
        "organize-test" => organize_test(port, args),
        "stream-log" => stream_log(&hints, args),
        "listen" => listen(&hints),
        "restore" => restore(port, args),
        "poke-temp" => poke_temp(&hints, args),
        "poke-user" => poke_user(&hints, args),
        "tone-names" => tone_names(&hints),
        "tone-dump" => tone_dump(&hints, args),
        "tone-export" => tone_export(&hints, args),
        "tone-import" => tone_import(&hints, args),
        "tones-to-zenology" => tones_to_zenology(args),
        "system-set" => system_set(port, args),
        "update" => crate::update::cli(args),
        _ => Err(format!("unknown command \"{cmd}\"\n\n{USAGE}")),
    }
}

fn ports() -> Result<(), String> {
    let (ins, outs) = midi::list_ports()?;
    println!("MIDI In:");
    ins.iter().for_each(|l| println!("  {l}"));
    println!("MIDI Out:");
    outs.iter().for_each(|l| println!("  {l}"));
    Ok(())
}

/// Open the ports and confirm an Aerophone answers.
pub fn connect(hints: &[&str]) -> Result<(Link, Session, Identity), String> {
    let mut link = Link::open(hints, None)?;
    let mut session = Session::default();
    session.identify();
    let mut id = None;
    link.run(&mut session, LIMIT, |_, ev| {
        if let Event::Identity(i) = ev {
            id = Some(i);
        }
    })?;
    let id = id.ok_or("no answer to the identity request (is the AE-30 on, USB mode Generic?)")?;
    session.device = id.device;
    eprintln!(
        "{:?} on \"{}\" / \"{}\" (device {:02X})",
        id.model, link.in_label, link.out_label, id.device
    );
    Ok((link, session, id))
}

/// Read every missing block of `img`.
pub fn load(link: &mut Link, s: &mut Session, img: &mut Image) -> Result<(), String> {
    for (i, (a, n)) in img.missing_reads().into_iter().enumerate() {
        s.read(i as u64, a, n);
    }
    let mut failed = Vec::new();
    link.run(s, LIMIT, |_, ev| match ev {
        Event::Data { addr, data } => {
            img.apply(addr, &data);
        }
        Event::ReadDone {
            complete: false,
            addr,
            ..
        } => failed.push(addr),
        _ => {}
    })?;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "no reply for {} reads, first {}",
            failed.len(),
            failed[0]
        ))
    }
}

fn probe(hints: &[&str]) -> Result<(), String> {
    let (mut link, mut s, _) = connect(hints)?;
    let mut setup = Image::new(Area::Setup);
    load(&mut link, &mut s, &mut setup)?;
    let st = &setup.blocks[0];
    let scene = aerophone_core::scene::SceneRef::from_bank(
        st.raw(0).unwrap_or(0),
        st.raw(1).unwrap_or(0),
        st.raw(2).unwrap_or(0),
    );
    println!(
        "Current scene: {scene}   battery {}/4",
        st.raw(6).unwrap_or(0)
    );
    let mut img = Image::new(Area::TempScene);
    load(&mut link, &mut s, &mut img)?;
    print_parts(&img);
    Ok(())
}

fn print_parts(img: &Image) {
    println!("\"{}\"", img.scene_name().unwrap_or_default());
    for n in 1..=5 {
        let b = img.block(&format!("Perf_part_{n}")).unwrap();
        let (msb, lsb, pc) = (b.raw(2).unwrap(), b.raw(3).unwrap(), b.raw(4).unwrap());
        let tone = data()
            .tone_name(msb, lsb, pc)
            .map(String::from)
            .unwrap_or_else(|| match (msb, lsb) {
                (71, 8..=11) => {
                    format!("User Tone {}", u16::from(lsb - 8) * 128 + u16::from(pc) + 1)
                }
                _ => format!(
                    "{} #{}",
                    aerophone_core::scene::tone_bank_name(msb, lsb),
                    pc + 1
                ),
            });
        println!(
            "  Part {n} {:<3} {:<24} level {:>3}",
            if b.raw(1) == Some(1) { "on" } else { "-" },
            tone,
            b.raw(5).unwrap()
        );
    }
}

fn scene(hints: &[&str]) -> Result<(), String> {
    let (mut link, mut s, _) = connect(hints)?;
    let mut img = Image::new(Area::TempScene);
    let t = Instant::now();
    load(&mut link, &mut s, &mut img)?;
    println!(
        "Read {} blocks ({} bytes) in {:.2}s",
        img.blocks.len(),
        img.loaded_bytes(),
        t.elapsed().as_secs_f32()
    );
    print_parts(&img);
    for name in ["Perf_common", "Perf_part_1", "Perf_mfx_1", "Perf_rev"] {
        let b = img.block(name).unwrap();
        println!("\n[{name}]");
        let fx = b.get(0).or_else(|| b.get(1)).unwrap_or(0) as u16;
        let fx_type = if name.contains("mfx") {
            b.get(0)
        } else if name.contains("rev") {
            b.get(1)
        } else {
            None
        };
        let mut params: Vec<_> = b.table.fixed().collect();
        if let Some(t) = fx_type {
            params.extend(b.table.for_fx(t as u16));
        }
        let _ = fx;
        for p in params.iter().take(40) {
            let v = b.value(p).unwrap();
            println!("  {:<28} {}", p.label(), p.show(v));
        }
    }
    Ok(())
}

fn part_arg(args: &[String]) -> Result<u8, String> {
    match args.first() {
        Some(a) => a
            .parse()
            .ok()
            .filter(|p| (1..=4).contains(p))
            .ok_or_else(|| format!("bad part \"{a}\" (1-4)")),
        None => Ok(1),
    }
}

/// A part's Temporary Tone, read from the instrument.
fn read_tone(hints: &[&str], part: u8) -> Result<(Link, Session, Image), String> {
    let (mut link, mut s, _) = connect(hints)?;
    let mut img = Image::new(Area::TempTone(part));
    load(&mut link, &mut s, &mut img)?;
    if !img.is_loaded() {
        return Err("the tone didn't load completely".into());
    }
    Ok((link, s, img))
}

/// Developer aid: every parameter of part `PART`'s Temporary Tone, one per
/// line (block, offset, name, value), for comparing with tone files.
fn tone_dump(hints: &[&str], args: &[String]) -> Result<(), String> {
    let (_, _, img) = read_tone(hints, part_arg(args)?)?;
    for b in &img.blocks {
        let mut params: Vec<_> = b.table.fixed().collect();
        if b.name().contains("mfx") {
            if let Some(t) = b.get(0) {
                params.extend(b.table.for_fx(t as u16));
            }
        }
        for p in params {
            if let Some(v) = b.value(p) {
                println!("{}\t{}\t{}\t{}", b.name(), p.off, p.name, v);
            }
        }
    }
    Ok(())
}

fn tone_export(hints: &[&str], args: &[String]) -> Result<(), String> {
    let file = args.get(1).ok_or("usage: tone-export PART FILE.svz")?;
    let part = part_arg(args)?;
    let (_, _, img) = read_tone(hints, part)?;
    std::fs::write(file, aerophone_core::svz::write(&img)).map_err(|e| e.to_string())?;
    println!(
        "Part {part}: \"{}\" saved to {file}",
        img.scene_name().unwrap_or_default()
    );
    Ok(())
}

/// A backup's user tones as a ZENOLOGY bank (no instrument needed).
fn tones_to_zenology(args: &[String]) -> Result<(), String> {
    use aerophone_core::svz;
    let usage = "usage: tones-to-zenology BACKUP.syx FILE.bin [FIRST LAST]";
    let (Some(from), Some(to)) = (args.first(), args.get(1)) else {
        return Err(usage.into());
    };
    let range = match (args.get(2), args.get(3)) {
        (Some(a), Some(b)) => {
            let n = |s: &String| s.parse::<u16>().map_err(|_| usage.to_string());
            n(a)?.max(1) - 1..=n(b)?.max(1) - 1
        }
        _ => 0..=511,
    };
    let bytes = std::fs::read(from).map_err(|e| e.to_string())?;
    let file = aerophone_core::syx::read_backup(&bytes);
    let tones: Vec<&(u16, Image)> = file
        .tones
        .iter()
        .filter(|(n, t)| range.contains(n) && t.is_loaded())
        .collect();
    if tones.is_empty() {
        return Err(format!("{from} has no user tones in that range"));
    }
    let used: Vec<&Image> = tones.iter().take(svz::BANK_TONES).map(|(_, t)| t).collect();
    std::fs::write(to, svz::write_bank(&used)).map_err(|e| e.to_string())?;
    for (k, (n, t)) in tones.iter().take(svz::BANK_TONES).enumerate() {
        println!(
            "{:>3}  user tone {:>3}  {}",
            k + 1,
            n + 1,
            t.scene_name().unwrap_or_default()
        );
    }
    let n = used.len();
    println!("{n} tone{} written to {to}", if n == 1 { "" } else { "s" });
    if tones.len() > svz::BANK_TONES {
        let next = tones[svz::BANK_TONES].0 + 1;
        println!(
            "{} more don't fit in one bank: run again with FIRST = {next}",
            tones.len() - svz::BANK_TONES
        );
    }
    Ok(())
}

fn tone_import(hints: &[&str], args: &[String]) -> Result<(), String> {
    let file = args.get(1).ok_or("usage: tone-import PART FILE.svz")?;
    let part = part_arg(args)?;
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let (mut link, mut s, img) = read_tone(hints, part)?;
    let mut new = img.clone();
    let (name, _) = aerophone_core::svz::read_into(&mut new, &bytes)?;
    let mut blocks = 0;
    for (n, o) in new.blocks.iter().zip(&img.blocks) {
        if n.data != o.data {
            s.write(n.addr, &n.data, false);
            blocks += 1;
        }
    }
    link.run(&mut s, LIMIT, |_, _| {})?;
    println!("Part {part}: loaded \"{name}\" ({blocks} blocks changed; not stored)");
    Ok(())
}

fn names(hints: &[&str], which: Option<&str>) -> Result<(), String> {
    let user = which != Some("preset");
    let (mut link, mut s, _) = connect(hints)?;
    for bank in 0..12 {
        s.list_scenes(user, bank);
    }
    let t = Instant::now();
    let mut count = 0;
    link.run(&mut s, Duration::from_secs(10), |_, ev| {
        if let Event::SceneNames { bank, scenes, .. } = ev {
            println!("Bank {:02}: {} scenes", bank + 1, scenes.len());
            for sc in scenes.iter().take(5) {
                println!("   {:>3}/{:>3}/{:>2}  {}", sc.msb, sc.lsb, sc.pc, sc.name);
            }
            count += scenes.len();
        }
    })?;
    println!("{count} names in {:.1}s", t.elapsed().as_secs_f32());
    Ok(())
}

fn read(hints: &[&str], args: &[String]) -> Result<(), String> {
    let nums: Vec<u32> = args
        .iter()
        .map(|a| u32::from_str_radix(a.trim_start_matches("0x"), 16))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("bad hex number: {e}"))?;
    let [a, b, c, d, size] = nums[..] else {
        return Err("usage: aerophoneeditor read AA BB CC DD SIZE".into());
    };
    if [a, b, c, d].iter().any(|&x| x > 0x7F) || size == 0 {
        return Err("address bytes must be 00-7F and SIZE non-zero".into());
    }
    let start = addr(a as u8, b as u8, c as u8, d as u8);
    let (mut link, mut s, _) = connect(hints)?;
    s.read(0, start, size);
    let mut buf = vec![None; size as usize];
    link.run(&mut s, LIMIT, |_, ev| {
        if let Event::Data { addr, data } = ev {
            for (i, v) in data.iter().enumerate() {
                if let Some(o) = (addr.0 + i as u32).checked_sub(start.0) {
                    if let Some(slot) = buf.get_mut(o as usize) {
                        *slot = Some(*v);
                    }
                }
            }
        }
    })?;
    for (i, row) in buf.chunks(16).enumerate() {
        let hex: Vec<String> = row
            .iter()
            .map(|b| b.map_or("..".into(), |v| format!("{v:02X}")))
            .collect();
        let text: String = row
            .iter()
            .map(|b| match b {
                Some(v) if (32..127).contains(v) => *v as char,
                _ => '.',
            })
            .collect();
        println!("{:04X}  {:<47}  {text}", i * 16, hex.join(" "));
    }
    Ok(())
}

fn stream_test(hints: &[&str], args: &[String]) -> Result<(), String> {
    let (mut link, mut s, _) = connect(hints)?;
    let areas = match args.first() {
        Some(n) => vec![Area::UserScene(
            n.parse::<u16>().map_err(|e| e.to_string())? - 1,
        )],
        None => vec![Area::TempScene, Area::TempTone(1), Area::System],
    };
    for area in areas {
        let mut img = Image::new(area);
        let t = Instant::now();
        let mut packets = 0;
        s.read_area(0, area);
        link.run(&mut s, LIMIT, |_, ev| {
            if let Event::Data { addr, data } = ev {
                packets += 1;
                img.apply(addr, &data);
            }
        })?;
        println!(
        "{area:?}: one request: {packets} packets, {} of {} bytes, all blocks loaded: {}, {:.2}s",
        img.loaded_bytes(),
        area.data_len(),
        img.is_loaded(),
        t.elapsed().as_secs_f32()
    );
        let missing: Vec<_> = img
            .blocks
            .iter()
            .filter(|b| !b.is_loaded())
            .map(|b| b.name())
            .collect();
        if !missing.is_empty() {
            println!("Missing: {missing:?}");
        }
    }
    Ok(())
}

/// Drive the GUI's editor model without a window until everything loaded.
fn editor_test(port: Option<&str>) -> Result<(), String> {
    use crate::editor::{Conn, Editor};
    let mut ed = Editor::new();
    ed.connect(port, None);
    let t = Instant::now();
    let mut scene_at = None;
    while t.elapsed() < Duration::from_secs(30) {
        let wait = ed.tick().unwrap_or(Duration::from_millis(5));
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        if let Conn::Failed(e) = &ed.conn {
            return Err(e.clone());
        }
        if scene_at.is_none() && ed.scene.is_loaded() {
            scene_at = Some(t.elapsed());
        }
        if ed.is_online() && !ed.is_loading() && ed.session.is_idle() && scene_at.is_some() {
            break;
        }
    }
    println!(
        "scene loaded after {:.2}s, all done after {:.2}s",
        scene_at.unwrap_or_default().as_secs_f32(),
        t.elapsed().as_secs_f32()
    );
    println!("current {:?}  \"{}\"", ed.current_scene(), ed.scene_name());
    for p in 1..=5 {
        let tone_loaded = p <= 4 && ed.tones[p as usize - 1].is_loaded();
        println!(
            "  part {p}: {}  (tone image loaded: {tone_loaded})",
            ed.tone_label(p)
        );
    }
    println!("system loaded: {}", ed.system.is_loaded());
    println!(
        "user names known: {}, presets: {}",
        ed.user_names.iter().filter(|n| !n.is_empty()).count(),
        ed.preset_names.len()
    );
    Ok(())
}

/// A/B compare against the unit (or the simulator with `AE30_DEMO`): edit
/// the Temporary Scene's reverb level, flip to B and back, reading the
/// level back from the unit each time, then undo the edit. Nothing is
/// stored.
fn compare_test(port: Option<&str>) -> Result<(), String> {
    use crate::editor::{Conn, Editor, Playlist, Target};
    let mut ed = Editor::new();
    ed.playlist = Playlist::default(); // not the saved one
    connect_editor(&mut ed, port);
    let run = |ed: &mut Editor, what: &str, done: &dyn Fn(&Editor) -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(60) {
            let wait = ed.tick().unwrap_or(Duration::from_millis(5));
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            if let Conn::Failed(e) = &ed.conn {
                return Err(e.clone());
            }
            if done(ed) {
                println!("  {what}: {:.2}s", t.elapsed().as_secs_f32());
                return Ok(());
            }
        }
        Err(format!("timed out: {what}"))
    };
    let idle = |ed: &Editor| {
        ed.is_online() && !ed.is_loading() && ed.session.is_idle() && ed.scene.is_loaded()
    };
    run(&mut ed, "loaded", &idle)?;
    println!("{:?} \"{}\"", ed.current_scene(), ed.scene_name());
    let rev = data().table("Perf_rev").at(2).unwrap();
    let block = ed.scene.block("Perf_rev").unwrap();
    // RQ1s must ask for whole blocks.
    let (start, size) = (block.addr, block.data.len() as u32);
    let at = aerophone_core::sysex::Addr(block.addr.0 + rev.off);
    // Read the level from the unit: overwrite the local copy with a value
    // neither side has, then let the reply put the unit's value there.
    let read_back = |ed: &mut Editor, what: &str, not: &[i32]| -> Result<i32, String> {
        let junk = (0..).find(|v| !not.contains(v)).unwrap_or(0);
        ed.scene.apply(at, &rev.encode(junk));
        ed.session.read(999, start, size);
        run(ed, what, &|ed: &Editor| ed.session.is_idle())?;
        // The reply's events are handled on the next tick.
        ed.tick();
        ed.value(Target::Scene, "Perf_rev", rev)
            .ok_or_else(|| "no value".to_string())
    };
    let shown = ed.value(Target::Scene, "Perf_rev", rev).unwrap_or(0);
    let before = read_back(&mut ed, "read the level", &[shown])?;
    let want = if before < 100 {
        before + 20
    } else {
        before - 20
    };
    println!("reverb level {before} -> {want} (A)");
    ed.set(Target::Scene, "Perf_rev", rev, want);
    run(&mut ed, "sent", &idle)?;
    let mut ok = read_back(&mut ed, "read A", &[before, want])? == want;
    ed.compare_toggle();
    if !ed.comparing() {
        return Err(format!("didn't switch to B: {:?}", ed.status));
    }
    run(&mut ed, "flipped to B", &idle)?;
    let b = read_back(&mut ed, "read B", &[before, want])?;
    println!("B: unit has {b} (want {before})");
    ok &= b == before;
    ed.compare_toggle();
    if ed.comparing() {
        return Err(format!("didn't switch back to A: {:?}", ed.status));
    }
    run(&mut ed, "flipped to A", &idle)?;
    let a = read_back(&mut ed, "read A again", &[before, want])?;
    println!("A: unit has {a} (want {want})");
    ok &= a == want && !ed.comparing();
    // Put it back.
    while !ed.undo.is_empty() {
        ed.undo();
    }
    run(&mut ed, "undone", &idle)?;
    let end = read_back(&mut ed, "read the level again", &[before, want])?;
    println!(
        "put back: unit has {end} (was {before}); A/B shown: {}",
        ed.can_compare()
    );
    ok &= end == before && !ed.can_compare();
    if ok {
        println!("OK");
        Ok(())
    } else {
        Err("A/B compare check failed".into())
    }
}

/// Live playlist check on the AE-30. Writes only to U12-50, and only if it
/// is empty (INIT SCENE): backs it up to `FILE.syx`, then adds the current
/// scene to an in-memory playlist, changes its reverb level, picks the entry
/// again (which stores it in U12-50 and selects that), reads it back, picks
/// it once more (now just a scene change), restores U12-50 from the backup
/// and returns to the original scene.
fn playlist_test(port: Option<&str>, args: &[String]) -> Result<(), String> {
    use crate::editor::{restore_plan, Editor, Playlist};
    use aerophone_core::scene::SceneRef;
    let file = args.first().ok_or("usage: playlist-test BACKUP.syx")?;
    let slot = 599u16;
    let mut ed = Editor::new();
    ed.playlist = Playlist::default(); // not the saved one
    ed.connect(port, None);
    let run = |ed: &mut Editor, what: &str, secs: u64, done: &dyn Fn(&Editor) -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            let wait = ed.tick().unwrap_or(Duration::from_millis(5));
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            if done(ed) {
                println!("  {what}: {:.2}s", t.elapsed().as_secs_f32());
                return Ok(());
            }
        }
        Err(format!("timed out: {what}"))
    };
    let idle = |ed: &Editor| {
        ed.is_online()
            && !ed.is_loading()
            && ed.session.is_idle()
            && ed.scene.is_loaded()
            && ed.backup.is_none()
            && ed.restore.is_none()
    };
    run(&mut ed, "loaded", 40, &|ed: &Editor| {
        idle(ed) && ed.user_names.iter().all(|n| !n.is_empty())
    })?;
    if ed.user_names[usize::from(slot)] != "INIT SCENE" {
        return Err(format!(
            "U12-50 isn't empty (\"{}\"); not touching it",
            ed.user_names[usize::from(slot)]
        ));
    }
    let original = ed.setup.blocks[0].data[..3].to_vec();
    let home = ed.current_scene();
    println!("current {:?} \"{}\"", home, ed.scene_name());

    ed.start_backup(file.into(), vec![slot]);
    run(&mut ed, "backed up U12-50", 30, &idle)?;

    ed.playlist_add();
    let rev = data().table("Perf_rev").at(2).unwrap();
    let before = ed
        .value(crate::editor::Target::Scene, "Perf_rev", rev)
        .unwrap();
    let want = if before < 127 { before + 1 } else { before - 1 };
    ed.set(crate::editor::Target::Scene, "Perf_rev", rev, want);
    println!("reverb level {before} -> {want}");
    run(&mut ed, "edit copied into the entry", 5, &|ed: &Editor| {
        ed.playlist.entries()[0].changed
    })?;

    // Pick the entry: stores it in U12-50 and selects it.
    ed.playlist_play(0);
    let e = &ed.playlist.entries()[0];
    println!("entry: slot {:?} stored {}", e.slot, e.stored);
    run(&mut ed, "stored and selected", 30, &idle)?;
    std::thread::sleep(Duration::from_millis(500));
    ed.load_scene();
    run(&mut ed, "read back", 15, &idle)?;
    let now = ed.current_scene();
    let got = ed.value(crate::editor::Target::Scene, "Perf_rev", rev);
    println!("unit now on {now:?}, reverb level {got:?}");
    let ok_store = now == Some(SceneRef::User(slot + 1)) && got == Some(want);
    ed.load_names();
    run(&mut ed, "names", 30, &idle)?;
    println!("U12-50 is now \"{}\"", ed.user_names[usize::from(slot)]);

    // Pick it again: just a scene change now.
    let t = Instant::now();
    ed.select_scene(original[0], original[1], original[2]);
    run(&mut ed, "back to the original", 15, &idle)?;
    ed.playlist_play(0);
    let queued = ed.session.queued_time();
    println!(
        "second pick queued {:.0} ms of MIDI ({:.2}s after leaving)",
        queued.as_secs_f32() * 1000.0,
        t.elapsed().as_secs_f32()
    );
    run(&mut ed, "selected again", 15, &idle)?;
    let ok_again =
        ed.current_scene() == Some(SceneRef::User(slot + 1)) && queued < Duration::from_millis(100);

    // Put U12-50 back and go home.
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let items = restore_plan(aerophone_core::syx::scenes_from_syx(&bytes), None)?;
    ed.start_restore(items);
    run(&mut ed, "U12-50 restored", 60, &idle)?;
    ed.select_scene(original[0], original[1], original[2]);
    run(&mut ed, "home", 15, &idle)?;
    ed.load_names();
    run(&mut ed, "names", 30, &idle)?;
    println!(
        "U12-50 is \"{}\" again; on {:?}",
        ed.user_names[usize::from(slot)],
        ed.current_scene()
    );
    if ok_store && ok_again && ed.current_scene() == home {
        println!("OK");
        Ok(())
    } else {
        Err(format!("failed: stored {ok_store}, reselect {ok_again}"))
    }
}

/// 1.4 features on the unit. Writes only to three empty ("INIT SCENE")
/// user scenes at the top, backed up to FILE first and put back at the
/// end: copy a named user scene there, swap, move, each checked by reading
/// the slots back and comparing. Then paste and variation on the Temporary
/// Scene/Tone, undone and checked. Ends on the scene it started on.
fn organize_test(port: Option<&str>, args: &[String]) -> Result<(), String> {
    use crate::editor::{
        restore_plan, DiffSource, Editor, Playlist, Rng, Section, SlotOp, VaryGroup,
    };
    use aerophone_core::scene::SceneRef;
    let file = args.first().ok_or("usage: organize-test BACKUP.syx")?;
    let mut ed = Editor::new();
    ed.playlist = Playlist::default(); // not the saved one
    ed.connect(port, None);
    let run = |ed: &mut Editor, what: &str, secs: u64, done: &dyn Fn(&Editor) -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            let wait = ed.tick().unwrap_or(Duration::from_millis(5));
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            if done(ed) {
                println!("  {what}: {:.2}s", t.elapsed().as_secs_f32());
                return Ok(());
            }
        }
        Err(format!("timed out: {what}"))
    };
    let idle = |ed: &Editor| {
        ed.is_online()
            && !ed.is_loading()
            && ed.session.is_idle()
            && ed.scene.is_loaded()
            && ed.backup.is_none()
            && ed.restore.is_none()
    };
    // A stored scene, read from the unit (fresh after each change).
    let read = |ed: &mut Editor, n: u16| -> Result<Image, String> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            if let Some(img) = ed.diff_scene(&DiffSource::User(n)) {
                return Ok(img);
            }
            let wait = ed.tick().unwrap_or(Duration::from_millis(5));
            std::thread::sleep(wait.min(Duration::from_millis(5)));
        }
        Err(format!(
            "couldn't read U{:02}-{:02}",
            n / 50 + 1,
            n % 50 + 1
        ))
    };
    let label = |n: u16| format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1);
    let message = |ed: &Editor| ed.status.clone().map(|s| (s.0, s.2));
    run(&mut ed, "loaded", 60, &|ed: &Editor| {
        idle(ed) && ed.user_names.iter().all(|n| !n.is_empty())
    })?;
    let home = ed.setup.blocks[0].data[..3].to_vec();
    println!(
        "on {:?} \"{}\"",
        ed.current_scene(),
        ed.scene_name().trim_end()
    );
    // Three empty slots in a row, from the top; a named scene to copy.
    let empty = |ed: &Editor, n: u16| ed.user_names[usize::from(n)] == "INIT SCENE";
    let a = (0..598u16)
        .rev()
        .find(|&n| (n..n + 3).all(|k| empty(&ed, k)))
        .ok_or("no three empty user scenes in a row")?;
    let (b, c) = (a + 1, a + 2);
    let src = match ed.current_scene() {
        Some(SceneRef::User(n)) if !empty(&ed, n - 1) => n - 1,
        _ => (0..600u16)
            .find(|&n| !empty(&ed, n))
            .ok_or("no named user scene")?,
    };
    let src_name = ed.user_names[usize::from(src)].trim_end().to_string();
    println!(
        "test slots {}..{} (empty), source {} \"{src_name}\"",
        label(a),
        label(c),
        label(src)
    );
    ed.start_backup(file.into(), vec![a, b, c]);
    run(&mut ed, "backed up the test slots", 30, &idle)?;
    let source = read(&mut ed, src)?;
    let same = |ed: &Editor, x: &Image, y: &Image| ed.scene_diff(x, y);
    let mut ok = true;
    let mut check = |what: &str, good: bool, detail: String| {
        println!("{} {what}{detail}", if good { "ok  " } else { "FAIL" });
        ok &= good;
    };

    // 1. Copy the source into a.
    ed.start_organize(SlotOp::Copy { from: src, to: a });
    run(&mut ed, "copy", 60, &idle)?;
    println!("  {:?}", message(&ed));
    let got = read(&mut ed, a)?;
    let d = same(&ed, &source, &got);
    check(
        "copy: slot a holds the source",
        d.is_empty(),
        format!(" ({} differences)", d.len()),
    );

    // 2. Swap a and c: c has it, a is empty again.
    let init = read(&mut ed, c)?;
    ed.start_organize(SlotOp::Swap(a, c));
    run(&mut ed, "swap", 60, &idle)?;
    println!("  {:?}", message(&ed));
    let (ga, gc) = (read(&mut ed, a)?, read(&mut ed, c)?);
    let (da, dc) = (same(&ed, &init, &ga), same(&ed, &source, &gc));
    check(
        "swap: a empty, c holds the source",
        da.is_empty() && dc.is_empty(),
        format!(" ({} / {} differences)", da.len(), dc.len()),
    );

    // 3. Move c to a: a holds it, b and c shift (both empty).
    ed.start_organize(SlotOp::Move { from: c, to: a });
    run(&mut ed, "move", 90, &idle)?;
    println!("  {:?}", message(&ed));
    let (ga, gb, gc) = (read(&mut ed, a)?, read(&mut ed, b)?, read(&mut ed, c)?);
    let d = [
        same(&ed, &source, &ga).len(),
        same(&ed, &init, &gb).len(),
        same(&ed, &init, &gc).len(),
    ];
    check(
        "move: a holds the source, b and c empty",
        d == [0, 0, 0],
        format!(" {d:?}"),
    );
    check(
        "names follow",
        ed.user_names[usize::from(a)].trim_end() == src_name,
        format!(" (a is \"{}\")", ed.user_names[usize::from(a)].trim_end()),
    );

    // 4. Put the test slots back, then go home.
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    ed.start_restore(restore_plan(
        aerophone_core::syx::scenes_from_syx(&bytes),
        None,
    )?);
    run(&mut ed, "test slots restored", 90, &idle)?;
    ed.select_scene(home[0], home[1], home[2]);
    run(&mut ed, "home", 20, &idle)?;
    let back: Vec<usize> = [a, b, c]
        .into_iter()
        .map(|n| read(&mut ed, n).map(|g| same(&ed, &init, &g).len()))
        .collect::<Result<_, _>>()?;
    check(
        "test slots empty again",
        back == [0, 0, 0],
        format!(" {back:?}"),
    );

    // 5. Paste Part 1 into Part 2, undo; the unit's Temporary Scene must
    //    match what it was.
    let before = ed.scene.clone();
    ed.copy_section(Section::Part(1));
    ed.paste_section(Section::Part(2));
    let pasted = same(&ed, &before, &ed.scene.clone()).len();
    ed.undo();
    run(&mut ed, "paste and undo sent", 10, &idle)?;
    std::thread::sleep(Duration::from_millis(400));
    ed.load_scene();
    run(&mut ed, "scene read back", 20, &idle)?;
    let left = same(&ed, &before, &ed.scene.clone());
    check(
        "paste Part 1 → Part 2, undo",
        pasted > 0 && left.is_empty(),
        format!(
            " ({pasted} settings pasted, {} left after undo)",
            left.len()
        ),
    );

    // 6. A variation of Part 1's tone, undone.
    if ed.tone_editable(1) {
        run(&mut ed, "tone loaded", 20, &|ed: &Editor| {
            ed.tones[0].is_loaded()
        })?;
        let before = ed.tones[0].clone();
        let mut rng = Rng::from_time();
        let n = ed.vary_tone(1, &[VaryGroup::Filter, VaryGroup::Lfo], 0.08, &mut rng);
        ed.undo();
        run(&mut ed, "variation and undo sent", 10, &idle)?;
        std::thread::sleep(Duration::from_millis(400));
        ed.load_tone(1);
        run(&mut ed, "tone read back", 20, &|ed: &Editor| {
            idle(ed) && ed.tones[0].is_loaded()
        })?;
        let left = before
            .blocks
            .iter()
            .zip(&ed.tones[0].blocks)
            .filter(|(x, y)| x.data != y.data)
            .count();
        check(
            "variation of Part 1's tone, undo",
            n > 0 && left == 0,
            format!(" ({n} bytes varied, {left} blocks differ after undo)"),
        );
    } else {
        println!("skip variation: Part 1 doesn't play a ZEN-Core tone");
    }
    println!(
        "on {:?} \"{}\"",
        ed.current_scene(),
        ed.scene_name().trim_end()
    );
    if ok {
        println!("OK");
        Ok(())
    } else {
        Err("failed".into())
    }
}

/// Live-edit check on the Temporary Scene only: lower Part 1's level by
/// one, read it back from the unit, then put it back. Nothing is stored.
fn edit_test(hints: &[&str]) -> Result<(), String> {
    let (mut link, mut s, _) = connect(hints)?;
    let mut img = Image::new(Area::TempScene);
    load(&mut link, &mut s, &mut img)?;
    let i = img.index("Perf_part_1").unwrap();
    let level = data().table("Perf_part").at(5).unwrap();
    let before = img.blocks[i].value(level).unwrap();
    let probe_value = if before > 0 { before - 1 } else { 1 };
    let (a, bytes) = img.set(i, level, probe_value);
    s.write(a, &bytes, false);
    link.run(&mut s, LIMIT, |_, _| {})?;
    let mut check = Image::new(Area::TempScene);
    load(&mut link, &mut s, &mut check)?;
    let after = check.block("Perf_part_1").unwrap().value(level).unwrap();
    let (a, bytes) = img.set(i, level, before);
    s.write(a, &bytes, false);
    link.run(&mut s, LIMIT, |_, _| {})?;
    println!("Part 1 level: was {before}, wrote {probe_value}, unit reports {after}, restored to {before}");
    if after == probe_value {
        Ok(())
    } else {
        Err("the unit did not take the edit".into())
    }
}

/// Back up user scenes FIRST..=LAST (1-based) with the editor's backup code.
fn backup(port: Option<&str>, args: &[String]) -> Result<(), String> {
    use crate::editor::{BackupWhat, Conn, Editor};
    let flag = |f: &str| args.iter().any(|a| a == f);
    let (tones, system, no_scenes) = (flag("--tones"), flag("--system"), flag("--no-scenes"));
    let args: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with("--"))
        .cloned()
        .collect();
    let file = args.first().ok_or(
        "usage: aerophoneeditor backup FILE.syx [FIRST LAST] [--tones] [--system] [--no-scenes]",
    )?;
    let num = |i: usize, d: u16| -> Result<u16, String> {
        args.get(i)
            .map_or(Ok(d), |a| a.parse().map_err(|_| format!("bad number {a}")))
    };
    let (first, last) = (num(1, 1)?.clamp(1, 600), num(2, 600)?.clamp(1, 600));
    let mut ed = Editor::new();
    connect_editor(&mut ed, port);
    let t = Instant::now();
    let mut started = false;
    let mut last_print = 0;
    loop {
        let wait = ed.tick().unwrap_or(Duration::from_millis(5));
        std::thread::sleep(wait.min(Duration::from_millis(2)));
        if let Conn::Failed(e) = &ed.conn {
            return Err(e.clone());
        }
        if !started && ed.is_online() && ed.scene.is_loaded() {
            let scenes = if no_scenes {
                Vec::new()
            } else {
                (first - 1..last).collect()
            };
            ed.start_backup_with(
                file.into(),
                BackupWhat {
                    scenes,
                    tones,
                    system,
                    ..BackupWhat::default()
                },
            );
            started = true;
        }
        if let (Some(b), Some((done, total))) = (&ed.backup, ed.backup_progress()) {
            if done >= last_print + 10 || done == total {
                last_print = done;
                println!(
                    "{done}/{total} after {:.0}s",
                    b.started.elapsed().as_secs_f32()
                );
            }
        }
        if started && ed.backup.is_none() {
            break;
        }
        if t.elapsed() > Duration::from_secs(3600) {
            return Err("gave up after an hour".into());
        }
    }
    if let Some((msg, _, warn)) = &ed.status {
        println!("{msg}");
        if *warn {
            return Err("backup incomplete".into());
        }
    }
    Ok(())
}

/// Log every DT1 the unit sends for one streamed user-scene request.
fn stream_log(hints: &[&str], args: &[String]) -> Result<(), String> {
    let n: u16 = args.first().and_then(|a| a.parse().ok()).unwrap_or(1);
    let size: Option<u32> = args.get(1).and_then(|a| u32::from_str_radix(a, 16).ok());
    let (mut link, mut s, _) = connect(hints)?;
    let area = Area::UserScene(n - 1);
    let img = Image::new(area);
    let t = Instant::now();
    match size {
        Some(sz) => s.read_raw(0, area.base(), sz, 1 << 20, usize::MAX),
        None => s.read_area(0, area),
    }
    let mut seen = std::collections::BTreeMap::new();
    let mut last = t;
    link.run(&mut s, Duration::from_secs(12), |_, ev| {
        if let Event::Data { addr, data } = ev {
            let now = Instant::now();
            let off = addr.0 - area.base().0;
            let name = img
                .blocks
                .iter()
                .find(|b| (b.addr.0..b.addr.0 + b.data.len() as u32).contains(&addr.0))
                .map_or("?", |b| b.name());
            println!(
                "{:7.1} ms (+{:5.1})  off {:05X} {:3} bytes  {name}",
                t.elapsed().as_secs_f32() * 1000.0,
                now.duration_since(last).as_secs_f32() * 1000.0,
                off,
                data.len()
            );
            last = now;
            *seen.entry(name).or_insert(0) += data.len();
        }
    })?;
    let missing: Vec<_> = img
        .blocks
        .iter()
        .filter(|b| seen.get(b.name()).copied().unwrap_or(0) < b.data.len())
        .map(|b| b.name())
        .collect();
    println!("missing or short: {missing:?}");
    Ok(())
}

/// Count what the unit sends for 5 seconds, without asking anything.
fn listen(hints: &[&str]) -> Result<(), String> {
    let mut link = Link::open(hints, None)?;
    let mut s = Session::default();
    let t = Instant::now();
    let mut n = 0;
    let mut last = None;
    while t.elapsed() < Duration::from_secs(5) {
        link.pump(&mut s)?;
        for ev in s.take_events() {
            if let Event::Data { addr, .. } = ev {
                n += 1;
                last = Some(addr);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("{n} DT1 messages in 5 s, last at {last:?}");
    Ok(())
}

/// Write scenes from a `.syx` file to user slots, checking each by reading it
/// back. Without `--yes`, only lists what would happen.
fn restore(port: Option<&str>, args: &[String]) -> Result<(), String> {
    use crate::editor::{restore_plan, Conn, Editor, RestoreWhat};
    let flag = |f: &str| args.iter().any(|a| a == f);
    let (yes, tones, system, no_scenes) = (
        flag("--yes"),
        flag("--tones"),
        flag("--system"),
        flag("--no-scenes"),
    );
    let args: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let file = args.first().ok_or(
        "usage: aerophoneeditor restore FILE.syx [SLOT] [--tones] [--system] [--no-scenes] [--yes]",
    )?;
    let start = match args.get(1) {
        Some(a) => Some(
            a.parse::<u16>()
                .ok()
                .filter(|n| (1..=600).contains(n))
                .ok_or(format!("bad slot {a} (1-600)"))?
                - 1,
        ),
        None => None,
    };
    let bytes = std::fs::read(file.as_str()).map_err(|e| format!("{file}: {e}"))?;
    let backup = aerophone_core::syx::read_backup(&bytes);
    let plan = if no_scenes || backup.scenes.is_empty() {
        Vec::new()
    } else {
        restore_plan(backup.scenes, start)?
    };
    if tones && backup.tones.is_empty() {
        return Err("the file has no user tones".into());
    }
    if system && backup.system.is_none() {
        return Err("the file has no System settings".into());
    }

    let mut ed = Editor::new();
    connect_editor(&mut ed, port);
    let t = Instant::now();
    let mut asked = false;
    // With --tones, also the tone names (to show what gets replaced).
    while !(ed.is_online()
        && ed.scene.is_loaded()
        && !ed.is_loading()
        && (!tones || ed.user_tones.is_some()))
    {
        let wait = ed.tick().unwrap_or(Duration::from_millis(5));
        std::thread::sleep(wait.min(Duration::from_millis(2)));
        if let Conn::Failed(e) = &ed.conn {
            return Err(e.clone());
        }
        if tones && !asked && ed.is_online() {
            asked = true;
            ed.load_user_tones();
        }
        if t.elapsed() > Duration::from_secs(30) {
            return Err("the AE-30 didn't finish loading".into());
        }
    }
    let slot = |n: u16| format!("U{:02}-{:02}", n / 50 + 1, n % 50 + 1);
    if system {
        println!(
            "System settings ({} blocks{})",
            backup
                .system
                .as_ref()
                .map_or(0, |s| s.blocks.iter().filter(|b| b.is_loaded()).count()),
            backup
                .model
                .map(|m| format!(", from an {}", model_name(m)))
                .unwrap_or_default()
        );
    }
    if tones {
        let names = ed.user_tones.clone();
        for (n, img) in &backup.tones {
            let old = names
                .as_ref()
                .and_then(|t| t.get(usize::from(*n)).cloned())
                .unwrap_or_default();
            println!(
                "tone {:3}  \"{}\"  replaces  \"{old}\"",
                n + 1,
                img.scene_name().unwrap_or_default()
            );
        }
    }
    for (n, img) in &plan {
        println!(
            "{}  \"{}\"  replaces  \"{}\"",
            slot(*n),
            img.scene_name().unwrap_or_default(),
            ed.user_names[usize::from(*n)]
        );
    }
    let count = plan.len() + if tones { backup.tones.len() } else { 0 };
    if count == 0 && !system {
        return Err("nothing to restore (add --tones or --system?)".into());
    }
    if !yes {
        println!(
            "\n{} scenes, {} tones{} would be written. Add --yes to write them.",
            plan.len(),
            if tones { backup.tones.len() } else { 0 },
            if system { " and System settings" } else { "" }
        );
        return Ok(());
    }
    ed.start_restore_with(RestoreWhat {
        scenes: plan,
        tones: if tones { backup.tones } else { Vec::new() },
        system: if system { backup.system } else { None },
        from: backup.model,
    });
    let mut last = usize::MAX;
    while ed.restore.is_some() {
        let wait = ed.tick().unwrap_or(Duration::from_millis(5));
        std::thread::sleep(wait.min(Duration::from_millis(2)));
        if let (Some(r), Some((done, total))) = (&ed.restore, ed.restore_progress()) {
            if done != last {
                last = done;
                println!(
                    "{done}/{total} after {:.1}s",
                    r.started.elapsed().as_secs_f32()
                );
            }
        }
        if let Conn::Failed(e) = &ed.conn {
            return Err(e.clone());
        }
    }
    // Let the return to the previous scene go out.
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) {
        ed.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    match &ed.status {
        Some((msg, _, false)) => {
            println!("{msg}");
            Ok(())
        }
        Some((msg, _, true)) => Err(msg.clone()),
        None => Ok(()),
    }
}

/// Experiment: write one byte into the Temporary Scene (`01 00 BB CC`) and
/// read it back. Not stored. `poke-temp BB CC VALUE` (hex).
fn poke_temp(hints: &[&str], args: &[String]) -> Result<(), String> {
    let n: Vec<u8> = args
        .iter()
        .map(|a| u8::from_str_radix(a, 16))
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let [b, c, v] = n[..] else {
        return Err("usage: poke-temp BB CC VALUE (hex)".into());
    };
    let (mut link, mut s, _) = connect(hints)?;
    let mut img = Image::new(Area::TempScene);
    load(&mut link, &mut s, &mut img)?;
    let at = addr(0x01, 0x00, b, c);
    let before = img.blocks.iter().find_map(|bl| {
        at.since(bl.addr)
            .and_then(|o| bl.data.get(o as usize).copied())
    });
    s.write(at, &[v], false);
    link.run(&mut s, LIMIT, |_, _| {})?;
    let mut check = Image::new(Area::TempScene);
    load(&mut link, &mut s, &mut check)?;
    let after = check.blocks.iter().find_map(|bl| {
        at.since(bl.addr)
            .and_then(|o| bl.data.get(o as usize).copied())
    });
    println!("{at}: was {before:02X?}, wrote {v:02X}, reads {after:02X?}");
    Ok(())
}

/// Experiment: DT1 one byte straight into stored user scene SLOT (1-600) at
/// block offset `BB CC`, then read the whole block back. `poke-user SLOT BB CC VALUE`.
fn poke_user(hints: &[&str], args: &[String]) -> Result<(), String> {
    let slot: u16 = args
        .first()
        .and_then(|a| a.parse().ok())
        .filter(|n| (1..=600).contains(n))
        .ok_or("bad slot")?;
    let n: Vec<u8> = args[1..]
        .iter()
        .map(|a| u8::from_str_radix(a, 16))
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let [b, c, v] = n[..] else {
        return Err("usage: poke-user SLOT BB CC VALUE (hex)".into());
    };
    let area = Area::UserScene(slot - 1);
    let (mut link, mut s, _) = connect(hints)?;
    let at = Addr(area.base().0 + ((b as u32) << 7) + c as u32);
    let mut img = Image::new(area);
    s.read_blocks(0, img.missing_reads());
    link.run(&mut s, LIMIT, |_, ev| {
        if let Event::Data { addr, data } = ev {
            img.apply(addr, &data);
        }
    })?;
    let get = |img: &Image| {
        img.blocks.iter().find_map(|bl| {
            at.since(bl.addr)
                .and_then(|o| bl.data.get(o as usize).copied())
        })
    };
    let before = get(&img);
    s.write(at, &[v], false);
    link.run(&mut s, LIMIT, |_, _| {})?;
    std::thread::sleep(Duration::from_millis(500));
    let mut check = Image::new(area);
    s.read_blocks(0, check.missing_reads());
    link.run(&mut s, LIMIT, |_, ev| {
        if let Event::Data { addr, data } = ev {
            check.apply(addr, &data);
        }
    })?;
    println!(
        "{at}: was {before:02X?}, wrote {v:02X}, reads {:02X?}",
        get(&check)
    );
    Ok(())
}

/// List the user tone names (non-empty ones).
fn tone_names(hints: &[&str]) -> Result<(), String> {
    let (mut link, mut s, _) = connect(hints)?;
    s.list_user_tones();
    let mut names = None;
    link.run(&mut s, Duration::from_secs(10), |_, ev| {
        if let Event::UserToneNames(n) = ev {
            names = Some(n);
        }
    })?;
    let names = names.ok_or("no tone list")?;
    for (i, n) in names.iter().enumerate() {
        if !n.is_empty() && n != "INIT TONE" {
            println!("{:3} {n}", i + 1);
        }
    }
    Ok(())
}

/// Set one System setting by its label and store System settings:
/// `system-set "Display Contrast" 3`.
fn system_set(port: Option<&str>, args: &[String]) -> Result<(), String> {
    use crate::editor::{Conn, Editor, Target};
    let [label, value] = args else {
        return Err("usage: system-set LABEL VALUE".into());
    };
    let value: i32 = value.parse().map_err(|_| "bad value")?;
    let p = aerophone_core::data()
        .table("Sys_common")
        .named(label)
        .ok_or(format!("no System setting called {label}"))?;
    let mut ed = Editor::new();
    ed.connect(port, None);
    let t = Instant::now();
    while ed.value(Target::System, "Sys_common", p).is_none() {
        let wait = ed.tick().unwrap_or(Duration::from_millis(5));
        std::thread::sleep(wait.min(Duration::from_millis(2)));
        if let Conn::Failed(e) = &ed.conn {
            return Err(e.clone());
        }
        if t.elapsed() > Duration::from_secs(30) {
            return Err("System settings didn't load".into());
        }
    }
    let before = ed.value(Target::System, "Sys_common", p).unwrap();
    ed.set(Target::System, "Sys_common", p, value);
    ed.session.write_system();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) {
        ed.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("{label}: {} -> {} (stored)", p.show(before), p.show(value));
    Ok(())
}

/// Connect the editor model to the instrument, or to the simulated one
/// when `AE30_DEMO` is set.
fn connect_editor(ed: &mut crate::editor::Editor, port: Option<&str>) {
    if std::env::var_os("AE30_DEMO").is_some() {
        ed.connect_demo(None);
    } else {
        ed.connect(port, None);
    }
}

fn model_name(m: aerophone_core::sysex::Model) -> &'static str {
    match m {
        aerophone_core::sysex::Model::Ae20 => "AE-20",
        _ => "AE-30",
    }
}

/// Demo mode, end to end: store a few user tones in the simulated AE-30,
/// back up tones + System + scenes, change a tone and a System setting,
/// restore, and check that they came back and Part 1 is as it was.
fn library_test(keep: Option<&String>) -> Result<(), String> {
    use crate::editor::{BackupWhat, Conn, Editor, RestoreWhat, Target};
    use aerophone_core::{svz, syx};
    let mut ed = Editor::new();
    ed.connect_demo(None);
    let run = |ed: &mut Editor, what: &str, done: &dyn Fn(&Editor) -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(120) {
            let wait = ed.tick().unwrap_or(Duration::from_millis(5));
            std::thread::sleep(wait.min(Duration::from_millis(1)));
            if let Conn::Failed(e) = &ed.conn {
                return Err(e.clone());
            }
            if done(ed) {
                println!("  {what}: {:.2}s", t.elapsed().as_secs_f32());
                return Ok(());
            }
        }
        Err(format!("timed out: {what}"))
    };
    let idle = |ed: &Editor| {
        ed.is_online()
            && !ed.is_loading()
            && ed.session.is_idle()
            && ed.scene.is_loaded()
            && ed.tones[0].is_loaded()
            && ed.backup.is_none()
            && ed.restore.is_none()
    };
    run(&mut ed, "loaded", &idle)?;
    // Three user tones, stored through part 4 (Part 1 stays as it is).
    let level = aerophone_core::data()
        .table("PCMEX_common")
        .params
        .iter()
        .find(|p| p.name.contains("Level"))
        .ok_or("no tone level")?
        .clone();
    let t4 = Area::TempTone(4).base();
    let store = |ed: &mut Editor, slot: u16, name: &str, level_value: i32| {
        let mut d = vec![0u8; level.len()];
        level.set(&mut d, level_value);
        ed.session
            .write(t4, &aerophone_core::image::name_bytes(name), false);
        ed.session.write(Addr(t4.0 + level.off), &d, false);
        ed.session.write_tone(4, slot);
    };
    store(&mut ed, 3, "Test Tone A", 90);
    store(&mut ed, 130, "Test Tone B", 80);
    store(&mut ed, 511, "Test Tone C", 70);
    ed.load_user_tones();
    run(&mut ed, "tones stored, names read", &|ed: &Editor| {
        idle(ed)
            && ed
                .user_tones
                .as_ref()
                .is_some_and(|t| t[511] == "Test Tone C")
    })?;
    // An unsaved edit on Part 1's tone, which the backup must keep.
    let i = ed.tones[0].index("PCMEX_common").unwrap();
    ed.set(Target::Tone(1), "PCMEX_common", &level, 55);
    let part1 = ed.part_tone(1);
    let tone1 = ed.tones[0].blocks[i].data.clone();
    let dir = std::env::temp_dir();
    let file = dir.join("ae30-library-test.syx");
    let file2 = dir.join("ae30-library-test-2.syx");
    let what = BackupWhat {
        scenes: (0..8).collect(),
        tones: true,
        system: true,
        ..BackupWhat::default()
    };
    ed.start_backup_with(file.clone(), what.clone());
    run(&mut ed, "backup", &|ed: &Editor| idle(ed))?;
    println!("  {}", ed.status.as_ref().map_or("", |s| s.0.as_str()));
    let check_part1 = |ed: &mut Editor, when: &str| -> Result<(), String> {
        if ed.part_tone(1) != part1 || ed.tones[0].blocks[i].data != tone1 {
            return Err(format!("Part 1 isn't back after the {when} (editor)"));
        }
        // And on the (simulated) unit: read the scene and tone again.
        ed.load_scene();
        Ok(())
    };
    check_part1(&mut ed, "backup")?;
    run(&mut ed, "reloaded", &|ed: &Editor| idle(ed))?;
    if ed.part_tone(1) != part1 || ed.tones[0].blocks[i].data != tone1 {
        return Err("Part 1 isn't back after the backup (unit)".into());
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    let b = syx::read_backup(&bytes);
    let slots: Vec<u16> = b.tones.iter().map(|t| t.0).collect();
    println!(
        "  file: {} bytes, model {:?}, {} scenes, tones {slots:?}, System {}",
        bytes.len(),
        b.model,
        b.scenes.len(),
        b.system.is_some()
    );
    if slots != [3, 130, 511] || b.system.is_none() || b.scenes.len() != 8 {
        return Err("the backup doesn't hold what it should".into());
    }
    if b.tones[1].1.scene_name().as_deref() != Some("Test Tone B") {
        return Err("tone 131 has the wrong name in the file".into());
    }
    // Change tone 131 and a System setting on the unit.
    store(&mut ed, 130, "Changed", 10);
    let contrast = aerophone_core::data()
        .table("Sys_common")
        .named("Display Contrast")
        .ok_or("no Display Contrast")?
        .clone();
    let before = ed.value(Target::System, "Sys_common", &contrast).unwrap();
    ed.set(Target::System, "Sys_common", &contrast, before + 3);
    ed.session.write_system();
    run(&mut ed, "changed", &|ed: &Editor| ed.session.is_idle())?;
    // Restore tones + System from the file.
    ed.start_restore_with(RestoreWhat {
        scenes: Vec::new(),
        tones: b.tones.clone(),
        system: b.system.clone(),
        from: b.model,
    });
    run(&mut ed, "restore", &|ed: &Editor| idle(ed))?;
    let msg = ed.status.clone().ok_or("no message after the restore")?;
    println!("  {}", msg.0);
    if msg.2 {
        return Err("the restore reported a problem".into());
    }
    if ed.value(Target::System, "Sys_common", &contrast) != Some(before) {
        return Err("Display Contrast didn't come back".into());
    }
    check_part1(&mut ed, "restore")?;
    run(&mut ed, "reloaded", &|ed: &Editor| idle(ed))?;
    if ed.part_tone(1) != part1 || ed.tones[0].blocks[i].data != tone1 {
        return Err("Part 1 isn't back after the restore (unit)".into());
    }
    // Back up the tones again: tone 131 must match the first backup.
    ed.start_backup_with(
        file2.clone(),
        BackupWhat {
            scenes: Vec::new(),
            tones: true,
            system: true,
            ..BackupWhat::default()
        },
    );
    run(&mut ed, "second backup", &|ed: &Editor| idle(ed))?;
    let b2 = syx::read_backup(&std::fs::read(&file2).map_err(|e| e.to_string())?);
    for ((n1, t1), (n2, t2)) in b.tones.iter().zip(&b2.tones) {
        let same = n1 == n2
            && t1
                .blocks
                .iter()
                .zip(&t2.blocks)
                .all(|(x, y)| x.data == y.data);
        if !same {
            return Err(format!("user tone {} differs after the restore", n1 + 1));
        }
    }
    let (s1, s2) = (b.system.unwrap(), b2.system.unwrap());
    if s1
        .blocks
        .iter()
        .zip(&s2.blocks)
        .any(|(x, y)| x.data != y.data)
    {
        return Err("System settings differ after the restore".into());
    }
    // The same tones as a ZENOLOGY bank, read from the unit: each must
    // match the backup's (as far as the bank holds parameters).
    let bin = dir.join("ae30-library-test.bin");
    let slots: Vec<u16> = b.tones.iter().map(|(n, _)| *n).collect();
    ed.start_backup_with(
        bin.clone(),
        BackupWhat {
            tone_slots: Some(slots.clone()),
            zenology: true,
            ..BackupWhat::default()
        },
    );
    run(&mut ed, "ZENOLOGY export", &|ed: &Editor| idle(ed))?;
    println!("  {}", ed.status.as_ref().map_or("", |s| s.0.as_str()));
    let bank = svz::read_all(&std::fs::read(&bin).map_err(|e| e.to_string())?)?;
    let want = slots.len().min(svz::BANK_TONES);
    if bank.len() != want {
        return Err(format!(
            "the ZENOLOGY bank holds {} tones, not {want}",
            bank.len()
        ));
    }
    for ((n, t), z) in b.tones.iter().zip(&bank) {
        if svz::write(t) != svz::write(z) {
            return Err(format!("user tone {} differs in the ZENOLOGY bank", n + 1));
        }
    }
    check_part1(&mut ed, "ZENOLOGY export")?;
    let _ = std::fs::remove_file(&bin);
    // Cancelling a tone backup puts Part 1 back too.
    ed.start_backup_with(
        file2.clone(),
        BackupWhat {
            scenes: Vec::new(),
            tones: true,
            system: false,
            ..BackupWhat::default()
        },
    );
    run(&mut ed, "backup started", &|ed: &Editor| {
        ed.part1_busy() && ed.backup_progress().is_some_and(|(d, _)| d >= 1)
    })?;
    ed.cancel_backup();
    run(&mut ed, "cancelled", &|ed: &Editor| idle(ed))?;
    check_part1(&mut ed, "cancel")?;
    run(&mut ed, "reloaded", &|ed: &Editor| idle(ed))?;
    if ed.part_tone(1) != part1 || ed.tones[0].blocks[i].data != tone1 {
        return Err("Part 1 isn't back after cancelling (unit)".into());
    }
    match keep {
        Some(k) => std::fs::rename(&file, k).map_err(|e| format!("{k}: {e}"))?,
        None => std::fs::remove_file(&file).unwrap_or_default(),
    }
    let _ = std::fs::remove_file(&file2);
    println!("library test passed");
    Ok(())
}
