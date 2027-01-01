# Changelog

## v1.4.1 — 2026-12-31

A fix for Compare Scenes. Everything new in 1.4.0 has now been tested on an AE-30 and an AE-20.

### Fixed

- Compare Scenes no longer lists the leftover settings of an effect that is set to Thru (the instrument rewrites them when a scene is stored, so a copied scene showed dozens of false differences).

### Installing

- **From 1.2.x or later:** choose **Update available** in the status bar (or **Check for Updates…**) and **Install and Relaunch**.
- **macOS:** or open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** or unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings, setlists and favorites carry over.

## v1.4.0 — 2026-12-31

Organize your user scenes, copy and paste settings, print a setlist, compare scenes side by side, watch your breath as you play, and make variations of a tone.

### Added

- **Move, swap and copy user scenes:** right-click (long-press) a user scene ▸ **Move to…**, **Swap with…** or **Copy to…**, or on a computer drag it onto another slot in the scene list. Move puts the scene in the new slot and shifts the scenes in between by one; swapping with an empty slot moves a scene without shifting anything. The scenes involved are first saved as a safety backup in the app's settings folder (`backups/`), then written and each one read back to check it. Favorites, tags and setlist entries follow the scenes they were on.
- **Copy and paste:** a **Copy/Paste** menu on the Parts, Effects, Controllers and Tone pages copies a part (with its EQ and MFX), one effect or all effects, one controller's assignments or all of them, or a tone, and pastes it into another part, effect or controller, or into another scene after you pick it. A paste is one Undo step.
- **Print a setlist:** **Print Setlist…** (setlist ⋯ menu, File/☰ menu) opens the setlist in your web browser as a page to print or save as a PDF: song, scene, where it plays from and notes, in large type.
- **Notes for setlist entries:** right-click an entry ▸ **Notes…**. They show on the Live tab while the entry plays, on the printed setlist, and when you hover the entry, and they travel with exported setlist files.
- **Compare Scenes…** (Edit/☰ menu, or right-click a user scene ▸ **Compare with current scene…**): lists every setting that differs between two scenes, by part and section. Each side can be the current scene (with your edits, updated as you edit), the original as loaded, any user scene, or a scene from a `.syx` file or backup.
- **Breath monitor** (System tab): a graph of the breath values the Aerophone sends as you play, with the peak and how often you reach the top, next to Breath Curve and Breath Adjust, so you can change a setting and play again to hear and see the difference.
- **Variation** (Tone tab): nudges the tone's filter, amp envelope times, LFO, character (unison detune, pulse width, drift) and effect settings by a random amount (subtle, medium or bold). Each press is one Undo step, and Compare with Original plays the tone as it was. Waves, switches and routing never change.

### Installing

- **From 1.2.x or 1.3.x:** choose **Update available** in the status bar (or **Check for Updates…**) and **Install and Relaunch**.
- **macOS:** or open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** or unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings, setlists and favorites carry over.

## v1.3.1 — 2026-12-29

Easier-to-read labels.

### Fixed

- Parameter names are shown in full instead of being cut off with “…”: each list's label column is as wide as its longest name (on a narrow window it stops at about half the width, and hovering a name that's still shortened shows all of it).
- The **Breath** and **Bend** readouts in the status bar keep a fixed width, so they no longer jump around as the values change.
- In German, the library's **Wiederherstellen…** button could be hidden below the scene list when the buttons wrapped onto a third row.
- Better German wording.

### Installing

- **From 1.2.x or 1.3.0:** choose **Update available** in the status bar (or **Check for Updates…**) and **Install and Relaunch**.
- **macOS:** or open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** or unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and setlists carry over.

## v1.3.0 — 2026-12-29

Back up your user tones and System settings, take setlists to another computer or device, compare your edits with the original, mark favorites, step through a setlist with a pedal or page turner, and use the editor in German or Japanese.

### Added

- **Back up user tones and System settings:** **Back Up…** now offers user scenes, user tones and System settings, all in one `.syx` file. The AE-30 has no way to read a stored tone directly, so each tone is chosen for Part 1 and read from there; afterwards Part 1 gets its own tone back, unsaved edits included (also when you cancel). Tones with names are backed up (all 512 slots over a Bluetooth connection on Windows, where the names can't be read).
- **Restore tones and System settings:** **Restore…** lists what a backup holds (scenes, user tones, System settings) with a checkbox for each. It writes System settings first, then tones, then scenes, and reads each one back to check it. System settings are only restored when you tick them, and the editor asks once more before writing them. A backup made on an AE-30 restores to an AE-20 without the Thumb Pad and Motion settings, and the other way round an AE-30 keeps its own.
- **Setlist files:** **Export Setlist…** saves the setlist shown as one `.aesetlist` file, with every entry's song name and its own copy of the scene; **Import Setlist…** adds such a file as a new setlist (numbered if the name is taken), to move a setlist to another computer or device. Both are in the setlist's ⋯ menu and the File (macOS) / ☰ menu. An imported setlist uses empty user scenes like any other, once you pick its edited entries.
- **Export Tones to ZENOLOGY…:** writes user tones as a ZENOLOGY tone bank (`.bin`, up to 128 tones per file; pick the range, named tones by default). The tones are read from the instrument through Part 1 like a backup, with Part 1 put back afterwards. **Convert Backup Tones to ZENOLOGY…** (also **Export to ZENOLOGY…** in the Restore window) does the same with the tones in a backup file, without the instrument. Settings the AE-20/AE-30 doesn't have, and Velocity Control, PMT Level Curve and Portamento Curve Type, get ZENOLOGY's defaults.
- **A/B compare:** once a scene has edits, an **A | B** switch appears in the top bar. **B** puts the original on the instrument (the scene as it was loaded or last saved, its tones included) so you can hear the difference, **A** brings your edits back; only what differs is sent. While **B** plays, the scene can't be edited or saved (you'd be changing the original), so switch back to **A** first. **Compare with Original** (⌘B on the Mac) and **Use Current as Original** (sets a new compare point) are in the Edit (macOS) / ☰ menu and the switch's right-click / long-press menu. Choosing another scene, reloading or restoring ends the comparison.
- **Favorites and tags:** right-click (or long-press) a scene in the scene list or a tone in the tone picker to **Add to Favorites** (★) or give it **Tags…** (comma-separated, or tap tags you've used before). The **★** chip shows only favorites and the tag menu one tag, in the scene list and in the tone picker (there across all banks); search also finds tags. Preset scenes and tones are remembered by their number; a user scene or tone by its slot and name, so if the slot gets another scene or tone the mark goes rather than passing to it (saving a scene or tone over itself under a new name keeps it). Marks are kept separately for the AE-20 and the AE-30, in `favorites.txt` with your settings; demo mode has its own and never saves them.
- **Pedals & page turners:** Settings/Preferences ▸ **Pedals & Page Turners** sets which keys and MIDI messages step to the next or previous setlist entry (as the Next/Previous buttons do), and optionally to the next or previous scene. Keys (default: Page Down, → or Space for next, Page Up or ← for previous; what most page-turner pedals send) work on the Live tab, not while you type in a text field or a dialog is open, and holding one down doesn't repeat. **Learn** takes the next key pressed, **Clear** removes them. MIDI: **Learn** takes the next Note On, controller or Program Change, from the Aerophone itself (for instance S1/S2 set to send a CC) or from a **Control input** port, such as a MIDI pedal board; a controller counts when it goes to 64 or above, once per press. MIDI works on every tab. A press lights up the setlist entry and the Next/Previous button for a moment so you can see it arrived. One switch turns it all off.
- **German and Japanese:** the editor now speaks Deutsch and 日本語 as well as English. It follows the system language; Settings/Preferences ▸ **Language** picks one (System, English, Deutsch, 日本語) and switches at once, menus included. Parameter names and values stay as the instrument shows them (Roland's own names), and the command line stays English. Japanese uses the system's Japanese font (Hiragino on macOS, Yu Gothic/Meiryo on Windows, Noto Sans CJK on Linux); without one the editor stays in English.
- Command line: `backup FILE.syx … --tones --system`, `restore FILE.syx … --tones --system`, `tones-to-zenology BACKUP.syx FILE.bin [FIRST LAST]` and `compare-test` (A/B on the Temporary Scene, read back from the unit; nothing stored).

### Changed

- The menu items are now **Back Up…** and **Restore Backup…**. Older scene backups still restore as before.
- The ↑ and ↓ keys no longer step through the setlist by default (→ and Space now do); add them back with **Learn** if you used them.

### Installing

- **From 1.2.x:** choose **Update available** in the status bar (or **Check for Updates…**) and **Install and Relaunch**.
- **macOS:** or open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** or unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and setlists carry over.

## v1.2.1 — 2026-12-19

A small fix for the update notice.

### Fixed

- **Skip This Version** now also clears **Update available** from the status bar right away, instead of leaving it there until the editor is restarted.

### Installing

- **From 1.2.0:** choose **Update available** in the status bar (or **Check for Updates…**) and **Install and Relaunch**.
- **macOS:** or open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** or unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and setlists carry over.

## v1.2.0 — 2026-12-16

The editor now keeps itself up to date.

### Added

- **Updates:** once a day the editor checks GitHub for a new version and shows **Update available** in the status bar. **Install and Relaunch** downloads it, checks it, puts it in place of the old version and opens it again; settings and setlists stay. Nothing is installed without asking. On macOS the new version must be signed by the same developer, and the app updates itself from the Applications folder (or another folder you can change). Turn the daily check off in Settings ▸ Updates, or check any time with **Check for Updates…** (app menu on macOS, ☰ menu on Windows).

### Changed

- **Tall, narrow windows** use the compact layout, so the page isn't squeezed between the side panels.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- This version has to be installed by hand once; later versions can install themselves.
- Your settings and setlists carry over.

## v1.1.0 — 2026-12-08

Setlists for the stage: song names and bigger rows. Tones can now go to and from ZENOLOGY.

### Added

- **Song names in setlists:** give each setlist entry the name of the song it's for (right-click an entry ▸ Song name…). The setlist shows the song in large type with the scene name under it, and the Live tab shows it while that entry plays.
- **Setlist size:** the setlist's ⋯ menu ▸ Row size (or Settings ▸ Setlist size) makes the setlist entries Small, Medium, Large or Extra large, to read them from a distance on stage. The setlist panel widens to match.
- **ZEN-Core tone files (.svz):** the Tone tab can export a part's tone as a `.svz` file, the format ZENOLOGY and other ZEN-Core instruments use, and import one onto a part (Save Tone… then stores it). Tested on an AE-30: a tone exported from the instrument matches ZENOLOGY's own export byte for byte. Three minor settings (Velocity Control, PMT Level Curve, Portamento Curve Type) aren't carried over yet. Import also reads ZENOLOGY's `.bin` tone exports.

### Fixed

- **Settings in small windows:** the Settings window stays on screen and scrolls when the window is small.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and setlists carry over. Setlists saved with song names still open in older versions (without the song names).

## v1.0.1 — 2026-12-01

### Fixed

- **Save dialogs:** the Name box looked like plain text, so it wasn't clear you could rename a scene or tone when saving. Text boxes now have a visible background everywhere.
- **Small windows:** the Save Scene and Save Tone dialogs fit the window, with Save and Cancel right under the name.
- **New/Rename setlist:** typing with an input method (for example Japanese or Chinese) was interrupted on every frame.
- The tone picker's note about Bluetooth no longer says "on Windows" only.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and setlists carry over.

## v1.0.0 — 2026-11-28

Aerophone Editor 1.0: Windows now connects over Bluetooth MIDI as well as USB, and the app fits small windows.

### Added

- **Bluetooth MIDI on Windows:** pair the AE-30 or AE-20 in Windows Settings ▸ Bluetooth (choose the device named just "AE-30"/"AE-20", not the AUDIO one) and the app finds it. Over Bluetooth on Windows the app asks for one small piece at a time, which Windows needs to keep the link working: the first load takes about a minute on the AE-30, and switching scenes a few seconds. Tested on both instruments.
- **Compact layout for small windows:** below about 760 × 520 points the window switches to one column. The scene list and setlist open full-window with a Done button, the tabs scroll sideways, the Live tab gets a Previous · current entry · Next bar at the bottom, and the Controllers and Effects lists become menus. Windows can now be made as small as 360 × 360.
- **Demo mode** starts with a "Demo Gig" setlist, and its scenes use real tones and breath assignments.

### Fixed

- **Bluetooth connections stay up:** the app looked for ports every two seconds in a way that could make the Bluetooth MIDI link drop and reconnect over and over. It now keeps one connection to the system's MIDI service, reads scenes block by block over Bluetooth, and only gives up on a port after it's been missing twice.
- **Keeps trying after "didn't answer":** if the instrument didn't answer the first time (for example right after Bluetooth pairing), the app used to stop looking. Now it tries again every two seconds.
- **Connection screen** fits narrow windows.
- The selected entry on the Controllers tab was unreadable when that controller had no assignments.
- **Windows: the app didn't open on some PCs** (for example with Intel graphics). It now uses DirectX 12, or OpenGL where that isn't available, and if it can't start it says why in a message box instead of closing silently.
- **Windows: an instrument switched off or unplugged** no longer stops the app from finding another one, and an unplugged instrument is found again when it's plugged back in.
- The ☰ and moon symbols show on Windows.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- **AE-20/AE-30 over USB:** set the USB Driver to Generic (System menu) and switch the instrument off and on before connecting.
- Your settings and setlists carry over.

## v0.7.0 — 2026-11-27

Aerophone Editor now works with the Aerophone AE-20, and setlists made on one instrument play correctly on another.

### Added

- **Works with the Aerophone AE-20:** tested on a real AE-20 (loading, live editing, scene and tone names, saving scenes, setlists). With an AE-20 connected, the AE-30's Thumb Pad and Motion settings are hidden and the app says "AE-20" where it names the instrument. Set the AE-20's USB Driver to Generic, as with the AE-30.

### Fixed

- **Setlists made on another instrument:** an unedited setlist entry used to switch to its scene by slot number only, so on a second Aerophone (or after that slot was overwritten) it played whatever scene is there and copied it over the entry. Now it checks the slot still holds a scene with that name; if not, it plays its own copy, stored in a free user scene like an edited entry.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- **AE-20:** set its USB Driver to Generic (System menu) and switch it off and on before connecting.
- Your settings and setlists carry over.

## v0.6.0 — 2026-11-26

On the Live tab you can now hide the side panels and give the knobs the whole window.

### Added

- **Fold away the side panels on the Live tab:** the « and » buttons hide the scene list and the setlist, so the effect knobs get the whole window. A thin strip at the edge opens them again, and the app remembers your choice. Page-turner pedals keep stepping through the setlist while it's hidden.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications, replacing the old version. The app is signed and notarized by Apple.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and setlists carry over.

## v0.5.0 — 2026-11-26

The editor is now called Aerophone Editor, the Mac version is signed and notarized by Apple, and a demo mode lets you try it without an AE-30.

### Added

- **Demo mode:** try every screen without an AE-30. Click **Try Demo** on the connection screen (or choose Demo Mode from the menu) to work with a simulated AE-30 that has a few demo scenes. Nothing is sent over MIDI, and your setlists aren't touched.
- **Opens where you left off:** the app starts on the tab you used last (Live the first time).

### Changed

- **New license:** the source is now under the PolyForm Strict License 1.0.0 (read and use noncommercially; no changes or redistribution). v0.4.0 and earlier stay under the GPL v3.
- **Bigger knobs on the Live tab:** the four effect cards grow with the window and switch to a 2×2 grid on tall screens.
- **Notices a disconnected AE-30:** when the USB cable is pulled or Bluetooth drops, the app now shows the connection screen and reconnects by itself when the AE-30 is back. Before, it kept showing the old connection.
- **New name: Aerophone Editor.** The app, its files (`AerophoneEditor.exe`, `AerophoneEditor-<version>.dmg`), the command-line tool (`aerophoneeditor`) and the GitHub repository (`ericdano/AerophoneEditor`; the old address redirects) are renamed. The app ID is now `com.ericdannewitz.aerophoneeditor`. Your settings, setlists and preset name cache move to the new settings folder automatically on first launch.

### Installing

- **macOS:** open the `.dmg` and drag **Aerophone Editor** to Applications. The app is signed and notarized by Apple, so it opens without warnings. You can delete the old "AE-30 Patch Editor" app.
- **Windows:** unzip and run `AerophoneEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings, setlists and preset name cache move over automatically on first launch.

## v0.4.0 — 2026-11-26

The Live tab now keeps several named setlists, and you can remove entries in bulk.

### Added

- **Setlists:** keep several named playlists on the Live tab. Create, rename and delete them from the ⋯ menu, and switch with the setlist menu. Reserved user scenes are shared between setlists, so no two entries use the same one. Your existing playlist becomes "Setlist 1".
- **Select mode:** tick entries to remove several at once, or clear a whole setlist (with a confirmation). Removed entries free their reserved user scenes for reuse. The scenes on the AE-30 aren't changed.

### Installing

- **macOS:** open the `.dmg` and drag the app to Applications, replacing the old version. The app isn't notarized yet, so the first time, Control-click it and choose **Open** (or go to System Settings ▸ Privacy & Security ▸ **Open Anyway**).
- **Windows:** unzip and run `AE30PatchEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and playlist carry over.

## v0.3.0 — 2026-11-26

This release adds a Live screen for playing on stage, with a playlist of your scenes.

### Added

- **Live tab** (the first tab, ⌘1/Ctrl+1): the scene's name in large type, big knobs for Reverb, Chorus, Delay and Color (the insert effect) with a type menu under each, and sliders for Level and Dark/Bright. Picking an effect type switches it on, and Color routes the active parts through the insert effect. The Color knob sets the setting that means "how much" for its type (Drive, Balance, Depth and so on), and a note appears when an effect is on but no part sends to it.
- **Playlist:** add scenes for a gig, then switch with a click, Previous/Next, the arrow keys or Page Up/Down (which most page-turner pedals send). Each entry keeps its own copy of the scene, including tweaks made while it plays. Unchanged entries select their original scene. An edited entry is stored in an empty user scene when you next pick it, counting down from U12-50 and using only slots named INIT SCENE, so later picks are instant. The playlist is saved between sessions.
- `ae30edit playlist-test FILE.syx`: checks the playlist on the AE-30 using U12-50 (only if it's empty), then restores it.

### Verified on the AE-30

- Storing a scene and restoring a backup work over Bluetooth MIDI on macOS.

### Installing

- **macOS:** open the `.dmg` and drag the app to Applications, replacing the old version. The app isn't notarized yet, so the first time, Control-click it and choose **Open** (or go to System Settings ▸ Privacy & Security ▸ **Open Anyway**).
- **Windows:** unzip and run `AE30PatchEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings carry over.

## v0.2.1 — 2026-11-26

The AE-30 Patch Editor now has its own app icon. Everything else is as in v0.2.0; see below for its features.

### Added

- **App icon:** used for the window, the Dock, the About box, the macOS app and the Windows `.exe` (which now also shows its version and description in Explorer). `rust/scripts/make-icons.py` makes the icon files from `ae30-app/assets/icons/icon-source.png`.

### Installing

- **macOS:** open the `.dmg` and drag the app to Applications, replacing the old version. The app isn't notarized yet, so the first time, Control-click it and choose **Open** (or go to System Settings ▸ Privacy & Security ▸ **Open Anyway**). If the Dock still shows a blank icon, restart the Dock or log out and back in.
- **Windows:** unzip and run `AE30PatchEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings carry over.

## v0.2.0 — 2026-11-26

This release adds restoring backups to the AE-30, and confirms on a real AE-30 that every store command works.

### Added

- **Restore Scenes:** write the scenes from a `.syx` backup (or single scene files) back to the AE-30, either to their own slots or one after another from a chosen slot. Choose which scenes to include; any named scene about to be replaced is flagged first. Each scene is read back and checked byte for byte. Values the AE-30 changes while saving are written back directly, and settings it manages itself (unused effects) are recognised. About 3 seconds per scene, with progress and Cancel in the status bar. Available from File ▸ Restore Scenes…, the ☰ menu, the library's Restore… button and `ae30edit restore`.

### Verified on the AE-30

- Saving a part's tone to a user tone slot, and storing System settings, both survive a power cycle.

### Installing

- **macOS:** open the `.dmg` and drag the app to Applications, replacing the old version. The app isn't notarized yet, so the first time, Control-click it and choose **Open** (or go to System Settings ▸ Privacy & Security ▸ **Open Anyway**).
- **Windows:** unzip and run `AE30PatchEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**.
- Your settings and cached preset names carry over from v0.1.0.

### Known limitations

- The Windows build hasn't been tested on a Windows PC yet.
- SuperNATURAL Acoustic tones and drum kits can be chosen but not edited inside, and Part 5's tone can't be edited.
- Backups and restore cover user scenes, not user tones. A restored scene that uses a user tone plays whatever tone is in that slot now.

## v0.1.0 — 2026-11-25

First release of the AE-30 Patch Editor, a scene and tone editor for the Roland Aerophone Pro AE-30. Changes are sent to the instrument as you make them, so you hear each edit immediately. Nothing is stored on the AE-30 until you save.

### Editing

- **Scene:** a five-part mixer with part on/off, Lead/Drone, tone, level, pan, octave and reverb/chorus/delay sends, plus tempo, transpose, volume, bend and bite ranges, control sources and harmony.
- **Parts:** every part setting, including tuning, sound offsets (cutoff, resonance, envelope, vibrato), mono/poly, legato, portamento, unison, key and velocity ranges, X-Fade, scale tune, receive switches and part EQ.
- **Effects:** a signal-flow overview, and the controls for each type of the part MFX, IFX, chorus, delay and reverb.
- **Controllers:** breath, bite, S1/S2, side keys, wheel, thumb pad and motion assignments, for both the internal sound and MIDI Out, each with its response curve. The breath curve shows a live dot while you play.
- **Tone:** a ZEN-Core tone editor covering oscillator (PCM/VA/SuperSAW), pitch, filter, amp, envelopes you edit by dragging, two LFOs with step sequencer, matrix control, partial EQ, unison and structure, and the tone's own effect.
- **System:** the AE-30's global settings, with a button to store them.
- Undo and redo for every edit.
- A tone picker covering Preset A/B/C, SuperNATURAL, drum kits and user tones. Clicking a tone plays it straight away.

### Library

- Searchable lists of the 600 user and 480 preset scenes; clicking one switches the AE-30 to it.
- Save the current scene to any user slot, or a part's tone to any of the 512 user tone slots.
- Import and export single scenes as `.syx` files.
- Back up your named user scenes, or all 600, to one `.syx` file, at about 1.3 seconds per scene.

### Live

- Breath and pitch bend meters and the playing note in the status bar.
- Changes made on the AE-30's own panel appear in the editor.
- The editor finds the AE-30 by itself and reconnects after unplugging or power-cycling.

### Mac and Windows

- On macOS: a native menu bar with standard shortcuts, a unified title bar, and a universal app for Apple Silicon and Intel.
- On Windows 10/11: the same commands in a ☰ menu.
- Preferences: theme (match system, light or dark), accent colour, corner roundness, interface size, slider style, knob speed, and hiding empty scene slots.

### Command line

`ae30edit help` lists the tools for checking the connection, reading memory and backing up without the window.

### Installing

- **macOS:** open the `.dmg` and drag the app to Applications. The app isn't notarized yet, so the first time, Control-click it and choose **Open** (or go to System Settings ▸ Privacy & Security ▸ **Open Anyway**).
- **Windows:** unzip and run `AE30PatchEditor.exe`. If SmartScreen appears, choose **More info ▸ Run anyway**. If Windows doesn't see the AE-30, install Roland's USB driver or set the AE-30's USB driver mode to Generic.
- Close Roland's Aerophone app while using the editor, so the two don't conflict.

### Known limitations

- The Windows build hasn't been tested on a Windows PC yet.
- SuperNATURAL Acoustic tones and drum kits can be chosen but not edited inside. Roland doesn't publish their parameters, and its own app has the same limit.
- Part 5's tone can't be edited (the AE-30 has temporary tones for parts 1–4 only).
- Restoring a backup to the AE-30 isn't built yet; backups can be inspected and individual scenes imported. (Added since: see Unreleased.)
- The user-tone and System store commands are reverse-engineered and less tested than scene saving, which has been tested on an AE-30. (Both verified since.)

### Credits

- Parameter data from [aerophoneCompanion](https://github.com/wrongwaycorrigan/aerophoneCompanion) (MIT), built from Roland's published documents.
- Inter font, under the SIL Open Font License.
- Not affiliated with Roland.

Copyright © 2027 Eric Dannewitz · [Buy me a coffee](https://buymeacoffee.com/ericdannewitz)
