//! Hands-free control for the stage: MIDI messages (a footswitch on a pedal
//! board, a button on the Aerophone) matched to setlist actions. GUI-free;
//! the keyboard side (page turners) lives in `ui::prefs`/`ui::mod`.
//!
//! Messages come from two places: the Aerophone's own port (whatever the
//! editor's link receives besides SysEx) and an optional second input port
//! chosen in Preferences ([`ControlPort`]).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::i18n::mark;

/// What a pedal, key or MIDI message can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    NextEntry,
    PrevEntry,
    NextScene,
    PrevScene,
}

impl Action {
    pub const ALL: [Action; 4] = [
        Action::NextEntry,
        Action::PrevEntry,
        Action::NextScene,
        Action::PrevScene,
    ];

    /// Index into per-action arrays.
    pub fn index(self) -> usize {
        self as usize
    }

    /// English (logs); show it with `tr`.
    pub fn label(self) -> &'static str {
        match self {
            Action::NextEntry => mark("Next setlist entry"),
            Action::PrevEntry => mark("Previous setlist entry"),
            Action::NextScene => mark("Next scene"),
            Action::PrevScene => mark("Previous scene"),
        }
    }

    /// Its name in `prefs.txt`.
    pub fn key(self) -> &'static str {
        match self {
            Action::NextEntry => "next",
            Action::PrevEntry => "prev",
            Action::NextScene => "next_scene",
            Action::PrevScene => "prev_scene",
        }
    }

    /// +1 forwards, -1 backwards.
    pub fn dir(self) -> i32 {
        match self {
            Action::NextEntry | Action::NextScene => 1,
            Action::PrevEntry | Action::PrevScene => -1,
        }
    }

    pub fn is_setlist(self) -> bool {
        matches!(self, Action::NextEntry | Action::PrevEntry)
    }
}

/// Where a MIDI message came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The connected Aerophone's own port.
    Aerophone,
    /// The control input port from Preferences.
    Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Note,
    Cc,
    Pc,
}

/// A bound MIDI message: type, channel (0-15) and note/controller/program
/// number (0-127).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub kind: Kind,
    pub ch: u8,
    pub num: u8,
}

impl Trigger {
    /// "CC 64 ch 1", "Note 60 ch 10", "PC 5 ch 1" (programs counted 1-128,
    /// as pedal boards show them).
    pub fn label(&self) -> String {
        let ch = self.ch + 1;
        match self.kind {
            Kind::Note => format!("Note {} ch {ch}", self.num),
            Kind::Cc => format!("CC {} ch {ch}", self.num),
            Kind::Pc => format!("PC {} ch {ch}", u16::from(self.num) + 1),
        }
    }

    /// `prefs.txt` form: "cc:1:64" (channel 1-16, raw number).
    pub fn to_text(&self) -> String {
        let kind = match self.kind {
            Kind::Note => "note",
            Kind::Cc => "cc",
            Kind::Pc => "pc",
        };
        format!("{kind}:{}:{}", self.ch + 1, self.num)
    }

    pub fn parse(s: &str) -> Option<Trigger> {
        let mut it = s.trim().split(':');
        let kind = match it.next()? {
            "note" => Kind::Note,
            "cc" => Kind::Cc,
            "pc" => Kind::Pc,
            _ => return None,
        };
        let ch: u8 = it.next()?.parse().ok().filter(|c| (1..=16).contains(c))?;
        let num: u8 = it.next()?.parse().ok().filter(|&n| n < 128)?;
        Some(Trigger {
            kind,
            ch: ch - 1,
            num,
        })
    }
}

/// Bank select (it comes before a Program Change, which is what's meant).
fn bank_select(cc: u8) -> bool {
    cc == 0 || cc == 32
}

/// Messages from the Aerophone that never count: its breath controller
/// (CC 2, CC 11) moves all the time while playing, and it may send Bank
/// Select + Program Change whenever its scene changes, including the
/// changes a setlist step makes (which would step again).
fn ignored(src: Source, status: u8, num: u8) -> bool {
    src == Source::Aerophone && (status == 0xC0 || (status == 0xB0 && matches!(num, 2 | 11)))
}

/// What "Learn" takes from `msg`: a Note On, a controller with a value
/// above 0 or a Program Change.
pub fn learnable(msg: &[u8], src: Source) -> Option<Trigger> {
    let (status, ch) = (msg.first()? & 0xF0, msg.first()? & 0x0F);
    let num = *msg.get(1)?;
    if num > 127 || ignored(src, status, num) {
        return None;
    }
    let kind = match (status, msg.get(2)) {
        (0x90, Some(&v)) if v > 0 => Kind::Note,
        (0xB0, Some(&v)) if v > 0 && !bank_select(num) => Kind::Cc,
        (0xC0, _) => Kind::Pc,
        _ => return None,
    };
    Some(Trigger { kind, ch, num })
}

/// A second press of the same trigger within this is a bounce (or the same
/// message twice) and ignored.
pub const DEBOUNCE: Duration = Duration::from_millis(100);

/// Turns incoming messages into presses of triggers: a Note On, a
/// controller crossing up to 64 or above (not again until it has gone below
/// 64), a Program Change; each at most once per [`DEBOUNCE`].
#[derive(Default)]
pub struct Matcher {
    /// Controllers at 64 or above, per source and channel.
    held: HashMap<(Source, u8, u8), bool>,
    last: HashMap<Trigger, Instant>,
}

impl Matcher {
    /// The trigger `msg` presses, if any.
    pub fn press(&mut self, msg: &[u8], src: Source, now: Instant) -> Option<Trigger> {
        let (status, ch) = (msg.first()? & 0xF0, msg.first()? & 0x0F);
        let num = *msg.get(1)?;
        if num > 127 || ignored(src, status, num) {
            return None;
        }
        let kind = match (status, msg.get(2)) {
            (0x90, Some(&v)) if v > 0 => Kind::Note,
            (0xB0, Some(&v)) if !bank_select(num) => {
                let on = v >= 64;
                let was = self.held.insert((src, ch, num), on).unwrap_or(false);
                if !on || was {
                    return None;
                }
                Kind::Cc
            }
            (0xC0, _) => Kind::Pc,
            _ => return None,
        };
        let t = Trigger { kind, ch, num };
        if self
            .last
            .get(&t)
            .is_some_and(|&at| now.saturating_duration_since(at) < DEBOUNCE)
        {
            return None;
        }
        self.last.insert(t, now);
        Some(t)
    }

    /// The action `msg` fires under `bindings` (indexed by [`Action::index`]).
    pub fn feed(
        &mut self,
        msg: &[u8],
        src: Source,
        now: Instant,
        bindings: &[Vec<Trigger>; 4],
    ) -> Option<Action> {
        let t = self.press(msg, src, now)?;
        Action::ALL
            .into_iter()
            .find(|a| bindings[a.index()].contains(&t))
    }
}

/// The optional control input port: opened when chosen and present, and
/// again after it comes back (USB pedal boards get unplugged).
#[derive(Default)]
pub struct ControlPort {
    pub port: Option<crate::midi::ControlIn>,
    /// When we last tried to open it, and the error.
    tried: Option<Instant>,
    pub error: Option<String>,
}

impl ControlPort {
    /// Keep the port in step with `wanted` (a port label). `busy` is the
    /// Aerophone link's In port: not opened twice. Call every frame; it
    /// looks at the port list at most every two seconds.
    pub fn sync(
        &mut self,
        wanted: Option<&str>,
        busy: Option<&str>,
        waker: impl FnOnce() -> Option<crate::midi::Waker>,
    ) {
        let Some(label) = wanted.filter(|&l| Some(l) != busy) else {
            self.port = None;
            self.error = None;
            return;
        };
        if self.port.as_ref().is_some_and(|p| p.label != label) {
            self.port = None;
        }
        if self
            .tried
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.tried = Some(Instant::now());
        let listed = crate::midi::list_ports().is_ok_and(|(ins, _)| ins.iter().any(|l| l == label));
        if !listed {
            self.port = None;
            self.error = Some(crate::i18n::tr("not connected").into());
            return;
        }
        if self.port.is_none() {
            match crate::midi::ControlIn::open(label, waker()) {
                Ok(p) => {
                    self.port = Some(p);
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            }
        }
    }

    /// Messages received since the last call.
    pub fn take(&mut self) -> Vec<Vec<u8>> {
        self.port.as_ref().map(|p| p.take()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binds(next: Trigger) -> [Vec<Trigger>; 4] {
        [vec![next], vec![], vec![], vec![]]
    }

    #[test]
    fn cc_fires_on_the_way_up_only() {
        let cc = Trigger {
            kind: Kind::Cc,
            ch: 0,
            num: 64,
        };
        let b = binds(cc);
        let mut m = Matcher::default();
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let next = Some(Action::NextEntry);
        assert_eq!(m.feed(&[0xB0, 64, 127], Source::Control, at(0), &b), next);
        // Held (some pedals repeat the value): nothing more.
        assert_eq!(m.feed(&[0xB0, 64, 127], Source::Control, at(300), &b), None);
        assert_eq!(m.feed(&[0xB0, 64, 100], Source::Control, at(400), &b), None);
        // Released, pressed again.
        assert_eq!(m.feed(&[0xB0, 64, 0], Source::Control, at(500), &b), None);
        assert_eq!(m.feed(&[0xB0, 64, 63], Source::Control, at(550), &b), None);
        assert_eq!(m.feed(&[0xB0, 64, 64], Source::Control, at(600), &b), next);
        // Another channel or controller: not bound.
        assert_eq!(m.feed(&[0xB1, 64, 127], Source::Control, at(900), &b), None);
        assert_eq!(m.feed(&[0xB0, 65, 127], Source::Control, at(900), &b), None);
    }

    #[test]
    fn bounces_are_ignored() {
        let note = Trigger {
            kind: Kind::Note,
            ch: 9,
            num: 36,
        };
        let b = binds(note);
        let mut m = Matcher::default();
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let next = Some(Action::NextEntry);
        assert_eq!(m.feed(&[0x99, 36, 100], Source::Control, at(0), &b), next);
        assert_eq!(m.feed(&[0x89, 36, 0], Source::Control, at(10), &b), None);
        assert_eq!(m.feed(&[0x99, 36, 90], Source::Control, at(40), &b), None);
        // Note On with velocity 0 is a release.
        assert_eq!(m.feed(&[0x99, 36, 0], Source::Control, at(200), &b), None);
        assert_eq!(m.feed(&[0x99, 36, 90], Source::Control, at(250), &b), next);
        // Wrong channel.
        assert_eq!(m.feed(&[0x90, 36, 90], Source::Control, at(900), &b), None);
        // The same note from the Aerophone counts too.
        assert_eq!(
            m.feed(&[0x99, 36, 90], Source::Aerophone, at(1000), &b),
            next
        );
    }

    #[test]
    fn program_changes() {
        let pc = Trigger {
            kind: Kind::Pc,
            ch: 0,
            num: 4,
        };
        let b = binds(pc);
        let mut m = Matcher::default();
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        assert_eq!(
            m.feed(&[0xC0, 4], Source::Control, at(0), &b),
            Some(Action::NextEntry)
        );
        assert_eq!(
            m.feed(&[0xC0, 4], Source::Control, at(500), &b),
            Some(Action::NextEntry)
        );
        assert_eq!(m.feed(&[0xC0, 5], Source::Control, at(1000), &b), None);
        // The Aerophone's own program changes (scene changes) never count.
        assert_eq!(m.feed(&[0xC0, 4], Source::Aerophone, at(2000), &b), None);
    }

    #[test]
    fn learning() {
        let c = Source::Control;
        let a = Source::Aerophone;
        let t = |kind, ch, num| Some(Trigger { kind, ch, num });
        assert_eq!(learnable(&[0x90, 60, 100], c), t(Kind::Note, 0, 60));
        assert_eq!(learnable(&[0x90, 60, 0], c), None);
        assert_eq!(learnable(&[0x80, 60, 0], c), None);
        assert_eq!(learnable(&[0xB3, 80, 1], c), t(Kind::Cc, 3, 80));
        assert_eq!(learnable(&[0xB3, 80, 0], c), None);
        // Bank select before a program change: the program change is meant.
        assert_eq!(learnable(&[0xB0, 0, 1], c), None);
        assert_eq!(learnable(&[0xB0, 32, 1], c), None);
        assert_eq!(learnable(&[0xC0, 9], c), t(Kind::Pc, 0, 9));
        // From the Aerophone: no breath, no program changes.
        assert_eq!(learnable(&[0xB0, 2, 90], a), None);
        assert_eq!(learnable(&[0xB0, 11, 90], a), None);
        assert_eq!(learnable(&[0xC0, 9], a), None);
        assert_eq!(learnable(&[0xB0, 80, 127], a), t(Kind::Cc, 0, 80));
        assert_eq!(learnable(&[0xE0, 0, 64], c), None);
        assert_eq!(learnable(&[0xF8], c), None);
    }

    #[test]
    fn trigger_text() {
        let t = Trigger {
            kind: Kind::Cc,
            ch: 0,
            num: 64,
        };
        assert_eq!(t.label(), "CC 64 ch 1");
        assert_eq!(Trigger::parse(&t.to_text()), Some(t));
        let p = Trigger {
            kind: Kind::Pc,
            ch: 15,
            num: 0,
        };
        assert_eq!(p.label(), "PC 1 ch 16");
        assert_eq!(Trigger::parse("pc:16:0"), Some(p));
        assert_eq!(Trigger::parse("cc:0:1"), None);
        assert_eq!(Trigger::parse("cc:1:128"), None);
        assert_eq!(Trigger::parse("sysex:1:1"), None);
    }
}
