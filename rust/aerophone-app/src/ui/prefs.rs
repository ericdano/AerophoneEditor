//! Preferences, kept as `key=value` lines in `prefs.txt` in the OS config
//! folder (macOS: ~/Library/Application Support/com.ericdannewitz.AerophoneEditor,
//! Windows: %APPDATA%\ericdannewitz\AerophoneEditor\config).

use eframe::egui::{Color32, Key};

use crate::control::{Action, Trigger};
use crate::i18n::{mark, tr, Lang};

use super::commands::ThemeChoice;
use super::theme::{Look, MAX_CORNERS, SCALES};
use super::Tab;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnobSpeed {
    Slow,
    Normal,
    Fast,
}

impl KnobSpeed {
    /// Labels are English; show them with `tr`.
    pub const ALL: [(KnobSpeed, &'static str); 3] = [
        (KnobSpeed::Slow, mark("Slow")),
        (KnobSpeed::Normal, mark("Normal")),
        (KnobSpeed::Fast, mark("Fast")),
    ];

    /// Pixels of mouse travel for a knob's whole range.
    pub fn pixels(self) -> f32 {
        match self {
            KnobSpeed::Slow => 300.0,
            KnobSpeed::Normal => 160.0,
            KnobSpeed::Fast => 90.0,
        }
    }

    fn key(self) -> &'static str {
        match self {
            KnobSpeed::Slow => "slow",
            KnobSpeed::Normal => "normal",
            KnobSpeed::Fast => "fast",
        }
    }
}

/// How big the setlist entries are drawn (to read them from a distance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetlistSize {
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl SetlistSize {
    pub const ALL: [(SetlistSize, &'static str); 4] = [
        (SetlistSize::Small, mark("Small")),
        (SetlistSize::Medium, mark("Medium")),
        (SetlistSize::Large, mark("Large")),
        (SetlistSize::ExtraLarge, mark("Extra large")),
    ];

    /// Factor for the entries' text and row height.
    pub fn scale(self) -> f32 {
        match self {
            SetlistSize::Small => 1.0,
            SetlistSize::Medium => 1.25,
            SetlistSize::Large => 1.6,
            SetlistSize::ExtraLarge => 2.0,
        }
    }

    fn key(self) -> &'static str {
        match self {
            SetlistSize::Small => "small",
            SetlistSize::Medium => "medium",
            SetlistSize::Large => "large",
            SetlistSize::ExtraLarge => "xlarge",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub theme: ThemeChoice,
    pub look: Look,
    pub knob_speed: KnobSpeed,
    /// Leave INIT SCENE slots out of the scene list.
    pub hide_empty: bool,
    /// The tab that was open last; the app opens on it.
    pub tab: Tab,
    /// Live tab: whether the scene library and setlist panels are open.
    pub live_library: bool,
    pub live_setlist: bool,
    /// Size of the setlist entries.
    pub setlist_size: SetlistSize,
    /// Look for a new version once a day (macOS, Windows).
    pub check_updates: bool,
    /// Pedals & page turners: keys and MIDI messages that step through the
    /// setlist (see `control.rs`).
    pub pedals: bool,
    /// Per [`Action`] (by [`Action::index`]): its keys and MIDI triggers.
    pub keys: [Vec<Key>; 4],
    pub midi: [Vec<Trigger>; 4],
    /// The extra MIDI input for control messages (port label).
    pub control_port: Option<String>,
    /// The interface language; `None` follows the system.
    pub lang: Option<Lang>,
}

/// Keys page turners send: next = Page Down, → or Space; previous = Page
/// Up or ←. No keys for the scene steps.
pub fn default_keys() -> [Vec<Key>; 4] {
    [
        vec![Key::PageDown, Key::ArrowRight, Key::Space],
        vec![Key::PageUp, Key::ArrowLeft],
        vec![],
        vec![],
    ]
}

/// A key as Preferences shows it.
pub fn key_label(k: Key) -> &'static str {
    match k {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::PageUp => tr("Page Up"),
        Key::PageDown => tr("Page Down"),
        _ => k.name(),
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            theme: ThemeChoice::System,
            look: Look::default(),
            knob_speed: KnobSpeed::Normal,
            hide_empty: false,
            tab: Tab::Live,
            live_library: true,
            live_setlist: true,
            setlist_size: SetlistSize::Small,
            check_updates: true,
            pedals: true,
            keys: default_keys(),
            midi: Default::default(),
            control_port: None,
            lang: None,
        }
    }
}

fn path() -> Option<std::path::PathBuf> {
    let dirs = crate::paths::dirs()?;
    Some(dirs.config_dir().join("prefs.txt"))
}

fn parse_hex(v: &str) -> Option<Color32> {
    let n = u32::from_str_radix(v.trim().trim_start_matches('#'), 16).ok()?;
    (v.trim().trim_start_matches('#').len() == 6)
        .then(|| Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

impl Prefs {
    pub fn parse(text: &str) -> Self {
        let mut p = Prefs::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "theme" => {
                    if let Some(&(t, _)) = ThemeChoice::ALL.iter().find(|(t, _)| t.key() == v) {
                        p.theme = t;
                    }
                }
                "accent" => p.look.accent = parse_hex(v),
                "corners" => {
                    if let Ok(n) = v.parse::<u8>() {
                        p.look.corners = n.min(MAX_CORNERS);
                    }
                }
                "scale" => {
                    if let Some(n) = v.parse::<u32>().ok().filter(|n| SCALES.contains(n)) {
                        p.look.scale = n as f32 / 100.0;
                    }
                }
                "slider_fill" => p.look.slider_fill = v != "0",
                "knob_speed" => {
                    if let Some(&(s, _)) = KnobSpeed::ALL.iter().find(|(s, _)| s.key() == v) {
                        p.knob_speed = s;
                    }
                }
                "hide_empty" => p.hide_empty = v == "1",
                "setlist_size" => {
                    if let Some(&(s, _)) = SetlistSize::ALL.iter().find(|(s, _)| s.key() == v) {
                        p.setlist_size = s;
                    }
                }
                "check_updates" => p.check_updates = v != "0",
                "live_library" => p.live_library = v != "0",
                "live_setlist" => p.live_setlist = v != "0",
                "tab" => {
                    if let Some(t) = Tab::from_key(v) {
                        p.tab = t;
                    }
                }
                "pedals" => p.pedals = v != "0",
                "control_port" => p.control_port = (!v.is_empty()).then(|| v.to_string()),
                "language" => p.lang = Lang::from_locale(v),
                k => {
                    for a in Action::ALL {
                        if k == format!("keys_{}", a.key()) {
                            p.keys[a.index()] =
                                v.split_whitespace().filter_map(Key::from_name).collect();
                        } else if k == format!("midi_{}", a.key()) {
                            p.midi[a.index()] =
                                v.split_whitespace().filter_map(Trigger::parse).collect();
                        }
                    }
                }
            }
        }
        p
    }

    pub fn to_text(&self) -> String {
        let mut t = format!("theme={}\n", self.theme.key());
        if let Some(c) = self.look.accent {
            t += &format!("accent={:02x}{:02x}{:02x}\n", c.r(), c.g(), c.b());
        }
        t += &format!(
            "corners={}\nscale={}\nslider_fill={}\nknob_speed={}\nhide_empty={}\n",
            self.look.corners,
            (self.look.scale * 100.0).round() as u32,
            u8::from(self.look.slider_fill),
            self.knob_speed.key(),
            u8::from(self.hide_empty),
        );
        t += &format!(
            "tab={}\nlive_library={}\nlive_setlist={}\nsetlist_size={}\n",
            self.tab.key(),
            u8::from(self.live_library),
            u8::from(self.live_setlist),
            self.setlist_size.key()
        );
        t += &format!("check_updates={}\n", u8::from(self.check_updates));
        t += &format!("pedals={}\n", u8::from(self.pedals));
        for a in Action::ALL {
            let keys: Vec<&str> = self.keys[a.index()].iter().map(|k| k.name()).collect();
            let midi: Vec<String> = self.midi[a.index()].iter().map(|m| m.to_text()).collect();
            t += &format!("keys_{}={}\n", a.key(), keys.join(" "));
            t += &format!("midi_{}={}\n", a.key(), midi.join(" "));
        }
        t += &format!("language={}\n", self.lang.map_or("system", Lang::code));
        if let Some(port) = &self.control_port {
            t += &format!("control_port={port}\n");
        }
        t
    }

    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Prefs::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = path() {
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            let _ = std::fs::write(p, self.to_text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip() {
        let p = Prefs {
            theme: ThemeChoice::Dark,
            look: Look {
                accent: Some(Color32::from_rgb(0x12, 0xA1, 0x8F)),
                corners: 3,
                scale: 1.25,
                slider_fill: false,
            },
            knob_speed: KnobSpeed::Slow,
            hide_empty: true,
            tab: Tab::Effects,
            live_library: false,
            live_setlist: true,
            setlist_size: SetlistSize::Large,
            check_updates: false,
            pedals: false,
            keys: [
                vec![Key::Space],
                vec![],
                vec![Key::ArrowDown, Key::B],
                vec![Key::PageUp],
            ],
            midi: [
                vec![Trigger::parse("cc:1:64").unwrap()],
                vec![
                    Trigger::parse("note:10:36").unwrap(),
                    Trigger::parse("pc:2:5").unwrap(),
                ],
                vec![],
                vec![],
            ],
            control_port: Some("micro lite Port 1".into()),
            lang: Some(Lang::Ja),
        };
        assert_eq!(Prefs::parse(&p.to_text()), p);
        // Files from before the pedal settings: the page-turner defaults.
        assert_eq!(Prefs::parse("theme=dark").keys, default_keys());
        assert_eq!(Prefs::parse("language=system").lang, None);
        assert_eq!(Prefs::parse("language=de").lang, Some(Lang::De));
        assert_eq!(
            Prefs::parse("junk\ncorners=99"),
            Prefs {
                look: Look {
                    corners: MAX_CORNERS,
                    ..Look::default()
                },
                ..Prefs::default()
            }
        );
    }
}
