# Aerophone Editor

A scene and tone editor for the Roland Aerophone Pro AE-30 and Aerophone AE-20 (both tested), written in Rust. It talks to the instrument over USB MIDI (or Bluetooth MIDI on macOS) using Roland's SysEx protocol. Every change is sent to the instrument as you make it, so you hear it immediately.

Copyright © 2027 Eric Dannewitz. If you find it useful, you can [buy me a coffee](https://buymeacoffee.com/ericdannewitz).

## Features
- **Live:** a performance screen with the scene's name, big knobs for reverb, chorus, delay and Color (the insert effect) with a type menu under each, and sliders for level and dark/bright. On the right, named setlists hold your scenes for each gig (create, rename, switch and delete them from the setlist menu; Select lets you tick entries to remove, or clear a whole setlist); click an entry, or use Page Up/Down, ← → or Space (most page-turner pedals send these), to switch. Each entry keeps its own copy of the scene, including tweaks you make while it plays. Nothing is stored until you pick an edited entry again: it is then saved in an empty user scene, counting down from U12-50 (only slots named INIT SCENE are used), so later picks are instant. A setlist made on one instrument also works on another: an entry whose scene isn't in the same slot there plays from its own copy. **Export Setlist…** saves a setlist (song names and scene copies included) as one `.aesetlist` file and **Import Setlist…** adds it on another computer or device.

  <img src="docs/images/live.png" width="70%">
  
- **Scene:** a five-part mixer with level, pan, octave and reverb/chorus/delay sends, plus tempo, transpose, bend and bite ranges, control sources and harmony.

  <img src="docs/images/scene.png" width="70%">

- **Parts:** every part setting, including tuning, sound offsets, mono/poly, portamento, key and velocity ranges, X-Fade, scale tune, receive switches and part EQ.

  <img src="docs/images/parts.png" width="70%">

- **Effects:** a signal-flow overview and the controls for each type of the part MFX, IFX, chorus, delay and reverb.

  <img src="docs/images/effects.png" width="70%">

- **Controllers:** breath, bite, S1/S2, side keys, wheel, thumb pad and motion, for both the internal sound and MIDI Out, each with its response curve.

  <img src="docs/images/controllers.png" width="70%">

- **Tone:** a ZEN-Core tone editor covering oscillators, pitch, filter, amp, envelopes you can drag, two LFOs, matrix control, partial EQ, structure and the tone's effect. Tones go to and from **ZENOLOGY**: Import… loads a ZEN-Core `.svz` tone file or a ZENOLOGY `.bin` tone export onto a part, and Export… writes the part's tone as a `.svz` file that ZENOLOGY opens.

  <img src="docs/images/tone.png" width="70%">

- **System:** the instrument's global settings.

  <img src="docs/images/system.png" width="70%">

- **Library:**
  - searchable user and preset scene lists
  - **favorites and tags:** star scenes and tones (user and preset) and give them tags from their right-click (long-press) menu, then show only favorites (★) or one tag in the scene list and the tone picker; search finds tags too. Kept separately for the AE-20 and the AE-30
  - saving to a user scene or user tone
  - import and export of `.syx` scene files
  - import of ZENOLOGY tones (`.svz` and `.bin`) and export as `.svz`; Save Tone… stores an imported tone in a user tone
  - **Export Tones to ZENOLOGY…:** up to 128 user tones in one ZENOLOGY tone bank (`.bin`), read from the instrument or (**Convert Backup Tones to ZENOLOGY…**) taken from a backup file without it
  - a backup of user scenes, user tones and System settings to a single `.syx` file, and restoring any of them with every scene, tone and setting read back and checked (user tones are read and checked through Part 1, which is put back as it was afterwards)
- **A/B compare:** while you edit, the **A | B** switch in the top bar (or **Compare with Original**, ⌘B) flips the instrument between your edits (A) and the scene as loaded or last saved (B), sending only what differs. Editing waits until you switch back to A; **Use Current as Original** sets a new compare point.
- **Pedals & page turners:** choose in Preferences which keys and MIDI messages step through the setlist (or the scenes): **Learn** takes the next key, or the next note, controller or program change from the Aerophone (S1/S2) or from a second MIDI input such as a pedal board. The setlist lights up briefly with each press.
- **Live feedback:** breath and pitch bend meters, the playing note, and edits made on the AE-30's panel appear in the editor.
- **Mac and Windows:** a native menu bar and unified title bar on macOS, and a menu in the window on Windows. Preferences cover language, theme, accent colour, corners, interface size and knob speed.
- **English, Deutsch, 日本語:** the interface follows the system language or the one chosen in Preferences (instrument parameter names stay Roland's own, as on the instrument).

## Building

You need [Rust](https://rustup.rs) installed.

```bash
cd rust
cargo run --release --bin aerophoneeditor            # the editor
cargo run --release --bin aerophoneeditor -- help    # command-line tools (probe, backup, …)
cargo test
```

Packages:

- `rust/scripts/build-macos.sh`: a universal `Aerophone Editor.app` and `.dmg`
- `rust/scripts/build-windows.sh`: a Windows 10/11 zip, cross-compiled on macOS (needs `rustup target add x86_64-pc-windows-gnu` and `brew install mingw-w64`)

## Connecting the AE-30

Connect it by USB. If your computer doesn't see it, set the instrument's USB Driver to Generic (in its System menu) and switch it off and on, or install Roland's USB driver. Close Roland's phone app while editing, so the two don't conflict. The editor finds the AE-30 or AE-20 automatically and reconnects if you unplug it.

### Bluetooth (macOS)

Bluetooth MIDI works on macOS, even though Roland only lists iOS for it. It is slower than USB, but loading, live editing and backups all work.

1. Unplug the USB cable and turn on Bluetooth on the AE-30.
2. Open **Audio MIDI Setup**, choose **Window → Show MIDI Studio**, and click the **Bluetooth** icon in the toolbar. (Pairing in System Settings → Bluetooth does not set up MIDI.)
3. Find the AE-30 in the list and click **Connect**.

The AE-30 then appears as "AE-30 Bluetooth", and the editor finds it automatically. If USB is also connected, the editor uses USB. To choose Bluetooth instead, start it with `--port Bluetooth`.

Windows does not support Bluetooth MIDI devices through the standard MIDI system the editor uses, so connect by USB there.

## Protocol notes

[`AE30_SYSEX_NOTES.md`](AE30_SYSEX_NOTES.md) documents the SysEx protocol, the address map, and the behaviour found by testing on a real AE-30.

## Licence and credits

Copyright 2027 Eric Dannewitz. The source is available under the [PolyForm Strict License 1.0.0](LICENSE): you may read it and use the app for any noncommercial purpose, but you may not change the code, build new works from it, or redistribute it. Versions up to and including v0.4.0 were released under the GNU GPL v3 or later, and those releases stay under that license.

- The parameter tables (`rust/aerophone-core/data/ae30.json`) are generated by `tools/gen_data.py` from the [aerophoneCompanion](https://github.com/wrongwaycorrigan/aerophoneCompanion) project (MIT), which built them from Roland's published MIDI Implementation, Parameter Guide and Scene List.
- The Inter font is under the SIL Open Font License.

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for both notices.

This project is not affiliated with or endorsed by Roland Corporation. "Roland" and "Aerophone" are trademarks of Roland Corporation.
