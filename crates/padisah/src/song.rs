//! The music the looper holds, as plain data: sixteen loop channels of
//! notes. The device records into it, the Studio tab edits it, and the
//! engine compiles it into audio commands for the mixer.

use serde::{Deserialize, Serialize};

pub const CHANNELS: usize = 16;
/// Loop lengths on offer, in bars.
pub const BAR_CHOICES: [u32; 5] = [1, 2, 4, 8, 16];
pub const BEATS_PER_BAR: f32 = 4.0;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Note {
    /// Start, in beats from the top of the loop.
    pub pos: f32,
    /// Length in beats. 0 for a one-shot pad hit.
    pub len: f32,
    pub group: u8,
    pub pad: u8,
    /// MIDI pitch of an instrument note (Keyboard / Chords mode); a pad hit has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f32>,
    pub vel: f32,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            pos: 0.0,
            len: 0.0,
            group: 0,
            pad: 0,
            pitch: None,
            vel: 0.8,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Channel {
    pub name: String,
    pub muted: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Song {
    pub bars: u32,
    pub channels: Vec<Channel>,
}

impl Default for Song {
    fn default() -> Self {
        Self {
            bars: 4,
            channels: vec![Channel::default(); CHANNELS],
        }
    }
}

impl Song {
    pub fn normalize(&mut self) {
        self.channels.resize_with(CHANNELS, Channel::default);
        if !BAR_CHOICES.contains(&self.bars) {
            self.bars = 4;
        }
        for c in &mut self.channels {
            c.notes.retain(|n| n.pos.is_finite() && n.pos >= 0.0);
            for n in &mut c.notes {
                n.len = if n.len.is_finite() {
                    n.len.max(0.0)
                } else {
                    0.0
                };
                n.vel = n.vel.clamp(0.0, 1.0);
                n.pad = n.pad.min(15);
                n.group = n.group.min(7);
            }
        }
    }

    pub fn beats(&self) -> f32 {
        self.bars as f32 * BEATS_PER_BAR
    }

    /// Double the loop: the second half repeats the first.
    pub fn double(&mut self) -> bool {
        let Some(next) = BAR_CHOICES.iter().find(|b| **b == self.bars * 2) else {
            return false;
        };
        let len = self.beats();
        for c in &mut self.channels {
            let copy: Vec<Note> = c
                .notes
                .iter()
                .filter(|n| n.pos < len)
                .map(|n| Note {
                    pos: n.pos + len,
                    ..n.clone()
                })
                .collect();
            c.notes.extend(copy);
        }
        self.bars = *next;
        true
    }
}

impl Channel {
    /// Snap every note start to a grid (in beats).
    pub fn quantize(&mut self, grid: f32, loop_beats: f32) {
        if grid <= 0.0 {
            return;
        }
        for n in &mut self.notes {
            n.pos = ((n.pos / grid).round() * grid).rem_euclid(loop_beats.max(grid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_repeats_the_first_half() {
        let mut s = Song {
            bars: 2,
            ..Song::default()
        };
        s.channels[0].notes.push(Note {
            pos: 1.0,
            ..Note::default()
        });
        assert!(s.double());
        assert_eq!(s.bars, 4);
        let pos: Vec<f32> = s.channels[0].notes.iter().map(|n| n.pos).collect();
        assert_eq!(pos, vec![1.0, 9.0]);
        s.bars = 16;
        assert!(!s.double());
    }

    #[test]
    fn quantize_snaps_and_wraps() {
        let mut c = Channel::default();
        for pos in [0.1, 0.4, 15.95] {
            c.notes.push(Note {
                pos,
                ..Note::default()
            });
        }
        c.quantize(0.25, 16.0);
        let pos: Vec<f32> = c.notes.iter().map(|n| n.pos).collect();
        assert_eq!(pos, vec![0.0, 0.5, 0.0]);
    }

    #[test]
    fn empty_song_stays_small_on_disk() {
        let text = toml::to_string(&Song::default()).unwrap();
        assert!(text.len() < 1500, "{}", text.len());
        let back: Song = toml::from_str(&text).unwrap();
        assert_eq!(back, Song::default());
    }
}
