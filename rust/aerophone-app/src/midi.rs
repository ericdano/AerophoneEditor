//! MIDI ports and a blocking request/reply link to the AE-30, via midir
//! (CoreMIDI on macOS, WinMM on Windows, ALSA on Linux).
//!
//! Port handling follows EWITool2: ports are identified by label, with
//! " #2", " #3", … added when several ports share a name.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub type Waker = Box<dyn Fn() + Send + Sync>;

use aerophone_core::session::{Event, Session};
use aerophone_core::sim::Sim;

use crate::i18n::tr;
use crate::tr;
use midir::{
    Ignore, MidiInput, MidiInputConnection, MidiInputPort, MidiOutput, MidiOutputConnection,
    MidiOutputPort,
};

const CLIENT: &str = "AerophoneEditor";

/// The port label of the simulated AE-30 (demo mode).
pub const DEMO_PORT: &str = "Demo AE-30";

/// Names the AE-30 shows up under, depending on OS and driver.
pub const DEFAULT_PORT_HINTS: [&str; 3] = ["AE-30", "Aerophone", "AE-20"];

/// Developer aid: `AE30_LOG=midi` also logs every MIDI message sent (`>`)
/// and received (`<`): length and the first bytes.
fn trace(dir: char, bytes: &[u8]) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("AE30_LOG").is_ok_and(|v| v == "midi")) {
        return;
    }
    let head: Vec<String> = bytes.iter().take(14).map(|b| format!("{b:02X}")).collect();
    let tail = if bytes.len() > 14 {
        format!(" … {:02X}", bytes[bytes.len() - 1])
    } else {
        String::new()
    };
    crate::editor::log(format_args!(
        "{dir} {:4} {}{tail}",
        bytes.len(),
        head.join(" ")
    ));
}

fn unique_labels(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    names
        .into_iter()
        .map(|name| {
            let n = seen.entry(name.clone()).or_default();
            *n += 1;
            if *n == 1 {
                name
            } else {
                format!("{name} #{n}")
            }
        })
        .collect()
}

fn input_ports(input: &MidiInput) -> Vec<(String, MidiInputPort)> {
    let ports = input.ports();
    let names = ports
        .iter()
        .map(|p| input.port_name(p).unwrap_or_else(|_| "(unnamed)".into()));
    unique_labels(names).into_iter().zip(ports).collect()
}

fn output_ports(output: &MidiOutput) -> Vec<(String, MidiOutputPort)> {
    let ports = output.ports();
    let names = ports
        .iter()
        .map(|p| output.port_name(p).unwrap_or_else(|_| "(unnamed)".into()));
    unique_labels(names).into_iter().zip(ports).collect()
}

/// Labels of the MIDI input and output ports currently available.
///
/// One MIDI client pair per thread is created on first use and reused: the
/// app looks every two seconds, and creating and dropping CoreMIDI clients
/// that often made iOS drop Bluetooth MIDI connections.
pub fn list_ports() -> Result<(Vec<String>, Vec<String>), String> {
    thread_local! {
        static CLIENTS: std::cell::RefCell<Option<(MidiInput, MidiOutput)>> =
            const { std::cell::RefCell::new(None) };
    }
    CLIENTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            let input = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
            let output = MidiOutput::new(CLIENT).map_err(|e| e.to_string())?;
            *c = Some((input, output));
        }
        let (input, output) = c.as_ref().unwrap();
        let ins = input_ports(input).into_iter().map(|(l, _)| l).collect();
        let outs = output_ports(output).into_iter().map(|(l, _)| l).collect();
        Ok((ins, outs))
    })
}

/// The best label for `hints` (case-insensitive): the first hint that
/// matches anything wins; among its matches, the shortest name (so "AE-30"
/// beats "AE-30 DAW CTRL", which is the unit's DAW-control port), then the
/// first alphabetically ("AE-30 MIDI OUT1" before OUT2, as the Generic USB driver names them on some systems).
fn pick<'a>(labels: &'a [String], hints: &[&str]) -> Option<&'a String> {
    hints.iter().find_map(|h| {
        let h = h.to_lowercase();
        labels
            .iter()
            .filter(|l| l.to_lowercase().contains(&h))
            .min_by_key(|l| (l.to_lowercase().contains("daw"), l.len(), l.as_str()))
    })
}

/// The MIDI Out connection. Windows: messages go out on a writer thread,
/// because sending on a Bluetooth MIDI link that has stopped answering can
/// block, and that froze the window (2026-11-28). Elsewhere sent directly.
struct Output {
    #[cfg(windows)]
    tx: Sender<Vec<u8>>,
    #[cfg(not(windows))]
    conn: MidiOutputConnection,
}

impl Output {
    fn new(conn: MidiOutputConnection) -> Self {
        #[cfg(windows)]
        {
            let (tx, rx) = mpsc::channel::<Vec<u8>>();
            std::thread::spawn(move || {
                let mut conn = conn;
                while let Ok(bytes) = rx.recv() {
                    if conn.send(&bytes).is_err() {
                        break;
                    }
                }
                conn.close();
            });
            Output { tx }
        }
        #[cfg(not(windows))]
        Output { conn }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        #[cfg(windows)]
        return self
            .tx
            .send(bytes.to_vec())
            .map_err(|_| tr("MIDI Out stopped working").to_string());
        #[cfg(not(windows))]
        self.conn.send(bytes).map_err(|e| e.to_string())
    }

    /// Close the port. Windows: the writer thread closes it once the
    /// queue is dropped (after any send still stuck there).
    fn close(self) {
        #[cfg(not(windows))]
        self.conn.close();
    }
}

/// The In and Out port labels that best match `hints`, leaving out In ports
/// in `skip` (and the Out ports named like them).
fn choose(
    ins: &[String],
    outs: &[String],
    hints: &[&str],
    skip: &[String],
) -> Result<(String, String), String> {
    // "AE-20 (Bluetooth MIDI IN)" / "… OUT": the device part of the name.
    let device = |l: &str| l.replace(" IN)", ")").replace(" OUT)", ")");
    let skipped: Vec<String> = skip.iter().map(|l| device(l)).collect();
    let usable = |l: &&String| !skipped.contains(&device(l));
    let ins: Vec<String> = ins.iter().filter(usable).cloned().collect();
    let outs: Vec<String> = outs.iter().filter(usable).cloned().collect();
    let not_found = |dir: &str, labels: &[String]| {
        if skip.is_empty() {
            // English (see `welcome`, which looks for "no MIDI").
            format!("no MIDI {dir} port matching {hints:?} (available: {labels:?})")
        } else {
            tr!(
                "still waiting for MIDI port {port} to open",
                port = format!("{skip:?}")
            )
        }
    };
    let in_label = pick(&ins, hints).ok_or_else(|| not_found("In", &ins))?;
    let out_label = pick(&outs, hints).ok_or_else(|| not_found("Out", &outs))?;
    Ok((in_label.clone(), out_label.clone()))
}

/// A connection to the AE-30 on one In/Out port pair. Received SysEx is
/// queued; [`Link::pump`] moves it into a [`Session`] and sends whatever the
/// session has due.
pub struct Link {
    _input: Option<MidiInputConnection<()>>,
    output: Option<Output>,
    /// Demo mode: the simulated AE-30 instead of ports; its replies go
    /// into the same queue as received MIDI.
    sim: Option<(Box<Sim>, Sender<Vec<u8>>)>,
    rx: Receiver<Vec<u8>>,
    pub in_label: String,
    pub out_label: String,
}

impl Link {
    /// Open the In and Out ports that best match `hints`. `waker` is called
    /// from the MIDI thread whenever a message arrives (e.g. to repaint).
    pub fn open(hints: &[&str], waker: Option<Waker>) -> Result<Self, String> {
        let (ins, outs) = list_ports()?;
        let (in_label, out_label) = choose(&ins, &outs, hints, &[])?;
        Self::open_labels(in_label, out_label, waker)
    }

    /// Open the In and Out ports with exactly these labels.
    fn open_labels(
        in_label: String,
        out_label: String,
        waker: Option<Waker>,
    ) -> Result<Self, String> {
        let mut input = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
        // SysEx is filtered by default on some backends.
        input.ignore(Ignore::None);
        let output = MidiOutput::new(CLIENT).map_err(|e| e.to_string())?;
        let gone = |l: &str| tr!("MIDI port \"{port}\" is gone", port = l);
        let in_port = input_ports(&input)
            .into_iter()
            .find(|(l, _)| *l == in_label)
            .ok_or_else(|| gone(&in_label))?
            .1;
        let out_port = output_ports(&output)
            .into_iter()
            .find(|(l, _)| *l == out_label)
            .ok_or_else(|| gone(&out_label))?
            .1;

        let (tx, rx) = mpsc::channel();
        let input = input
            .connect(
                &in_port,
                "AerophoneEditor In",
                move |_t, msg, _| {
                    trace('<', msg);
                    let _ = tx.send(msg.to_vec());
                    if let Some(w) = &waker {
                        w();
                    }
                },
                (),
            )
            .map_err(|e| format!("MIDI In \"{in_label}\": {e}"))?;
        let output = output
            .connect(&out_port, "AerophoneEditor Out")
            .map_err(|e| format!("MIDI Out \"{out_label}\": {e}"))?;

        Ok(Link {
            _input: Some(input),
            output: Some(Output::new(output)),
            sim: None,
            rx,
            in_label,
            out_label,
        })
    }

    /// [`Link::open`] on a worker thread, giving up after `limit`. Windows:
    /// opening a Bluetooth MIDI port whose instrument is off or has stopped
    /// answering blocks indefinitely (paired instruments' ports stay
    /// listed), which froze the window. A port still stuck opening is
    /// skipped, so another instrument can connect meanwhile (an unplugged
    /// AE-30 never came back while a switched-off AE-20's port hung). A
    /// link that opens too late is dropped, which closes it.
    #[cfg(windows)]
    pub fn open_within(
        hints: &[&str],
        waker: Option<Waker>,
        limit: Duration,
    ) -> Result<Self, String> {
        use std::sync::Mutex;
        static STUCK: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let stuck = STUCK.lock().unwrap().clone();
        let (ins, outs) = list_ports()?;
        let (in_label, out_label) = choose(&ins, &outs, hints, &stuck)?;
        STUCK.lock().unwrap().push(in_label.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let label = in_label.clone();
            let link = Link::open_labels(in_label, out_label, waker);
            STUCK.lock().unwrap().retain(|l| *l != label);
            let _ = tx.send(link);
        });
        rx.recv_timeout(limit).unwrap_or_else(|_| {
            Err(tr!(
                "the MIDI port didn't open within {n} s",
                n = limit.as_secs()
            ))
        })
    }

    /// A link to a simulated AE-30: nothing is sent over MIDI.
    pub fn demo() -> Self {
        let (tx, rx) = mpsc::channel();
        Link {
            _input: None,
            output: None,
            sim: Some((Box::new(Sim::new()), tx)),
            rx,
            in_label: DEMO_PORT.into(),
            out_label: DEMO_PORT.into(),
        }
    }

    pub fn is_demo(&self) -> bool {
        self.sim.is_some()
    }

    /// The simulated AE-30 of a demo link (tests look into its memory).
    pub fn sim_mut(&mut self) -> Option<&mut Sim> {
        self.sim.as_mut().map(|(s, _)| s.as_mut())
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        if let Some((sim, tx)) = &mut self.sim {
            for reply in sim.handle(bytes) {
                let _ = tx.send(reply);
            }
            return Ok(());
        }
        match &mut self.output {
            Some(o) => {
                trace('>', bytes);
                o.send(bytes)
            }
            None => Ok(()),
        }
    }

    /// Feed received SysEx into `session` and send what is due. Returns
    /// the non-SysEx messages received (notes, controllers) for meters.
    pub fn pump(&mut self, session: &mut Session) -> Result<Vec<Vec<u8>>, String> {
        let mut other = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            if msg.first() == Some(&0xF0) {
                session.receive(&msg, Instant::now());
            } else {
                other.push(msg);
            }
        }
        while let Some(bytes) = session.poll(Instant::now()) {
            self.send(&bytes)?;
        }
        Ok(other)
    }

    /// Block until the session is idle, handing each event to `on_event`.
    /// Gives up after `limit` without any progress.
    pub fn run(
        &mut self,
        session: &mut Session,
        limit: Duration,
        mut on_event: impl FnMut(&mut Session, Event),
    ) -> Result<(), String> {
        let mut last_progress = Instant::now();
        loop {
            self.pump(session)?;
            let events = session.take_events();
            if !events.is_empty() {
                last_progress = Instant::now();
            }
            for ev in events {
                on_event(session, ev);
            }
            if session.is_idle() {
                return Ok(());
            }
            if last_progress.elapsed() > limit {
                return Err(tr("the instrument stopped answering").into());
            }
            let wait = session
                .next_wake(Instant::now())
                .unwrap_or(Duration::from_millis(5))
                .clamp(Duration::from_millis(1), Duration::from_millis(20));
            if let Ok(msg) = self.rx.recv_timeout(wait) {
                if msg.first() == Some(&0xF0) {
                    session.receive(&msg, Instant::now());
                }
            }
        }
    }
}

/// An extra MIDI input for control messages (a pedal board, see
/// `control.rs`): only received, never sent to. Uses the same calls as
/// [`Link`] (list ports, open one with a callback), so it works with any
/// midir-shaped backend.
pub struct ControlIn {
    input: Option<MidiInputConnection<()>>,
    rx: Receiver<Vec<u8>>,
    pub label: String,
}

impl ControlIn {
    /// Open the input port with exactly this label. `waker` is called from
    /// the MIDI thread whenever a message arrives.
    #[cfg(not(windows))]
    pub fn open(label: &str, waker: Option<Waker>) -> Result<Self, String> {
        Self::open_now(label, waker)
    }

    /// Windows: on a worker thread, giving up after 5 s, as
    /// [`Link::open_within`] does (a switched-off Bluetooth pedal's port
    /// stays listed and opening it blocks). A port still stuck opening isn't
    /// tried again until that attempt ends.
    #[cfg(windows)]
    pub fn open(label: &str, waker: Option<Waker>) -> Result<Self, String> {
        use std::sync::Mutex;
        static STUCK: Mutex<Vec<String>> = Mutex::new(Vec::new());
        if STUCK.lock().unwrap().iter().any(|l| l == label) {
            return Err(tr!("MIDI In \"{port}\" is still opening", port = label));
        }
        STUCK.lock().unwrap().push(label.to_string());
        let (tx, rx) = mpsc::channel();
        let label = label.to_string();
        std::thread::spawn(move || {
            let r = Self::open_now(&label, waker);
            STUCK.lock().unwrap().retain(|l| *l != label);
            let _ = tx.send(r);
        });
        rx.recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| Err(tr!("the MIDI port didn't open within {n} s", n = 5)))
    }

    fn open_now(label: &str, waker: Option<Waker>) -> Result<Self, String> {
        let mut input = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
        input.ignore(Ignore::None);
        let port = input_ports(&input)
            .into_iter()
            .find(|(l, _)| l == label)
            .ok_or_else(|| tr!("MIDI port \"{port}\" is gone", port = label))?
            .1;
        let (tx, rx) = mpsc::channel();
        let input = input
            .connect(
                &port,
                "AerophoneEditor Control",
                move |_t, msg, _| {
                    // Channel messages only (no clock, SysEx, active sensing).
                    if matches!(msg.first(), Some(0x80..=0xEF)) {
                        trace('c', msg);
                        let _ = tx.send(msg.to_vec());
                        if let Some(w) = &waker {
                            w();
                        }
                    }
                },
                (),
            )
            .map_err(|e| format!("MIDI In \"{label}\": {e}"))?;
        Ok(ControlIn {
            input: Some(input),
            rx,
            label: label.to_string(),
        })
    }

    /// Messages received since the last call.
    pub fn take(&self) -> Vec<Vec<u8>> {
        self.rx.try_iter().collect()
    }
}

impl Drop for ControlIn {
    /// Closed explicitly, as [`Link`]'s ports are (WinRT).
    fn drop(&mut self) {
        if let Some(input) = self.input.take() {
            #[cfg(windows)]
            std::thread::spawn(move || {
                input.close();
            });
            #[cfg(not(windows))]
            input.close();
        }
    }
}

impl Drop for Link {
    /// Close the ports explicitly. midir's WinRT connections don't close on
    /// drop; after a USB unplug/replug the unclosed ports kept the reopened
    /// ones in the same process from passing any MIDI (the unit never
    /// answered, while a fresh process could talk to it).
    fn drop(&mut self) {
        if let Some(input) = self._input.take() {
            // Windows: closing may wait on a dead Bluetooth link; don't
            // hold up the window for it.
            #[cfg(windows)]
            std::thread::spawn(move || {
                input.close();
            });
            #[cfg(not(windows))]
            input.close();
        }
        if let Some(output) = self.output.take() {
            output.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{choose, pick, unique_labels, DEFAULT_PORT_HINTS};

    #[test]
    fn a_port_stuck_opening_is_skipped() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let ins = s(&["AE-20 (Bluetooth MIDI IN)"]);
        let outs = s(&["Microsoft GS Wavetable Synth", "AE-20 (Bluetooth MIDI OUT)"]);
        let bt = (
            "AE-20 (Bluetooth MIDI IN)".into(),
            "AE-20 (Bluetooth MIDI OUT)".into(),
        );
        assert_eq!(choose(&ins, &outs, &DEFAULT_PORT_HINTS, &[]), Ok(bt));
        // While it hangs, nothing else: wait, don't open it again.
        let stuck = s(&["AE-20 (Bluetooth MIDI IN)"]);
        let e = choose(&ins, &outs, &DEFAULT_PORT_HINTS, &stuck).unwrap_err();
        assert!(e.contains("still waiting"), "{e}");
        // The AE-30 comes back over USB: it opens, stuck AE-20 or not.
        let ins = s(&["AE-20 (Bluetooth MIDI IN)", "AE-30", "MIDIIN2 (AE-30)"]);
        let outs = s(&["AE-20 (Bluetooth MIDI OUT)", "AE-30", "MIDIOUT2 (AE-30)"]);
        let usb = ("AE-30".into(), "AE-30".into());
        assert_eq!(choose(&ins, &outs, &DEFAULT_PORT_HINTS, &stuck), Ok(usb));
        // Only the AE-20 wanted, and stuck: its Out port is left out too.
        let e = choose(&ins, &outs, &["AE-20"], &stuck).unwrap_err();
        assert!(e.contains("still waiting"), "{e}");
    }

    #[test]
    fn duplicate_port_names_get_numbered() {
        let names = ["AE-30", "IAC Bus", "AE-30"];
        assert_eq!(
            unique_labels(names.map(String::from)),
            ["AE-30", "IAC Bus", "AE-30 #2"]
        );
    }

    #[test]
    fn picks_port_by_hint_case_insensitively() {
        let labels = ["IAC Driver Bus 1", "MIDIIN2 (AE-30)"].map(String::from);
        assert_eq!(pick(&labels, &["aerophone", "ae-30"]), Some(&labels[1]));
        assert_eq!(pick(&labels, &["EWI"]), None);
        let ae = ["AE-30 AE-30 DAW CTRL", "AE-30"].map(String::from);
        assert_eq!(pick(&ae, &["AE-30"]), Some(&ae[1]));
        let generic = ["Network Session 1", "AE-30 MIDI OUT2", "AE-30 MIDI OUT1"].map(String::from);
        assert_eq!(pick(&generic, &["AE-30"]), Some(&generic[2]));
    }
}
