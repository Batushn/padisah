//! MIDI I/O. On Linux and macOS Padisah creates virtual ports that any DAW
//! can see. Windows has no virtual ports, so there the user picks an
//! existing port (for example one created with loopMIDI).

use crate::config::MidiSettings;
use crossbeam_channel::{Receiver, Sender, unbounded};
use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

pub struct MidiIo {
    out: Option<MidiOutputConnection>,
    _input: Option<MidiInputConnection<Sender<Vec<u8>>>>,
    pub rx: Receiver<Vec<u8>>,
    pub status: String,
}

pub fn output_port_names() -> Vec<String> {
    MidiOutput::new("padisah-list")
        .map(|m| {
            m.ports()
                .iter()
                .filter_map(|p| m.port_name(p).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn input_port_names() -> Vec<String> {
    MidiInput::new("padisah-list")
        .map(|m| {
            m.ports()
                .iter()
                .filter_map(|p| m.port_name(p).ok())
                .collect()
        })
        .unwrap_or_default()
}

impl MidiIo {
    pub fn open(s: &MidiSettings) -> Self {
        let (tx, rx) = unbounded();
        let mut status = Vec::new();

        let out = (|| -> Result<MidiOutputConnection, String> {
            let m = MidiOutput::new(&s.port_name).map_err(|e| e.to_string())?;
            if let Some(want) = s.output_port.as_deref().filter(|w| !w.is_empty()) {
                let port = m
                    .ports()
                    .into_iter()
                    .find(|p| m.port_name(p).is_ok_and(|n| n == want))
                    .ok_or_else(|| format!("MIDI port '{want}' not found"))?;
                return m.connect(&port, &s.port_name).map_err(|e| e.to_string());
            }
            #[cfg(unix)]
            {
                use midir::os::unix::VirtualOutput;
                m.create_virtual(&s.port_name).map_err(|e| e.to_string())
            }
            #[cfg(not(unix))]
            {
                Err("choose a MIDI output port (e.g. loopMIDI) in the MIDI tab".to_string())
            }
        })();
        let out = match out {
            Ok(c) => {
                status.push(format!(
                    "MIDI out: {}",
                    s.output_port.clone().unwrap_or_else(|| s.port_name.clone())
                ));
                Some(c)
            }
            Err(e) => {
                status.push(e);
                None
            }
        };

        let input = (|| -> Result<MidiInputConnection<Sender<Vec<u8>>>, String> {
            let m = MidiInput::new(&format!("{} In", s.port_name)).map_err(|e| e.to_string())?;
            let cb = |_ts: u64, msg: &[u8], tx: &mut Sender<Vec<u8>>| {
                let _ = tx.send(msg.to_vec());
            };
            if let Some(want) = s.input_port.as_deref().filter(|w| !w.is_empty()) {
                let port = m
                    .ports()
                    .into_iter()
                    .find(|p| m.port_name(p).is_ok_and(|n| n == want))
                    .ok_or_else(|| format!("MIDI input '{want}' not found"))?;
                return m
                    .connect(&port, "padisah-in", cb, tx.clone())
                    .map_err(|e| e.to_string());
            }
            #[cfg(unix)]
            {
                use midir::os::unix::VirtualInput;
                m.create_virtual(&format!("{} Feedback", s.port_name), cb, tx.clone())
                    .map_err(|e| e.to_string())
            }
            #[cfg(not(unix))]
            {
                Err(String::new())
            }
        })();
        let input = match input {
            Ok(c) => Some(c),
            Err(e) => {
                if !e.is_empty() {
                    status.push(e);
                }
                None
            }
        };

        Self {
            out,
            _input: input,
            rx,
            status: status.join(" · "),
        }
    }

    pub fn send(&mut self, msg: &[u8]) {
        if let Some(out) = &mut self.out {
            let _ = out.send(msg);
        }
    }
}
