//! Turning pages with MIDI: pedals, keys and buttons of instruments.
//!
//! VirtMus only listens, and only while pages are performed or the options are
//! open.

use crate::{with_state, App, Dialog, State};
use midir::{Ignore, MidiInput, MidiInputConnection};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode};
use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

/// How often to look for devices that came or went.
const LOOK: Duration = Duration::from_secs(2);
/// A controller is pressed from `PRESSED` on, and released from `RELEASED`
/// down. A half-pressed pedal wavers in between.
const PRESSED: u8 = 64;
const RELEASED: u8 = 40;
/// From here on, controllers are commands such as "all notes off".
const FIRST_COMMAND: u8 = 120;

/// What a pedal, key or button sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    Controller(u8),
    Note(u8),
    Program(u8),
}

/// Which devices to listen to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Off,
    Any,
    Named(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub device: Device,
    /// From 1. `None` is any.
    pub channel: Option<u8>,
    pub forward: Option<Signal>,
    pub back: Option<Signal>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Message {
    channel: u8,
    signal: Signal,
    value: u8,
}

/// Which controllers are down now.
#[derive(Default)]
struct Pressed(HashSet<(u8, Signal)>);

struct Connection {
    /// The system's name for the port, which no other has.
    id: String,
    name: String,
    _input: MidiInputConnection<Pressed>,
}

#[derive(Default)]
pub struct Midi {
    /// Finds the devices. Stays open, because otherwise macOS doesn't tell
    /// about new ones.
    finder: Option<MidiInput>,
    connections: Vec<Connection>,
    /// The devices that are there, connected or not.
    names: Vec<String>,
    problem: Option<String>,
    timer: Timer,
    /// What the options dialog shows, until it's accepted.
    pub draft: Options,
    /// Waiting for a message to use for forward (or back).
    learning: Option<bool>,
}

impl Message {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (&status, data) = bytes.split_first()?;
        let first = *data.first()?;
        let second = data.get(1).copied();
        let (signal, value) = match status & 0xf0 {
            0x80 => (Signal::Note(first), 0),
            0x90 => (Signal::Note(first), second?),
            0xb0 if first < FIRST_COMMAND => {
                (Signal::Controller(first), second?)
            }
            0xc0 => (Signal::Program(first), 127),
            _ => return None,
        };
        Some(Self {
            channel: (status & 0x0f) + 1,
            signal,
            value,
        })
    }
}

impl Pressed {
    /// Whether this message is a new press.
    fn press(&mut self, m: Message) -> bool {
        match m.signal {
            Signal::Note(_) => m.value > 0,
            Signal::Program(_) => true,
            Signal::Controller(_) if m.value >= PRESSED => {
                self.0.insert((m.channel, m.signal))
            }
            Signal::Controller(_) => {
                if m.value <= RELEASED {
                    self.0.remove(&(m.channel, m.signal));
                }
                false
            }
        }
    }
}

impl Device {
    fn wants(&self, name: &str) -> bool {
        match self {
            Self::Off => false,
            Self::Any => true,
            Self::Named(n) => n == name,
        }
    }
}

impl Options {
    /// Whether a press turns forward (or back), or does nothing.
    fn meaning(&self, device: &str, m: Message) -> Option<bool> {
        let channel = self.channel.is_none_or(|c| c == m.channel);
        if !channel || !self.device.wants(device) {
            return None;
        }
        if self.forward == Some(m.signal) {
            Some(true)
        } else if self.back == Some(m.signal) {
            Some(false)
        } else {
            None
        }
    }

    /// Use a message for forward (or back). Returns whether it was suitable.
    fn learn(&mut self, forward: bool, device: &str, m: Message) -> bool {
        if self.device == Device::Off {
            self.device = Device::Named(device.into());
        } else if !self.device.wants(device) {
            return false;
        }
        let other = if forward { self.back } else { self.forward };
        if other.is_none() {
            self.channel = Some(m.channel);
        } else if self.channel != Some(m.channel) {
            // Each has its own. Both have to work.
            self.channel = None;
        }
        *self.signal(forward) = Some(m.signal);
        true
    }

    fn signal(&mut self, forward: bool) -> &mut Option<Signal> {
        if forward {
            &mut self.forward
        } else {
            &mut self.back
        }
    }

    fn in_use(&self) -> bool {
        self.device != Device::Off
            && (self.forward.is_some() || self.back.is_some())
    }
}

/// As it's shown.
impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const NOTES: [&str; 12] = [
            "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "G♯", "A", "B♭", "B",
        ];
        match *self {
            Self::Controller(n) => {
                let name = match n {
                    64 => " (sustain pedal)",
                    66 => " (sostenuto pedal)",
                    67 => " (soft pedal)",
                    _ => "",
                };
                write!(f, "Controller {n}{name}")
            }
            Self::Note(n) => {
                let name = NOTES[usize::from(n % 12)];
                write!(f, "Note {n} ({name}{})", i32::from(n / 12) - 1)
            }
            // Instruments count them from 1.
            Self::Program(n) => write!(f, "Program {}", u32::from(n) + 1),
        }
    }
}

impl Signal {
    /// As it's kept in the settings.
    pub fn to_setting(signal: Option<Self>) -> String {
        match signal {
            None => String::new(),
            Some(Self::Controller(n)) => format!("controller {n}"),
            Some(Self::Note(n)) => format!("note {n}"),
            Some(Self::Program(n)) => format!("program {n}"),
        }
    }
}

impl FromStr for Signal {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (kind, n) = text.split_once(' ').ok_or(())?;
        let n = n.parse().ok().filter(|n| *n < 128).ok_or(())?;
        match kind {
            "controller" => Ok(Self::Controller(n)),
            "note" => Ok(Self::Note(n)),
            "program" => Ok(Self::Program(n)),
            _ => Err(()),
        }
    }
}

impl Device {
    /// As it's kept in the settings.
    pub fn to_setting(&self) -> String {
        match self {
            Self::Off => String::new(),
            Self::Any => "*".into(),
            Self::Named(n) => n.clone(),
        }
    }

    pub fn from_setting(text: &str) -> Self {
        match text {
            "" => Self::Off,
            "*" => Self::Any,
            n => Self::Named(n.into()),
        }
    }
}

/// Linux puts numbers after the name that change when it's plugged in again.
fn lasting_name(name: &str) -> &str {
    let digits =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match name.rsplit_once(' ') {
        Some((n, end))
            if end
                .split_once(':')
                .is_some_and(|(a, b)| digits(a) && digits(b)) =>
        {
            n
        }
        _ => name,
    }
}

fn connect(id: String, name: String) -> Result<Connection, String> {
    let fail = |e: String| {
        format!(
            "Can't listen to {name}: {e}. Maybe another program is using it."
        )
    };
    let mut input =
        MidiInput::new("VirtMus").map_err(|e| fail(e.to_string()))?;
    // Clocks and the like, which can come many times a second.
    input.ignore(Ignore::All);
    let port = input
        .find_port_by_id(&id)
        .ok_or_else(|| fail("it's gone".into()))?;
    let device = name.clone();
    let heard = move |_, bytes: &[u8], pressed: &mut Pressed| {
        let Some(message) = Message::parse(bytes) else {
            return;
        };
        let press = pressed.press(message);
        let device = device.clone();
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| s.heard_midi(&device, message, press));
        });
    };
    let connected =
        input.connect(&port, "Page turns", heard, Pressed::default());
    match connected {
        Ok(input) => Ok(Connection {
            id,
            name,
            _input: input,
        }),
        Err(e) => Err(fail(e.to_string())),
    }
}

impl Midi {
    /// Connect to the devices that are wanted, and to no others.
    fn look(&mut self, wanted: &Device) -> Result<(), String> {
        let finder = match self.finder.take() {
            Some(finder) => finder,
            None => MidiInput::new("VirtMus").map_err(|e| e.to_string())?,
        };
        let ports: Vec<_> = finder
            .ports()
            .iter()
            .filter_map(|p| {
                let name = finder.port_name(p).ok()?;
                Some((p.id(), lasting_name(&name).to_string()))
            })
            .collect();
        self.finder = Some(finder);
        self.names = ports.iter().map(|(_, name)| name.clone()).collect();
        self.names.sort();
        self.names.dedup();
        self.connections.retain(|c| {
            wanted.wants(&c.name) && ports.iter().any(|(id, _)| *id == c.id)
        });
        let mut result = Ok(());
        for (id, name) in ports {
            let known = self.connections.iter().any(|c| c.id == id);
            if !known && wanted.wants(&name) {
                match connect(id, name) {
                    Ok(c) => self.connections.push(c),
                    Err(e) => result = Err(e),
                }
            }
        }
        result
    }
}

impl State {
    fn choosing_midi(&self) -> bool {
        self.ui().global::<App>().get_dialog() == Dialog::Options
    }

    /// Start or stop listening, as needed now.
    pub fn update_midi(&mut self) {
        let choosing = self.choosing_midi();
        let options = &self.settings.midi;
        let wanted = if choosing {
            Device::Any
        } else if self.live.is_some() && options.in_use() {
            options.device.clone()
        } else {
            Device::Off
        };
        if wanted == Device::Off {
            self.midi.timer.stop();
            self.midi.connections.clear();
            self.midi.learning = None;
            self.midi.problem = None;
            return;
        }
        let problem = self.midi.look(&wanted).err();
        if !self.midi.timer.running() {
            self.midi.timer.start(TimerMode::Repeated, LOOK, || {
                with_state(State::update_midi);
            });
        }
        let new = problem != self.midi.problem;
        self.midi.problem = problem;
        if choosing {
            self.show_midi();
        } else if let (true, Some(e)) = (new, &self.midi.problem) {
            self.hint(e);
        }
    }

    fn heard_midi(&mut self, device: &str, m: Message, press: bool) {
        if self.choosing_midi() {
            let mut text = format!(
                "Received from {device}: {}, channel {}, value {}",
                m.signal, m.channel, m.value
            );
            if let Signal::Program(_) = m.signal {
                text = format!(
                    "Received from {device}: {}, channel {}",
                    m.signal, m.channel
                );
            }
            self.ui().global::<App>().set_midi_heard(text.into());
            if let (true, Some(forward)) = (press, self.midi.learning) {
                if self.midi.draft.learn(forward, device, m) {
                    self.midi.learning = None;
                }
            }
            self.show_midi();
        } else if self.live.is_some() && press {
            if let Some(forward) = self.settings.midi.meaning(device, m) {
                self.turn(forward);
            }
        }
    }

    // ---- In the options

    pub fn start_midi_options(&mut self) {
        self.midi.draft = self.settings.midi.clone();
        self.midi.learning = None;
        self.ui().global::<App>().set_midi_heard("".into());
    }

    /// Wait for a message to use, or stop waiting.
    pub fn learn_midi(&mut self, forward: bool) {
        let same = self.midi.learning == Some(forward);
        self.midi.learning = (!same).then_some(forward);
        self.show_midi();
    }

    pub fn clear_midi(&mut self, forward: bool) {
        *self.midi.draft.signal(forward) = None;
        self.midi.learning = None;
        self.show_midi();
    }

    pub fn choose_midi(&mut self, device: usize, channel: usize) {
        let device = self.midi_devices().into_iter().nth(device);
        self.midi.draft.device = device.unwrap_or_default();
        self.midi.draft.channel =
            u8::try_from(channel).ok().filter(|c| *c > 0);
        self.show_midi();
    }

    /// What there is to choose from. A device that isn't there now stays.
    fn midi_devices(&self) -> Vec<Device> {
        let names = self.midi.names.iter().cloned().map(Device::Named);
        let mut all = vec![Device::Off, Device::Any];
        all.extend(names);
        if !all.contains(&self.midi.draft.device) {
            all.push(self.midi.draft.device.clone());
        }
        all
    }

    fn show_midi(&self) {
        let ui = self.ui();
        let g = ui.global::<App>();
        let draft = &self.midi.draft;
        let devices = self.midi_devices();
        let names: Vec<SharedString> = devices
            .iter()
            .map(|d| match d {
                Device::Off => "Off".into(),
                Device::Any => "Any device".into(),
                Device::Named(n) if self.midi.names.contains(n) => n.into(),
                Device::Named(n) => format!("{n} (not connected)").into(),
            })
            .collect();
        // A new list would disturb someone who is choosing from it.
        if !slint::Model::iter(&g.get_midi_devices()).eq(names.clone()) {
            g.set_midi_devices(ModelRc::from(names.as_slice()));
        }
        let chosen = devices.iter().position(|d| *d == draft.device);
        g.set_midi_device(chosen.unwrap_or(0) as i32);
        g.set_midi_channel(draft.channel.map_or(0, i32::from));
        let text = |signal: Option<Signal>, forward| {
            if self.midi.learning == Some(forward) {
                "Press the pedal or key now…".into()
            } else {
                signal.map_or("None".into(), |s| s.to_string().into())
            }
        };
        g.set_midi_forward(text(draft.forward, true));
        g.set_midi_back(text(draft.back, false));
        let learning = self.midi.learning;
        g.set_midi_learning(learning.map_or(0, |f| if f { 1 } else { 2 }));
        let set = draft.forward.is_some() || draft.back.is_some();
        let warning = if draft.forward.is_some() && draft.forward == draft.back
        {
            "Forward and Back have the same message, so it only goes forward."
        } else if set && draft.device == Device::Off {
            "Choose a device to use these."
        } else if let (Some(e), "") =
            (&self.midi.problem, g.get_midi_heard().as_str())
        {
            // Once something arrives, the other devices don't matter.
            e
        } else {
            ""
        };
        g.set_midi_warning(warning.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(bytes: &[u8]) -> Message {
        Message::parse(bytes).unwrap()
    }

    #[test]
    fn reads_messages() {
        let m = |channel, signal, value| Message {
            channel,
            signal,
            value,
        };
        assert_eq!(message(&[0xb0, 67, 90]), m(1, Signal::Controller(67), 90));
        assert_eq!(message(&[0x9f, 21, 64]), m(16, Signal::Note(21), 64));
        assert_eq!(message(&[0x81, 21, 64]), m(2, Signal::Note(21), 0));
        assert_eq!(message(&[0xc2, 5]), m(3, Signal::Program(5), 127));
        // Clock, active sensing, bend, "all notes off", and half a message.
        for other in [
            &[0xf8][..],
            &[0xfe],
            &[0xe0, 0, 64],
            &[0xb0, 123, 0],
            &[0xb0, 64],
            &[],
        ] {
            assert_eq!(Message::parse(other), None);
        }
    }

    #[test]
    fn a_wavering_pedal_is_one_press() {
        let mut pressed = Pressed::default();
        let mut press = |bytes: &[u8]| pressed.press(message(bytes));
        let results = [10, 70, 60, 66, 127, 50, 64, 20, 64, 0]
            .map(|value| press(&[0xb0, 67, value]));
        let expected = [1, 8];
        for (i, p) in results.iter().enumerate() {
            assert_eq!(*p, expected.contains(&i), "{i}");
        }
        // Another channel is another pedal.
        assert!(press(&[0xb0, 67, 127]) && press(&[0xb1, 67, 127]));
        // Keys: down, and up in both ways.
        assert!(press(&[0x90, 21, 1]) && press(&[0x90, 21, 1]));
        assert!(!press(&[0x90, 21, 0]) && !press(&[0x80, 21, 64]));
    }

    #[test]
    fn learns_messages() {
        let mut o = Options::default();
        assert!(o.learn(true, "Piano", message(&[0xb2, 67, 127])));
        assert_eq!(o.device, Device::Named("Piano".into()));
        assert_eq!(o.channel, Some(3));
        assert!(!o.learn(false, "Other", message(&[0xb2, 66, 127])));
        assert!(o.learn(false, "Piano", message(&[0xb2, 66, 127])));
        assert_eq!(o.channel, Some(3));

        let meaning = |o: &Options, device: &str, bytes: &[u8]| {
            o.meaning(device, message(bytes))
        };
        assert_eq!(meaning(&o, "Piano", &[0xb2, 67, 127]), Some(true));
        assert_eq!(meaning(&o, "Piano", &[0xb2, 66, 127]), Some(false));
        assert_eq!(meaning(&o, "Piano", &[0xb2, 64, 127]), None);
        assert_eq!(meaning(&o, "Piano", &[0xb0, 67, 127]), None);
        assert_eq!(meaning(&o, "Other", &[0xb2, 67, 127]), None);

        // On another channel, so both have to be heard.
        assert!(o.learn(false, "Piano", message(&[0x90, 21, 80])));
        assert_eq!(o.channel, None);
        assert_eq!(meaning(&o, "Piano", &[0xb2, 67, 127]), Some(true));
        assert_eq!(meaning(&o, "Piano", &[0x90, 21, 80]), Some(false));
    }

    #[test]
    fn names_things() {
        assert_eq!(
            lasting_name("CASIO:CASIO MIDI 1 20:0"),
            "CASIO:CASIO MIDI 1"
        );
        assert_eq!(lasting_name("Launchkey 25"), "Launchkey 25");
        assert_eq!(Signal::Note(21).to_string(), "Note 21 (A0)");
        assert_eq!(Signal::Note(60).to_string(), "Note 60 (C4)");
        for s in [
            Signal::Controller(67),
            Signal::Note(0),
            Signal::Program(127),
        ] {
            assert_eq!(Signal::to_setting(Some(s)).parse(), Ok(s));
        }
        for bad in ["", "note", "note 128", "bend 1"] {
            assert_eq!(bad.parse::<Signal>(), Err(()));
        }
    }
}
