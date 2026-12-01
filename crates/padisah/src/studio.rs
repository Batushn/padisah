//! The Studio tab: edit what the looper holds (a step grid for pads, a piano
//! roll for instrument notes), chop and trim samples, and export the result.

use super::*;
use crate::edit;
use crate::song::{BAR_CHOICES, Note};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
enum Chop {
    Equal(usize),
    Hits,
}

struct Wave {
    path: PathBuf,
    sample: Arc<audio::Sample>,
    peaks: Vec<(f32, f32)>,
    hits: Vec<(f32, f32)>,
}

pub(super) struct Studio {
    /// Piano roll (instrument notes) instead of the pad grid.
    keys: bool,
    /// Grid step in beats.
    snap: f32,
    /// Painting with the mouse held: adding (true) or erasing, and the last cell.
    paint: Option<(bool, (usize, i64))>,
    wave: Option<Wave>,
    /// Selected part of the sample, 0..1.
    sel: (f32, f32),
    sel_anchor: f32,
    chop: Chop,
    chop_group: Option<usize>,
    repeats: u32,
}

impl Default for Studio {
    fn default() -> Self {
        Self {
            keys: false,
            snap: 0.25,
            paint: None,
            wave: None,
            sel: (0.0, 1.0),
            sel_anchor: 0.0,
            chop: Chop::Equal(8),
            chop_group: None,
            repeats: 2,
        }
    }
}

const SNAPS: [(f32, &str); 4] = [(1.0, "1/4"), (0.5, "1/8"), (0.25, "1/16"), (0.125, "1/32")];
const GREEN: Color32 = Color32::from_rgb(40, 220, 110);
const BLUE: Color32 = Color32::from_rgb(70, 130, 255);
const RED: Color32 = Color32::from_rgb(255, 70, 80);

#[derive(Clone, Copy, PartialEq)]
enum Lane {
    Pad(usize),
    Pitch(i32),
}

fn in_lane(n: &Note, lane: Lane, group: usize) -> bool {
    match (lane, n.pitch) {
        (Lane::Pad(p), None) => n.group as usize == group && n.pad as usize == p,
        (Lane::Pitch(p), Some(pitch)) => pitch.round() as i32 == p,
        _ => false,
    }
}

fn tool(ui: &mut egui::Ui, label: &str, tip: &str) -> bool {
    ui.add(
        egui::Button::new(egui::RichText::new(label).font(brand::display_font(10.5)))
            .fill(PAD_BG)
            .min_size(Vec2::new(0.0, 26.0)),
    )
    .on_hover_text(tip)
    .clicked()
}

impl PadisahApp {
    pub(super) fn studio_tab(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        settings: &config::Settings,
        theme: &Theme,
        status: &crate::engine::Status,
    ) {
        let accent = c32(theme.accent());
        let width = ui.available_width() - 8.0;
        let ch = status.loop_target.min(crate::song::CHANNELS - 1);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if chip(ui, "SONG", !self.mixer_ui.open, accent).clicked() {
                self.mixer_ui.open = false;
            }
            if chip(ui, "MIXER", self.mixer_ui.open, accent)
                .on_hover_text("Tracks, effects and routing (F9)")
                .clicked()
            {
                self.mixer_ui.open = true;
            }
        });
        ui.add_space(6.0);
        if self.mixer_ui.open {
            self.mixer_view(ui, session, theme, status);
            return;
        }
        self.loops_card(ui, session, theme, status, width, true);
        ui.add_space(8.0);

        // ------------------------------------------------ pattern editor
        card(ui, &format!("PATTERN · LOOP {}", ch + 1), width, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if chip(ui, "PADS", !self.studio.keys, accent).clicked() {
                    self.studio.keys = false;
                }
                if chip(ui, "KEYS", self.studio.keys, accent)
                    .on_hover_text("Piano roll for the notes played in Keyboard and Chords mode")
                    .clicked()
                {
                    self.studio.keys = true;
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("GRID")
                        .font(brand::display_font(10.0))
                        .color(brand::MUTED),
                );
                for (v, label) in SNAPS {
                    if chip(ui, label, (self.studio.snap - v).abs() < 1e-4, accent).clicked() {
                        self.studio.snap = v;
                    }
                }
                if !self.studio.keys {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("GROUP")
                            .font(brand::display_font(10.0))
                            .color(brand::MUTED),
                    );
                    for g in 0..GROUPS {
                        let has = session.song.channels[ch]
                            .notes
                            .iter()
                            .any(|n| n.pitch.is_none() && n.group as usize == g);
                        let col = if has {
                            GREEN
                        } else {
                            c32(theme.group_color(g))
                        };
                        if chip(
                            ui,
                            &group_letter(g).to_string(),
                            session.current_group == g,
                            col,
                        )
                        .on_hover_text(&session.groups[g].name)
                        .clicked()
                        {
                            session.current_group = g;
                        }
                    }
                }
            });
            ui.add_space(6.0);
            self.pattern_grid(ui, session, theme, status, ch);
            hint(
                ui,
                "Click or drag: add notes · on a note: erase · right-click a note: change its velocity · click a name: hear it",
            );
        });
        ui.add_space(8.0);

        // ------------------------------------------------ sample editor
        card(
            ui,
            &format!("SAMPLE · PAD {}", status.selected_pad + 1),
            width,
            |ui| {
                self.sample_editor(ui, session, settings, status, accent);
            },
        );
        ui.add_space(8.0);

        // ------------------------------------------------ export
        card(ui, "EXPORT", width, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label("Play the loop");
                for r in [1u32, 2, 4, 8] {
                    if chip(ui, &format!("{r}×"), self.studio.repeats == r, accent).clicked() {
                        self.studio.repeats = r;
                    }
                }
                ui.add_space(8.0);
                if tool(
                    ui,
                    "EXPORT WAV…",
                    "Render the loops that are playing into one audio file",
                ) && let Some(path) = rfd::FileDialog::new()
                    .set_directory(settings.primary_library())
                    .set_file_name("Padisah loop.wav")
                    .add_filter("WAV", &["wav"])
                    .save_file()
                {
                    self.send(Command::Bounce {
                        path,
                        repeats: self.studio.repeats,
                    });
                    self.notify("Exported");
                }
                ui.add_space(8.0);
                let rec = status.take.is_some();
                let label = match status.take {
                    Some(s) => format!("STOP TAKE · {:02}:{:02}", s as u32 / 60, s as u32 % 60),
                    None => "RECORD A TAKE".to_string(),
                };
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(label)
                                .font(brand::display_font(10.5))
                                .color(if rec { Color32::BLACK } else { RED }),
                        )
                        .fill(if rec { RED } else { PAD_BG })
                        .min_size(Vec2::new(0.0, 26.0)),
                    )
                    .on_hover_text(
                        "Record everything you hear (pads, loops, effects) into Library/Takes",
                    )
                    .clicked()
                {
                    self.send(Command::ToggleTake);
                }
            });
            hint(
                ui,
                "Export renders the loops exactly, without effects. A take records your performance as you play it, effects included.",
            );
        });
    }

    /// The sixteen loops: select, stop and start; `tools` adds the edit buttons.
    pub(super) fn loops_card(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        theme: &Theme,
        status: &crate::engine::Status,
        width: f32,
        tools: bool,
    ) {
        let accent = c32(theme.accent());
        let ch = status.loop_target.min(crate::song::CHANNELS - 1);
        card(ui, "LOOPS", width, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for i in 0..crate::song::CHANNELS {
                    let c = &session.song.channels[i];
                    let color = if status.loop_rec && i == ch {
                        RED
                    } else if c.notes.is_empty() {
                        brand::MUTED
                    } else if c.muted {
                        BLUE
                    } else {
                        GREEN
                    };
                    let label = if c.notes.is_empty() {
                        format!("{:02}", i + 1)
                    } else {
                        format!("{:02} · {}", i + 1, c.notes.len())
                    };
                    let r = chip(ui, &label, i == ch, color)
                        .on_hover_text("Click: select this loop\nRight-click: stop or start it");
                    if r.clicked() {
                        self.send(Command::LoopSelect(i));
                    }
                    if r.secondary_clicked() && !c.notes.is_empty() {
                        session.song.channels[i].muted = !c.muted;
                    }
                }
            });
            if !tools {
                hint(
                    ui,
                    "Green: playing · blue: stopped · red: recording. Click selects, right-click stops or starts. Edit the notes in the Studio tab.",
                );
                return;
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let muted = session.song.channels[ch].muted;
                if tool(
                    ui,
                    if muted { "START" } else { "STOP" },
                    "Stop or start the selected loop (it keeps its notes)",
                ) {
                    session.song.channels[ch].muted = !muted;
                }
                if tool(ui, "CLEAR", "Delete every note of the selected loop") {
                    session.song.channels[ch].notes.clear();
                }
                if tool(
                    ui,
                    "UNDO",
                    "Bring back the loop as it was before the last recording",
                ) {
                    self.send(Command::LoopUndo);
                }
                if tool(
                    ui,
                    "QUANTIZE",
                    "Snap the notes of the selected loop to the grid below",
                ) {
                    let beats = session.song.beats();
                    session.song.channels[ch].quantize(self.studio.snap, beats);
                }
                if tool(
                    ui,
                    "DOUBLE",
                    "Make the loop twice as long; the second half repeats the first",
                ) && !session.song.double()
                {
                    self.notify("16 bars is the longest loop");
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("BARS")
                        .font(brand::display_font(10.0))
                        .color(brand::MUTED),
                );
                for b in BAR_CHOICES {
                    if chip(ui, &b.to_string(), session.song.bars == b, accent).clicked() {
                        session.song.bars = b;
                    }
                }
            });
        });
    }

    fn pattern_grid(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        theme: &Theme,
        status: &crate::engine::Status,
        ch: usize,
    ) {
        let group = session.current_group;
        let snap = self.studio.snap;
        let beats = session.song.beats();
        let steps = (beats / snap).round().max(1.0) as usize;
        let keys = self.studio.keys;

        let lanes: Vec<Lane> = if keys {
            let pitches: Vec<i32> = session.song.channels[ch]
                .notes
                .iter()
                .filter_map(|n| n.pitch.map(|p| p.round() as i32))
                .collect();
            let lo = pitches.iter().copied().min().unwrap_or(60).min(48) - 1;
            let hi = pitches.iter().copied().max().unwrap_or(60).max(72) + 1;
            (lo..=hi).rev().map(Lane::Pitch).collect()
        } else {
            (0..PADS).rev().map(Lane::Pad).collect()
        };

        let label_w = 132.0;
        let head = 16.0;
        let lane_h = if keys { 13.0 } else { 21.0 };
        let cell = ((ui.available_width() - label_w - 14.0) / steps as f32).max(11.0);
        let size = Vec2::new(
            label_w + cell * steps as f32,
            head + lane_h * lanes.len() as f32,
        );

        egui::ScrollArea::horizontal()
            .id_salt("pattern")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let p = ui.painter_at(rect);
                let gx = rect.left() + label_w;
                let gy = rect.top() + head;
                let font = FontId::proportional(11.0);
                let small = brand::display_font(9.0);

                // background: one block per beat, bars a little lighter at the start
                p.rect_filled(rect, 3.0, PANEL);
                let per_beat = 1.0 / snap;
                for b in 0..beats as usize {
                    let x0 = gx + b as f32 * per_beat * cell;
                    let r = Rect::from_min_size(
                        Pos2::new(x0, gy),
                        Vec2::new(per_beat * cell, lane_h * lanes.len() as f32),
                    );
                    p.rect_filled(
                        r,
                        0.0,
                        if b % 2 == 0 {
                            Color32::from_rgb(24, 24, 29)
                        } else {
                            Color32::from_rgb(19, 19, 23)
                        },
                    );
                    if b % 4 == 0 {
                        p.text(
                            Pos2::new(x0 + 3.0, rect.top() + 2.0),
                            egui::Align2::LEFT_TOP,
                            format!("{}", b / 4 + 1),
                            small.clone(),
                            brand::MUTED,
                        );
                    }
                }
                // lanes
                for (i, lane) in lanes.iter().enumerate() {
                    let y = gy + i as f32 * lane_h;
                    let (name, color) = match *lane {
                        Lane::Pad(pad) => {
                            let slot = &session.groups[group].pads[pad];
                            let col = slot
                                .color
                                .as_deref()
                                .and_then(Rgb::from_hex)
                                .unwrap_or(theme.group_color(group));
                            let name = slot.display_name();
                            (
                                if name.is_empty() {
                                    format!("{:02}", pad + 1)
                                } else {
                                    name
                                },
                                if slot.sample.is_some() {
                                    led_display(col, PANEL)
                                } else {
                                    brand::LINE
                                },
                            )
                        }
                        Lane::Pitch(n) => {
                            let black = matches!(n.rem_euclid(12), 1 | 3 | 6 | 8 | 10);
                            if black {
                                p.rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(gx, y),
                                        Vec2::new(cell * steps as f32, lane_h),
                                    ),
                                    0.0,
                                    Color32::from_black_alpha(70),
                                );
                            }
                            (
                                if n.rem_euclid(12) == 0 || lane_h > 16.0 {
                                    crate::synth::note_name(n)
                                } else {
                                    String::new()
                                },
                                if black { brand::MUTED } else { brand::INK },
                            )
                        }
                    };
                    p.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(rect.left() + 4.0, y + 4.0),
                            Vec2::new(4.0, lane_h - 8.0),
                        ),
                        1.0,
                        color,
                    );
                    let galley = p.layout_no_wrap(name, font.clone(), brand::INK);
                    p.with_clip_rect(Rect::from_min_size(
                        Pos2::new(rect.left(), y),
                        Vec2::new(label_w - 6.0, lane_h),
                    ))
                    .galley(
                        Pos2::new(rect.left() + 13.0, y + (lane_h - galley.size().y) / 2.0),
                        galley,
                        brand::INK,
                    );
                    p.line_segment(
                        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                        Stroke::new(1.0, Color32::from_black_alpha(90)),
                    );
                    // notes of this lane
                    let note_color = if keys { c32(theme.accent()) } else { color };
                    for n in session.song.channels[ch]
                        .notes
                        .iter()
                        .filter(|n| in_lane(n, *lane, group) && n.pos < beats)
                    {
                        let x = gx + n.pos / snap * cell;
                        let w = if n.pitch.is_some() {
                            (n.len / snap * cell).max(cell) - 1.0
                        } else {
                            (cell - 2.0).max(5.0)
                        };
                        let r = Rect::from_min_size(
                            Pos2::new(x + 1.0, y + 2.0),
                            Vec2::new(w, lane_h - 4.0),
                        );
                        p.rect_filled(r, 2.0, note_color.gamma_multiply(0.3 + 0.7 * n.vel));
                    }
                }
                // grid lines
                for s in 0..=steps {
                    let x = gx + s as f32 * cell;
                    let pos = s as f32 * snap;
                    let (w, a) = if (pos % 4.0).abs() < 1e-4 {
                        (1.5, 150)
                    } else if pos.fract().abs() < 1e-4 {
                        (1.0, 90)
                    } else {
                        (1.0, 35)
                    };
                    p.line_segment(
                        [Pos2::new(x, gy), Pos2::new(x, rect.bottom())],
                        Stroke::new(w, Color32::from_black_alpha(a)),
                    );
                }
                if status.loop_run {
                    let x = gx + status.loop_pos * steps as f32 * cell;
                    p.line_segment(
                        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                        Stroke::new(2.0, if status.loop_rec { RED } else { brand::INK }),
                    );
                }

                // mouse: paint notes in, or erase them
                let (pressed, down, secondary) = ui.input(|i| {
                    (
                        i.pointer.primary_pressed(),
                        i.pointer.primary_down(),
                        i.pointer.secondary_pressed(),
                    )
                });
                if !down {
                    self.studio.paint = None;
                }
                let Some(pos) = resp.hover_pos().or(resp.interact_pointer_pos()) else {
                    return;
                };
                if pos.y < gy {
                    return;
                }
                let li = (((pos.y - gy) / lane_h) as usize).min(lanes.len() - 1);
                let lane = lanes[li];
                if pos.x < gx {
                    if pressed && let Lane::Pad(pad) = lane {
                        self.send(Command::TriggerPad { pad, velocity: 0.8 });
                        self.send(Command::ReleasePad { pad });
                    }
                    return;
                }
                let step = ((pos.x - gx) / cell).floor() as i64;
                if step < 0 || step >= steps as i64 {
                    return;
                }
                let at = step as f32 * snap;
                let notes = &mut session.song.channels[ch].notes;
                let found = notes.iter().position(|n| {
                    in_lane(n, lane, group)
                        && at + 1e-4 >= (n.pos / snap).floor() * snap
                        && at < (n.pos / snap).floor() * snap + n.len.max(snap) - 1e-4
                });
                if secondary {
                    if let Some(i) = found {
                        notes[i].vel = match notes[i].vel {
                            v if v > 0.85 => 0.7,
                            v if v > 0.55 => 0.4,
                            _ => 1.0,
                        };
                    }
                    return;
                }
                let mode = if pressed {
                    let adding = found.is_none();
                    self.studio.paint = Some((adding, (usize::MAX, -1)));
                    adding
                } else if let Some((adding, _)) = self.studio.paint {
                    adding
                } else {
                    return;
                };
                if self
                    .studio
                    .paint
                    .is_some_and(|(_, last)| last == (li, step))
                {
                    return;
                }
                self.studio.paint = Some((mode, (li, step)));
                match (mode, found) {
                    (true, None) => {
                        let (pad, pitch, len) = match lane {
                            Lane::Pad(p) => (p as u8, None, 0.0),
                            Lane::Pitch(n) => (0, Some(n as f32), snap),
                        };
                        notes.push(Note {
                            pos: at,
                            len,
                            group: group as u8,
                            pad,
                            pitch,
                            vel: 0.8,
                        });
                        // hear it, unless that would be recorded or doubled
                        if let Lane::Pad(pad) = lane
                            && !status.loop_run
                            && !status.loop_rec
                        {
                            self.send(Command::TriggerPad { pad, velocity: 0.8 });
                            self.send(Command::ReleasePad { pad });
                        }
                    }
                    (false, Some(i)) => {
                        notes.remove(i);
                    }
                    _ => {}
                }
            });
    }

    fn sample_editor(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        settings: &config::Settings,
        status: &crate::engine::Status,
        accent: Color32,
    ) {
        let pad = status.selected_pad.min(PADS - 1);
        let Some(path) = session.pad(pad).sample.clone() else {
            hint(
                ui,
                "Hit or click a pad that has a sample to edit and chop it here.",
            );
            return;
        };
        if self.studio.wave.as_ref().is_none_or(|w| w.path != path) {
            self.studio.sel = (0.0, 1.0);
            self.studio.wave = audio::load_sample(&path).ok().map(|s| {
                let sample = Arc::new(s);
                Wave {
                    peaks: edit::peaks(&sample, 900),
                    hits: edit::hit_slices(&sample, PADS),
                    path: path.clone(),
                    sample,
                }
            });
        }
        let Some(wave) = &self.studio.wave else {
            hint(ui, "This file could not be opened.");
            return;
        };
        let secs = wave.sample.frames.len() as f32 / wave.sample.rate.max(1) as f32;
        let sample = wave.sample.clone();
        let (a, b) = self.studio.sel;
        let slices: Vec<(f32, f32)> = match self.studio.chop {
            Chop::Equal(n) => edit::equal_slices(n)
                .into_iter()
                .map(|(s, e)| (a + (b - a) * s, a + (b - a) * e))
                .collect(),
            Chop::Hits => wave
                .hits
                .iter()
                .copied()
                .filter(|(s, _)| *s >= a - 1e-4 && *s < b)
                .map(|(s, e)| (s, e.min(b)))
                .collect(),
        };

        ui.label(
            egui::RichText::new(format!(
                "{}  ·  {secs:.2} s",
                path.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ))
            .color(brand::MUTED),
        );
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 96.0),
            Sense::click_and_drag(),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3.0, Color32::from_rgb(12, 12, 15));
        let n = wave.peaks.len().max(1);
        let mid = rect.center().y;
        let half = rect.height() / 2.0 - 4.0;
        for (i, (lo, hi)) in wave.peaks.iter().enumerate() {
            let t = i as f32 / n as f32;
            let x = rect.left() + t * rect.width();
            let inside = t >= a && t <= b;
            p.line_segment(
                [
                    Pos2::new(x, mid - hi.clamp(0.0, 1.0) * half - 0.5),
                    Pos2::new(x, mid - lo.clamp(-1.0, 0.0) * half + 0.5),
                ],
                Stroke::new(
                    (rect.width() / n as f32).max(1.0),
                    if inside { accent } else { brand::LINE },
                ),
            );
        }
        for (i, (s, _)) in slices.iter().enumerate() {
            let x = rect.left() + s * rect.width();
            p.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0, brand::INK),
            );
            p.text(
                Pos2::new(x + 3.0, rect.top() + 2.0),
                egui::Align2::LEFT_TOP,
                format!("{}", i + 1),
                brand::display_font(9.0),
                brand::INK,
            );
        }
        // drag on the waveform to select a part; double-click selects all
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            if resp.drag_started() {
                self.studio.sel_anchor = t;
            }
            if resp.dragged() {
                let o = self.studio.sel_anchor;
                if (t - o).abs() > 0.004 {
                    self.studio.sel = (o.min(t), o.max(t));
                }
            }
        }
        if resp.double_clicked() {
            self.studio.sel = (0.0, 1.0);
        }
        if resp.clicked() {
            self.send(Command::Preview(path.clone()));
        }
        hint(
            ui,
            "Drag on the wave to select a part · double-click: select all · click: play the file",
        );
        ui.add_space(4.0);

        let library = settings.primary_library();
        let assign = |app: &mut Self, what: &str, s: audio::Sample| match edit::save_edit(
            &library, &path, what, &s,
        ) {
            Ok(new) => {
                app.send(Command::Assign { pad, path: new });
                app.send(Command::RescanLibrary);
                app.notify(format!("Pad {} now plays the edited copy", pad + 1));
            }
            Err(e) => app.notify(format!("Could not save: {e}")),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if tool(ui, "TRIM", "Keep only the selected part") {
                assign(self, "trim", edit::cut(&sample, a, b));
            }
            if tool(ui, "REVERSE", "Play it backwards") {
                assign(self, "rev", edit::reverse(&sample));
            }
            if tool(ui, "NORMALIZE", "Make it as loud as it can be without clipping") {
                assign(self, "norm", edit::normalize(&sample));
            }
            ui.add_space(14.0);
            ui.label(egui::RichText::new("CHOP").font(brand::display_font(10.0)).color(brand::MUTED));
            for (c, label) in [
                (Chop::Equal(4), "4"),
                (Chop::Equal(8), "8"),
                (Chop::Equal(16), "16"),
                (Chop::Hits, "HITS"),
            ] {
                if chip(ui, label, self.studio.chop == c, accent)
                    .on_hover_text(if c == Chop::Hits {
                        "Cut where the hits are"
                    } else {
                        "Cut into equal parts"
                    })
                    .clicked()
                {
                    self.studio.chop = c;
                }
            }
            ui.label(egui::RichText::new("TO").font(brand::display_font(10.0)).color(brand::MUTED));
            let target = self.studio.chop_group.unwrap_or_else(|| {
                // the first group with nothing on it, else the current one
                (0..GROUPS)
                    .find(|g| session.groups[*g].pads.iter().all(|p| p.sample.is_none()))
                    .unwrap_or(session.current_group)
            });
            egui::ComboBox::from_id_salt("chop_group")
                .selected_text(format!("Group {}", group_letter(target)))
                .width(86.0)
                .show_ui(ui, |ui| {
                    for g in 0..GROUPS {
                        let empty = session.groups[g].pads.iter().all(|p| p.sample.is_none());
                        let text = format!(
                            "Group {}{}",
                            group_letter(g),
                            if empty { "  (empty)" } else { "" }
                        );
                        if ui.selectable_label(target == g, text).clicked() {
                            self.studio.chop_group = Some(g);
                        }
                    }
                });
            if tool(
                ui,
                &format!("CHOP TO {} PADS", slices.len().min(PADS)),
                "Write the slices as files and put them on the pads of that group (what is on those pads is replaced)",
            ) {
                match edit::save_slices(&library, &path, &sample, &slices) {
                    Ok(files) if !files.is_empty() => {
                        let name: String = path
                            .file_stem()
                            .map(|s| s.to_string_lossy().chars().take(24).collect())
                            .unwrap_or_default();
                        let g = &mut session.groups[target];
                        g.name = name;
                        for (i, slot) in g.pads.iter_mut().enumerate() {
                            *slot = match files.get(i) {
                                Some(f) => config::PadSlot {
                                    sample: Some(f.clone()),
                                    // slices cut each other, like on a sampler
                                    choke: 3,
                                    ..Default::default()
                                },
                                None => Default::default(),
                            };
                        }
                        session.current_group = target;
                        self.studio.chop_group = None;
                        self.send(Command::RescanLibrary);
                        self.notify(format!(
                            "{} slices on group {}",
                            files.len().min(PADS),
                            group_letter(target)
                        ));
                    }
                    Ok(_) => self.notify("Nothing to chop in the selection"),
                    Err(e) => self.notify(format!("Could not save: {e}")),
                }
            }
        });
    }
}
