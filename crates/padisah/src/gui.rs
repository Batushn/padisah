//! Desktop app (egui): sample library, live pad grid mirroring the
//! controller, pad editor, MIDI / Keys mapping, theme editor and settings.

use crate::audio;
use crate::config::{self, Aftertouch, EncoderMode, GROUPS, Mode, PADS, StripMode, group_letter};
use crate::engine::{Command, SharedRef};
use crate::keys;
use crate::midi;
use crate::theme::{self, BootAnimation, HitEffect, HitStyle, IdleAnimation, Theme};
use crossbeam_channel::Sender;
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use padisah_hw::{Button, Rgb};

#[path = "studio.rs"]
mod studio;
#[path = "mixer_view.rs"]
mod mixer_view;
#[path = "fx_poster.rs"]
mod fx_poster;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Pads,
    Studio,
    Midi,
    Keys,
    Theme,
    Settings,
}

pub struct PadisahApp {
    started: Instant,
    shared: SharedRef,
    tx: Sender<Command>,
    tab: Tab,
    search: String,
    gui_pad_down: Option<usize>,
    pad_rects: [Rect; PADS],
    out_devices: Vec<String>,
    in_devices: Vec<String>,
    midi_outs: Vec<String>,
    midi_ins: Vec<String>,
    devices_refreshed: Option<Instant>,
    applied_accent: Option<Rgb>,
    notice: Option<(String, Instant)>,
    store: crate::store::Store,
    store_search: String,
    share: crate::kit::KitManifest,
    share_open: bool,
    share_banner: Option<PathBuf>,
    browse: bool,
    installed: Option<Vec<crate::kit::InstalledKit>>,
    banners: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// Last browser position the list was scrolled to (follows the wheel).
    followed: Option<(bool, usize)>,
    studio: studio::Studio,
    mixer_ui: mixer_view::MixerView,
    /// The Pads tab has room for the live column.
    live_column: bool,
    /// Pad copied with Copy / Ctrl+C.
    pad_clip: Option<config::PadSlot>,
    /// The group (and loop) before the last pad edit, for Ctrl+Z.
    pad_undo: Option<PadUndo>,
}

/// A pad being dragged in the pad grid.
#[derive(Clone, Copy)]
struct PadDrag(usize);

struct PadUndo {
    group: usize,
    pads: config::Group,
    song: Option<crate::song::Song>,
    what: &'static str,
}

/// Something done to the pads of the current group from the grid, its
/// menu or the keyboard.
#[derive(Clone, Copy)]
enum PadOp {
    Copy(usize),
    Cut(usize),
    Paste(usize),
    Duplicate(usize),
    Clear(usize),
    /// Drag: the two pads trade places (their loop notes follow).
    Swap(usize, usize),
    /// Ctrl + drag.
    CopyTo(usize, usize),
    /// Pad to the same place in another group.
    ToGroup(usize, usize),
    Undo,
}

fn c32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

/// Make a dim LED colour readable on screen.
fn led_display(c: Rgb, bg: Color32) -> Color32 {
    let v = c.max_component() as f32 / 255.0;
    if v < 0.02 {
        return bg;
    }
    let full = c.scale(1.0 / v.max(0.01));
    let t = 0.25 + 0.75 * v.sqrt();
    let bg = Rgb(bg.r(), bg.g(), bg.b());
    c32(bg.mix(full, t))
}

use crate::brand::{self, BG, PANEL, RAISED as PAD_BG};

impl PadisahApp {
    pub fn new(ctx: &egui::Context, shared: SharedRef, tx: Sender<Command>) -> Self {
        brand::install_fonts(ctx);
        Self {
            started: Instant::now(),
            shared,
            tx,
            // PADISAH_TAB=kits opens a tab directly (handy for development)
            tab: match std::env::var("PADISAH_TAB").as_deref() {
                Ok("theme") => Tab::Theme,
                Ok("studio") | Ok("mixer") => Tab::Studio,
                _ => Tab::Pads,
            },
            search: String::new(),
            gui_pad_down: None,
            pad_rects: [Rect::NOTHING; PADS],
            out_devices: Vec::new(),
            in_devices: Vec::new(),
            midi_outs: Vec::new(),
            midi_ins: Vec::new(),
            devices_refreshed: None,
            applied_accent: None,
            notice: None,
            store: Default::default(),
            store_search: String::new(),
            share: crate::kit::KitManifest {
                license: "CC0-1.0".into(),
                ..Default::default()
            },
            share_open: false,
            share_banner: None,
            browse: std::env::var("PADISAH_TAB").as_deref() == Ok("kits"),
            installed: None,
            banners: Default::default(),
            followed: None,
            studio: Default::default(),
            mixer_ui: mixer_view::MixerView::new(std::env::var("PADISAH_TAB").as_deref() == Ok("mixer")),
            live_column: false,
            pad_clip: None,
            pad_undo: None,
        }
    }

    fn pad_op(&mut self, ctx: &egui::Context, session: &mut config::Session, op: PadOp) {
        let g = session.current_group;
        let name = |s: &config::PadSlot| s.display_name();
        let snapshot = |session: &config::Session, what, song: bool| PadUndo {
            group: g,
            pads: session.groups[g].clone(),
            song: song.then(|| session.song.clone()),
            what,
        };
        match op {
            PadOp::Copy(pad) => {
                let slot = session.groups[g].pads[pad].clone();
                if slot.sample.is_none() {
                    return;
                }
                if let Some(path) = &slot.sample {
                    ctx.copy_text(path.display().to_string());
                }
                self.notify(format!("Copied pad {} · {}", pad + 1, name(&slot)));
                self.pad_clip = Some(slot);
            }
            PadOp::Cut(pad) => {
                self.pad_op(ctx, session, PadOp::Copy(pad));
                if session.groups[g].pads[pad].sample.is_some() {
                    self.pad_undo = Some(snapshot(session, "cut", false));
                    session.groups[g].pads[pad] = config::PadSlot::default();
                }
            }
            PadOp::Paste(pad) => {
                let Some(clip) = self.pad_clip.clone() else {
                    self.notify("Nothing copied yet: right-click a pad → Copy");
                    return;
                };
                self.pad_undo = Some(snapshot(session, "paste", false));
                self.notify(format!("Pasted {} onto pad {}", name(&clip), pad + 1));
                session.groups[g].pads[pad] = clip;
            }
            PadOp::Duplicate(pad) => {
                let pads = &session.groups[g].pads;
                if pads[pad].sample.is_none() {
                    return;
                }
                match (1..PADS).map(|i| (pad + i) % PADS).find(|p| pads[*p].sample.is_none()) {
                    Some(to) => {
                        self.pad_undo = Some(snapshot(session, "duplicate", false));
                        session.groups[g].pads[to] = session.groups[g].pads[pad].clone();
                        self.notify(format!("Pad {} duplicated to pad {}", pad + 1, to + 1));
                    }
                    None => self.notify("No empty pad left in this group"),
                }
            }
            PadOp::Clear(pad) => {
                if session.groups[g].pads[pad] != config::PadSlot::default() {
                    self.pad_undo = Some(snapshot(session, "clear", false));
                    session.groups[g].pads[pad] = config::PadSlot::default();
                }
            }
            PadOp::Swap(a, b) => {
                if a == b {
                    return;
                }
                self.pad_undo = Some(snapshot(session, "move", true));
                session.groups[g].pads.swap(a, b);
                // the loop keeps playing the same sounds
                for ch in &mut session.song.channels {
                    for n in &mut ch.notes {
                        if n.pitch.is_none() && n.group as usize == g {
                            if n.pad as usize == a {
                                n.pad = b as u8;
                            } else if n.pad as usize == b {
                                n.pad = a as u8;
                            }
                        }
                    }
                }
                self.shared.lock().status.selected_pad = b;
            }
            PadOp::CopyTo(from, to) => {
                if from == to {
                    return;
                }
                self.pad_undo = Some(snapshot(session, "copy", false));
                session.groups[g].pads[to] = session.groups[g].pads[from].clone();
                self.notify(format!("Pad {} copied to pad {}", from + 1, to + 1));
            }
            PadOp::ToGroup(pad, to) => {
                if to == g {
                    return;
                }
                self.pad_undo = Some(PadUndo {
                    group: to,
                    pads: session.groups[to].clone(),
                    song: None,
                    what: "copy to group",
                });
                session.groups[to].pads[pad] = session.groups[g].pads[pad].clone();
                self.notify(format!("Pad {} copied to group {}", pad + 1, group_letter(to)));
            }
            PadOp::Undo => match self.pad_undo.take() {
                Some(u) => {
                    session.groups[u.group] = u.pads;
                    if let Some(song) = u.song {
                        session.song = song;
                    }
                    self.notify(format!("Undid {}", u.what));
                }
                None => self.notify("Nothing to undo"),
            },
        }
    }

    /// FL-style shortcuts for the selected pad.
    fn pad_keys(&mut self, ctx: &egui::Context, session: &mut config::Session, pad: usize) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut ops = Vec::new();
        ctx.input_mut(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Copy => ops.push(PadOp::Copy(pad)),
                    egui::Event::Cut => ops.push(PadOp::Cut(pad)),
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) => ops.push(PadOp::Paste(pad)),
                    _ => {}
                }
            }
            use egui::{Key, Modifiers};
            if i.consume_key(Modifiers::COMMAND, Key::V) {
                ops.push(PadOp::Paste(pad));
            }
            if i.consume_key(Modifiers::COMMAND, Key::D) {
                ops.push(PadOp::Duplicate(pad));
            }
            if i.consume_key(Modifiers::COMMAND, Key::Z) {
                ops.push(PadOp::Undo);
            }
            if i.consume_key(Modifiers::NONE, Key::Delete) {
                ops.push(PadOp::Clear(pad));
            }
        });
        for op in ops {
            self.pad_op(ctx, session, op);
        }
    }

    fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }

    fn notify(&mut self, s: impl Into<String>) {
        self.notice = Some((s.into(), Instant::now()));
    }

    fn refresh_devices(&mut self) {
        self.out_devices = audio::output_device_names();
        self.in_devices = audio::input_device_names();
        self.midi_outs = midi::output_port_names();
        self.midi_ins = midi::input_port_names();
        self.devices_refreshed = Some(Instant::now());
    }

    fn apply_style(&mut self, ctx: &egui::Context, accent: Rgb) {
        if self.applied_accent == Some(accent) {
            return;
        }
        self.applied_accent = Some(accent);
        let a = c32(accent);
        let mut v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.faint_bg_color = PAD_BG;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(214, 214, 222));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, brand::INK);
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        v.selection.bg_fill = a;
        v.selection.stroke = Stroke::new(1.0, Color32::BLACK);
        v.hyperlink_color = a;
        v.window_stroke = Stroke::new(1.0, brand::LINE);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, brand::LINE);
        v.widgets.inactive.weak_bg_fill = PAD_BG;
        v.widgets.inactive.bg_fill = PAD_BG;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(36, 36, 43);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, a);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(48, 48, 56);
        v.widgets.active.bg_fill = Color32::from_rgb(48, 48, 56);
        v.widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(2);
        v.widgets.noninteractive.corner_radius = r;
        v.widgets.inactive.corner_radius = r;
        v.widgets.hovered.corner_radius = r;
        v.widgets.active.corner_radius = r;
        v.widgets.open.corner_radius = r;
        v.window_corner_radius = CornerRadius::same(4);
        v.menu_corner_radius = CornerRadius::same(4);
        ctx.set_visuals(v);
    }
}

impl eframe::App for PadisahApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // demos and screenshots: start the loops once the app is up
        {
            use std::sync::atomic::{AtomicBool, Ordering};
            static STARTED: AtomicBool = AtomicBool::new(false);
            let after = std::env::var("PADISAH_AUTOPLAY").ok().and_then(|v| v.parse::<f64>().ok());
            if after.is_some_and(|t| ui.input(|i| i.time) > t)
                && !STARTED.swap(true, Ordering::Relaxed)
            {
                self.send(Command::LoopPlay(true));
            }
        }
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_millis(33));
        if self.devices_refreshed.is_none() {
            self.refresh_devices();
        }
        // F9: the mixer, like FL Studio
        if ctx.input(|i| i.key_pressed(egui::Key::F9)) {
            if self.tab == Tab::Studio && self.mixer_ui.open {
                self.mixer_ui.open = false;
            } else {
                self.tab = Tab::Studio;
                self.mixer_ui.open = true;
            }
        }

        // snapshot shared state; write back only what the UI changed
        let (settings0, session0, theme0, status, library) = {
            let sh = self.shared.lock();
            (
                sh.settings.clone(),
                sh.session.clone(),
                sh.theme.clone(),
                sh.status.clone(),
                sh.library.clone(),
            )
        };
        let mut settings = settings0.clone();
        let mut session = session0.clone();
        let mut theme = theme0.clone();
        self.apply_style(&ctx, theme.accent());
        let accent = c32(theme.accent());

        // files dropped from the OS file manager: onto a pad, else selected pad
        let (dropped, drop_pos): (Vec<PathBuf>, Option<Pos2>) = ctx.input(|i| {
            (
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect(),
                i.pointer.latest_pos(),
            )
        });
        if !dropped.is_empty() {
            let target = drop_pos
                .and_then(|p| self.pad_rects.iter().position(|r| r.contains(p)))
                .unwrap_or(status.selected_pad);
            for (i, path) in dropped
                .into_iter()
                .filter(|p| audio::is_audio_file(p))
                .enumerate()
            {
                let pad = (target + i).min(PADS - 1);
                self.send(Command::Assign { pad, path });
            }
        }

        // the controller's wheel browses the list shown on the left
        if status.browse_kits != self.browse {
            self.shared.lock().status.browse_kits = self.browse;
        }
        let follow = status.browsing.then_some((
            self.browse,
            if self.browse {
                status.kit_index
            } else {
                status.browse_index
            },
        ));
        let scroll_to = if follow.is_some() && follow != self.followed {
            follow
        } else {
            None
        };
        self.followed = follow;

        // ---------------- top bar ----------------
        egui::Panel::top("top").exact_size(54.0).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(6.0);
                let unit = 4.0;
                let (_, cols) = brand::wordmark();
                let (r, _) = ui.allocate_exact_size(
                    Vec2::new(34.0 + cols as f32 * unit, 30.0),
                    Sense::hover(),
                );
                brand::draw_cube(
                    ui.painter(),
                    Pos2::new(r.left() + 13.0, r.center().y),
                    14.0,
                    accent,
                    1.0,
                );
                brand::draw_wordmark(
                    ui.painter(),
                    Pos2::new(r.left() + 34.0, r.center().y - unit * 2.5),
                    unit,
                    brand::INK,
                    1.0,
                );
                ui.add_space(18.0);
                for m in Mode::ALL {
                    let sel = settings.mode == m;
                    let text = egui::RichText::new(m.label()).font(brand::display_font(12.0));
                    let b = egui::Button::new(if sel {
                        text.color(Color32::BLACK)
                    } else {
                        text
                    })
                    .fill(if sel { accent } else { PAD_BG })
                    .min_size(Vec2::new(96.0, 30.0))
                    .corner_radius(CornerRadius::same(2));
                    if ui.add(b).clicked() && !sel {
                        self.send(Command::SetMode(m));
                    }
                }
                if settings.mode == Mode::Sampler {
                    ui.add_space(14.0);
                    self.transport(ui, &mut settings, &session, &status, accent);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(8.0);
                    meter(ui, status.output_level, accent);
                    ui.add_space(10.0);
                    match &status.device {
                        Some(d) => {
                            ui.label(egui::RichText::new(d).strong());
                            ui.label(
                                egui::RichText::new("●").color(Color32::from_rgb(60, 220, 120)),
                            );
                        }
                        None => {
                            let unsupported: Vec<String> =
                                status.unsupported.iter().map(|d| d.name.clone()).collect();
                            if unsupported.is_empty() {
                                ui.label("No controller connected");
                            } else {
                                ui.label(format!("{} (not supported yet)", unsupported.join(", ")));
                            }
                            ui.label(egui::RichText::new("●").color(Color32::GRAY));
                        }
                    }
                });
            });
        });

        // ---------------- library ----------------
        egui::Panel::left("library").default_size(330.0).resizable(true).show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (browse, name) in [(false, "SAMPLES"), (true, "BROWSE")] {
                    let sel = self.browse == browse;
                    let text = egui::RichText::new(name).font(brand::display_font(12.0));
                    let b = egui::Button::new(if sel { text.color(Color32::BLACK) } else { text })
                        .fill(if sel { accent } else { PAD_BG })
                        .min_size(Vec2::new(ui.available_width() / if browse { 1.0 } else { 2.0 } - 4.0, 28.0));
                    if ui.add(b).clicked() {
                        self.browse = browse;
                    }
                }
            });
            ui.add_space(4.0);
            if self.browse {
                self.browse_panel(ui, &mut session, &settings, &theme, status.browsing.then_some(status.kit_index), scroll_to);
                return;
            }
            ui.horizontal(|ui| {
                ui.heading("Library");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⟳").on_hover_text("Rescan folders").clicked() {
                        self.send(Command::RescanLibrary);
                    }
                    if ui.button("+ Folder").on_hover_text("Add a sample folder").clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                        && !settings.library_dirs.contains(&dir)
                    {
                        settings.library_dirs.push(dir);
                        self.send(Command::RescanLibrary);
                    }
                });
            });
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("🔍 search samples").desired_width(f32::INFINITY));
            ui.label(
                egui::RichText::new("Click to preview · drag onto a pad to assign")
                    .small()
                    .color(Color32::GRAY),
            );
            ui.separator();
            let q = self.search.to_lowercase();
            let items: Vec<usize> = library
                .iter()
                .enumerate()
                .filter(|(_, e)| q.is_empty() || e.name.to_lowercase().contains(&q) || e.folder.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect();
            if library.is_empty() {
                ui.label("No samples yet.");
                ui.label(
                    egui::RichText::new(format!(
                        "Add a folder, drop audio files on a pad, or record with the Sampling button.\nLibrary: {}",
                        settings.primary_library().display()
                    ))
                    .small(),
                );
            }
            let row_h = 22.0;
let mut area = egui::ScrollArea::vertical().auto_shrink(false).max_height(ui.available_height() - 90.0);
            if let Some((false, idx)) = scroll_to
                && let Some(row) = items.iter().position(|i| *i == idx)
            {
                area = area.vertical_scroll_offset((row as f32 * row_h - 160.0).max(0.0));
            }
            area.show_rows(
                ui,
                row_h,
                items.len(),
                |ui, range| {
                    for &i in &items[range] {
                        let e = &library[i];
                        let id = ui.scope_id().with(("lib", i));
                        let browsing_here = status.browsing && status.browse_index == i;
                        let resp = ui
                            .dnd_drag_source(id, e.path.clone(), |ui| {
                                let label: egui::WidgetText = if e.folder.is_empty() {
                                    egui::RichText::new(&e.name).into()
                                } else {
                                    egui::RichText::new(format!("{}  ", e.name)).append_small_gray(&e.folder).into()
                                };
                                ui.add(egui::Button::selectable(browsing_here, label).truncate())
                            })
                            .inner;
                        if resp.clicked() {
                            self.send(Command::Preview(e.path.clone()));
                        }
                    }
                },
            );
            ui.separator();
            ui.label(egui::RichText::new("Folders").small().strong());
            let mut remove = None;
            for (i, d) in settings.library_dirs.iter().enumerate() {
                ui.horizontal(|ui| {
                    if i > 0 && ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                    ui.label(egui::RichText::new(d.display().to_string()).small());
                });
            }
            if let Some(i) = remove {
                settings.library_dirs.remove(i);
                self.send(Command::RescanLibrary);
            }
        });

        // ---------------- main area ----------------
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (t, name) in [
                    (Tab::Pads, "Pads"),
                    (Tab::Studio, "Studio"),
                    (Tab::Midi, "MIDI"),
                    (Tab::Keys, "Keys"),
                    (Tab::Theme, "Theme"),
                    (Tab::Settings, "Settings"),
                ] {
                    ui.selectable_value(&mut self.tab, t, egui::RichText::new(name).size(15.0));
                }
                if let Some((n, at)) = &self.notice
                    && at.elapsed() < Duration::from_secs(4)
                {
                    ui.label(egui::RichText::new(n).color(accent));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| match self.tab {
                    Tab::Pads => {
                        // wide windows get a column for playing live
                        let main_w = 1030.0;
                        self.live_column = ui.available_width() > main_w + 330.0;
                        if !self.live_column {
                            self.pads_tab(ui, &mut session, &mut settings, &theme, &status);
                        } else {
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(main_w);
                                    self.pads_tab(ui, &mut session, &mut settings, &theme, &status);
                                });
                                ui.add_space(14.0);
                                ui.vertical(|ui| {
                                    let w = (ui.available_width() - 12.0).min(620.0);
                                    self.loops_card(ui, &mut session, &theme, &status, w, false);
                                    ui.add_space(10.0);
                                    card(ui, "CONTROLLER", w, |ui| guide(ui, accent));
                                });
                            });
                        }
                    }
                    Tab::Studio => self.studio_tab(ui, &mut session, &settings, &theme, &status),
                    Tab::Midi => self.midi_tab(ui, &mut settings),
                    Tab::Keys => self.keys_tab(ui, &mut settings),
                    Tab::Theme => self.theme_tab(ui, &mut theme, &mut settings),
                    Tab::Settings => self.settings_tab(ui, &mut settings, &status),
                });
        });

        self.share_window(&ctx, &session, &settings, &theme);

        // ---------------- write back ----------------
        if settings != settings0 || session != session0 || theme != theme0 {
            let mut sh = self.shared.lock();
            if settings != settings0 {
                let mode = sh.settings.mode; // the engine owns the mode
                sh.settings = settings.clone();
                sh.settings.mode = mode;
            }
            if session != session0 {
                // only the parts the app changed: the engine writes the song
                // too (while recording) and must not be overwritten
                if session.groups != session0.groups {
                    sh.session.groups = session.groups;
                }
                if session.current_group != session0.current_group {
                    sh.session.current_group = session.current_group;
                }
                if session.mixer != session0.mixer {
                    sh.session.mixer = session.mixer.clone();
                }
                if session.song != session0.song {
                    let live = &mut sh.session.song;
                    live.bars = session.song.bars;
                    for (i, c) in session.song.channels.into_iter().enumerate() {
                        if session0.song.channels.get(i) != Some(&c)
                            && let Some(slot) = live.channels.get_mut(i)
                        {
                            *slot = c;
                        }
                    }
                }
            }
            if theme != theme0 {
                sh.theme = theme;
            }
            drop(sh);
            if settings.audio.master != settings0.audio.master
                || settings.sampler.metronome != settings0.sampler.metronome
                || settings.sampler.bpm != settings0.sampler.bpm
            {
                self.send(Command::SettingsChanged {
                    audio: false,
                    midi: false,
                });
            }
        }

        // opening animation on top of everything
        let t = self.started.elapsed().as_secs_f32();
        if t < brand::SPLASH_SECS {
            ctx.request_repaint();
            let rect = ui.max_rect();
            brand::draw_splash(&ui.painter().clone().with_clip_rect(rect), rect, accent, t);
        }
    }

    fn on_exit(&mut self) {
        self.send(Command::Quit);
    }
}

trait RichTextExt {
    fn append_small_gray(self, s: &str) -> egui::text::LayoutJob;
}

impl RichTextExt for egui::RichText {
    fn append_small_gray(self, s: &str) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        let style = egui::Style::default();
        self.append_to(
            &mut job,
            &style,
            egui::FontSelection::Default,
            egui::Align::Center,
        );
        egui::RichText::new(s)
            .small()
            .color(Color32::GRAY)
            .append_to(
                &mut job,
                &style,
                egui::FontSelection::Default,
                egui::Align::Center,
            );
        job
    }
}

impl PadisahApp {
    /// Play, record, tempo and loop position: always in the top bar.
    fn transport(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut config::Settings,
        session: &config::Session,
        status: &crate::engine::Status,
        accent: Color32,
    ) {
        let red = Color32::from_rgb(255, 70, 80);
        let square = |ui: &mut egui::Ui, text: &str, on: bool, color: Color32, tip: &str| {
            ui.add(
                egui::Button::new(egui::RichText::new(text).size(15.0).color(if on {
                    Color32::BLACK
                } else {
                    color
                }))
                .fill(if on { color } else { PAD_BG })
                .min_size(Vec2::new(34.0, 30.0))
                .corner_radius(CornerRadius::same(2)),
            )
            .on_hover_text(tip)
            .clicked()
        };
        ui.spacing_mut().item_spacing.x = 4.0;
        if square(
            ui,
            if status.loop_run { "■" } else { "▶" },
            status.loop_run,
            accent,
            "Play the loops from the top, or stop them (Play on the controller)",
        ) {
            if status.loop_run {
                // stop means stop: the loops and whatever is still ringing
                self.send(Command::StopAll);
            } else {
                self.send(Command::LoopPlay(true));
            }
        }
        if square(
            ui,
            "●",
            status.loop_rec,
            red,
            "Record what you play into the selected loop (Rec on the controller)",
        ) {
            self.send(Command::LoopRec(!status.loop_rec));
        }
        if square(
            ui,
            "⏮",
            false,
            brand::INK,
            "Jump back to beat one (Restart)",
        ) {
            self.send(Command::LoopRestart);
        }
        // where the loop is: one box per bar
        let bars = session.song.bars.max(1);
        let bw = (72.0 / bars as f32).max(3.0);
        let (r, _) =
            ui.allocate_exact_size(Vec2::new(bw * bars as f32 + 2.0, 30.0), Sense::hover());
        for b in 0..bars {
            let x = r.left() + b as f32 * bw;
            let cell = Rect::from_min_size(Pos2::new(x, r.top() + 9.0), Vec2::new(bw - 2.0, 12.0));
            ui.painter().rect_filled(cell, 1.0, PAD_BG);
            if status.loop_run {
                let fill = (status.loop_pos * bars as f32 - b as f32).clamp(0.0, 1.0);
                let mut done = cell;
                done.set_width(cell.width() * fill);
                ui.painter()
                    .rect_filled(done, 1.0, if status.loop_rec { red } else { accent });
            }
        }
        ui.label(
            egui::RichText::new(format!("LOOP {}", status.loop_target + 1))
                .font(brand::display_font(10.5))
                .color(brand::MUTED),
        );
        ui.add_space(6.0);
        ui.add(
            egui::DragValue::new(&mut settings.sampler.bpm)
                .range(20.0..=300.0)
                .speed(0.25)
                .fixed_decimals(0)
                .suffix(" BPM"),
        )
        .on_hover_text("Tempo: drag, or double-click to type");
        toggle_chip(ui, &mut settings.sampler.metronome, "CLICK", accent)
            .on_hover_text("Metronome (Follow on the controller)");
        if let Some(s) = status.take {
            ui.label(
                egui::RichText::new(format!("● TAKE {:02}:{:02}", s as u32 / 60, s as u32 % 60))
                    .font(brand::display_font(10.5))
                    .color(red),
            );
        }
    }
}

fn meter(ui: &mut egui::Ui, level: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(90.0, 10.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(1), PAD_BG);
    let w = r.width() * level.sqrt().clamp(0.0, 1.0);
    let fill = if level > 0.98 {
        Color32::from_rgb(255, 60, 60)
    } else {
        color
    };
    p.rect_filled(
        Rect::from_min_size(r.min, Vec2::new(w, r.height())),
        CornerRadius::same(1),
        fill,
    );
}

impl PadisahApp {
    // ------------------------------------------------------------------ Pads
    fn pads_tab(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        settings: &mut config::Settings,
        theme: &Theme,
        status: &crate::engine::Status,
    ) {
        let accent = c32(theme.accent());
        let full = ui.available_width();
        let left_w = 440.0f32.min(full * 0.5);
        let right_w = (full - left_w - 14.0).clamp(300.0, 560.0);
        let sm = settings.sampler.clone();
        let in_sampler = settings.mode == Mode::Sampler;

        // ── row 1: controller display · transport
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(left_w);
                screen_mirror(ui, status, left_w);
            });
            ui.add_space(14.0);
            card(ui, "TIMING · SAMPLING", right_w, |ui| {
                ui.horizontal(|ui| {
                    toggle_chip(ui, &mut settings.sampler.step, "STEP", accent)
                        .on_hover_text("Pad hits snap to the tempo grid (Step button; Shift + Step changes the grid)");
                    for (d, l) in config::STEP_DIVS {
                        let sel = (settings.sampler.step_div - d).abs() < 1e-3;
                        if chip(ui, l, sel, if settings.sampler.step { accent } else { brand::MUTED }).clicked() {
                            settings.sampler.step_div = d;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let rec_text = if status.recording.is_some() {
                        "■ STOP RECORDING"
                    } else if status.armed {
                        "CANCEL SAMPLING"
                    } else {
                        "● SAMPLE"
                    };
                    let b = egui::Button::new(egui::RichText::new(rec_text).font(brand::display_font(11.0)))
                        .fill(if status.armed { Color32::from_rgb(180, 30, 40) } else { PAD_BG });
                    if ui.add(b).on_hover_text("Arm sampling, then hit a pad to record into it").clicked() {
                        self.send(Command::ToggleArm);
                    }
                    if status.armed {
                        meter(ui, status.input_level, Color32::from_rgb(255, 70, 70));
                        ui.label(match status.recording {
                            Some((pad, secs)) => format!("pad {} · {secs:.1}s", pad + 1),
                            None => "hit a pad…".into(),
                        });
                    }
                });
            });
        });
        ui.add_space(12.0);

        // ── row 2: touch strip · pads
        ui.horizontal_top(|ui| {
            card(ui, "TOUCH STRIP", left_w, |ui| {
                let mut touch = sm.touch;
                segmented(ui, &mut touch, &config::TouchMode::ALL.map(|t| (t, t.label())), accent);
                if touch != sm.touch {
                    self.send(Command::SetTouch(touch));
                }
                ui.add_space(6.0);
                match sm.touch {
                    config::TouchMode::Pitch => {
                        ui.horizontal(|ui| {
                            ui.label("Range");
                            for r in [2.0, 7.0, 12.0] {
                                if chip(ui, &format!("±{r:.0}"), sm.bend_range == r, accent).clicked() {
                                    settings.sampler.bend_range = r;
                                }
                            }
                        });
                        hint(ui, "Bends the pitch and springs back. Hold Shift for ±12.");
                    }
                    config::TouchMode::Mod => {
                        ui.horizontal(|ui| {
                            let pink = c32(Rgb::from_hex("#ff2bd6").unwrap());
                            toggle_chip(ui, &mut settings.sampler.roll_snap, "SNAP", pink)
                                .on_hover_text("On: loop lengths snap to 1/4 … 1/64. Off: the length follows the strip smoothly. Shift + Mod on the controller.");
                            for (_, l) in crate::fx::BuildRoll::DIVS {
                                ui.label(egui::RichText::new(l).font(brand::display_font(10.5)).color(if settings.sampler.roll_snap { pink } else { brand::MUTED }));
                            }
                        });
                        hint(ui, "DJ build-up: touch to loop what is playing, slide right to speed it up. Let go to drop back in.");
                    }
                    config::TouchMode::Perform => {
                        ui.horizontal_wrapped(|ui| {
                            for f in crate::fx::Fx::ALL {
                                let col = c32(Rgb::from_hex(f.color()).unwrap());
                                if chip(ui, f.label(), sm.fx == f, col).clicked() && sm.fx != f {
                                    self.send(Command::SetFx(f));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            let col = c32(Rgb::from_hex(sm.fx.color()).unwrap());
                            let mut on = status.fx_on;
                            let label = if on { "FX ON" } else { "FX OFF" };
                            if toggle_chip(ui, &mut on, label, col).changed() {
                                self.send(Command::ToggleFx);
                            }
                            hint(ui, "Touch the strip to set it; it stays until you press Perform.");
                        });
                    }
                    config::TouchMode::Notes => {
                        hint(ui, "Slides the notes you hold. With no pad held, the strip plays the scale from the key's root (Shift: fretless).");
                    }
                }
            });
            ui.add_space(14.0);
            card(ui, "PADS", right_w, |ui| {
                let mut pm = sm.pad_mode;
                let labels = [(config::PadMode::Pads, "SAMPLES"), (config::PadMode::Keyboard, "KEYBOARD"), (config::PadMode::Chords, "CHORDS")];
                segmented(ui, &mut pm, &labels, accent);
                if pm != sm.pad_mode {
                    self.send(Command::SetPadMode(pm));
                }
                ui.add_space(6.0);
                if sm.pad_mode == config::PadMode::Pads {
                    hint(ui, "Pads play the samples of the current group. Keyboard and Chords play the instrument.");
                }
                // instrument: also used by the Notes strip, so always shown
                ui.horizontal_wrapped(|ui| {
                    for i in crate::synth::Instrument::ALL {
                        let col = c32(Rgb::from_hex(i.color()).unwrap());
                        if chip(ui, i.label(), sm.instrument == i, col).clicked() && sm.instrument != i {
                            self.send(Command::SetInstrument(i));
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("key")
                        .width(56.0)
                        .selected_text(crate::synth::KEYS[sm.root.rem_euclid(12) as usize])
                        .show_ui(ui, |ui| {
                            for (i, k) in crate::synth::KEYS.iter().enumerate() {
                                ui.selectable_value(&mut settings.sampler.root, i as i32, *k);
                            }
                        });
                    egui::ComboBox::from_id_salt("scale")
                        .width(150.0)
                        .selected_text(sm.scale.label())
                        .show_ui(ui, |ui| {
                            for sc in crate::synth::Scale::ALL {
                                ui.selectable_value(&mut settings.sampler.scale, sc, sc.label());
                            }
                        });
                    ui.add_space(6.0);
                    if ui.small_button("◀").clicked() {
                        settings.sampler.notes_base = (sm.notes_base - 12).max(12);
                    }
                    ui.label(egui::RichText::new(format!("OCT {}", sm.notes_base / 12 - 1)).font(brand::display_font(11.0)));
                    if ui.small_button("▶").clicked() {
                        settings.sampler.notes_base = (sm.notes_base + 12).min(96);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Finger vibrato");
                    ui.add(egui::Slider::new(&mut settings.sampler.finger_vibrato, 0.0..=2.0).custom_formatter(|v, _| {
                        if v == 0.0 { "off".into() } else { format!("{:.0}%", v * 100.0) }
                    }))
                    .on_hover_text("Rock your finger on a held pad: the pressure wobble moves the volume, not the pitch (Keyboard and Chords)");
                });
            });
        });
        ui.add_space(12.0);

        // ── row 3: groups and kits
        let mut group_drop = None;
        ui.horizontal(|ui| {
            ui.set_max_width(left_w + 14.0 + right_w);
            ui.label(
                egui::RichText::new("GROUP")
                    .font(brand::display_font(10.5))
                    .color(brand::MUTED),
            );
            for g in 0..GROUPS {
                let col = c32(theme.group_color(g));
                let sel = session.current_group == g;
                let loaded = session.groups[g]
                    .pads
                    .iter()
                    .filter(|p| p.sample.is_some())
                    .count();
                let b = egui::Button::new(
                    egui::RichText::new(group_letter(g).to_string())
                        .font(brand::display_font(12.0))
                        .color(if sel { Color32::BLACK } else { col }),
                )
                .fill(if sel { col } else { PAD_BG })
                .min_size(Vec2::new(30.0, 26.0));
                let resp = ui
                    .add(b)
                    .on_hover_text(format!("{} · {loaded} pads", session.groups[g].name));
                if resp.clicked() {
                    session.current_group = g;
                }
                if let Some(d) = resp.dnd_release_payload::<PadDrag>() {
                    group_drop = Some((d.0, g));
                }
                if resp.dnd_hover_payload::<PadDrag>().is_some() {
                    ui.painter().rect_stroke(resp.rect, CornerRadius::same(2), Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Clear")
                    .on_hover_text("Clear this group")
                    .clicked()
                {
                    for p in &mut session.groups[session.current_group].pads {
                        *p = config::PadSlot::default();
                    }
                }
                if ui.small_button("Load kit…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Padisah kit", &["toml"])
                        .set_directory(settings.primary_library().join("Kits"))
                        .pick_file()
                {
                    match config::load_kit(&path) {
                        Ok(g) => {
                            session.groups[session.current_group] = g;
                            self.notify("Kit loaded");
                        }
                        Err(e) => self.notify(format!("Could not load kit: {e}")),
                    }
                }
                if ui.small_button("Save kit…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Padisah kit", &["toml"])
                        .set_directory(settings.primary_library().join("Kits"))
                        .set_file_name(format!(
                            "{}.toml",
                            session.groups[session.current_group].name
                        ))
                        .save_file()
                {
                    config::save_kit(&session.groups[session.current_group], &path);
                    self.notify(format!("Kit saved: {}", path.display()));
                }
            });
        });
        ui.add_space(8.0);
        if let Some((pad, g)) = group_drop {
            self.pad_op(ui.ctx(), session, PadOp::ToGroup(pad, g));
        }
        if in_sampler {
            self.pad_keys(&ui.ctx().clone(), session, status.selected_pad);
        }
        let mut ops: Vec<PadOp> = Vec::new();

        // pad grid, laid out like the hardware (pad 1 bottom-left)
        ui.horizontal_top(|ui| {
            let gap = 8.0;
            let size = ((left_w - gap * 3.0) / 4.0).floor();
            let (grid, _) =
                ui.allocate_exact_size(Vec2::splat(size * 4.0 + gap * 3.0), Sense::hover());
            let hover_payload = egui::DragAndDrop::has_payload_of_type::<PathBuf>(ui.ctx())
                || egui::DragAndDrop::has_payload_of_type::<PadDrag>(ui.ctx());
            let pads_mode = settings.mode == Mode::Sampler
                && settings.sampler.pad_mode == config::PadMode::Pads;
            for row in 0..4 {
                for col in 0..4 {
                    let pad = (3 - row) * 4 + col;
                    let r = Rect::from_min_size(
                        grid.min + Vec2::new(col as f32 * (size + gap), row as f32 * (size + gap)),
                        Vec2::splat(size),
                    );
                    self.pad_rects[pad] = r;
                    let resp =
                        ui.interact(r, ui.scope_id().with(("pad", pad)), Sense::click_and_drag());
                    let slot = &session.groups[session.current_group].pads[pad];
                    let led = status.pad_colors[pad];
                    let fill = led_display(led, PAD_BG);
                    let p = ui.painter();
                    p.rect_filled(r, CornerRadius::same(4), fill);
                    let selected = status.selected_pad == pad;
                    let drop_hover = hover_payload && resp.contains_pointer();
                    let stroke = if drop_hover {
                        Stroke::new(3.0, Color32::WHITE)
                    } else if selected {
                        Stroke::new(2.0, accent)
                    } else {
                        Stroke::new(1.0, brand::LINE)
                    };
                    p.rect_stroke(r, CornerRadius::same(4), stroke, StrokeKind::Inside);
                    let text_col = if led.max_component() > 150 {
                        Color32::BLACK
                    } else {
                        Color32::from_gray(230)
                    };
                    p.text(
                        r.min + Vec2::new(8.0, 6.0),
                        egui::Align2::LEFT_TOP,
                        format!("{}", pad + 1),
                        FontId::proportional(12.0),
                        text_col,
                    );
                    if settings.mode == Mode::Sampler
                        && settings.sampler.pad_mode != config::PadMode::Pads
                    {
                        let label = if settings.sampler.pad_mode == config::PadMode::Keyboard {
                            crate::synth::note_name(settings.sampler.scale.note(
                                settings.sampler.notes_base,
                                settings.sampler.root,
                                pad,
                            ))
                        } else {
                            crate::synth::chord(
                                settings.sampler.notes_base,
                                settings.sampler.root,
                                settings.sampler.scale,
                                pad,
                            )
                            .1
                        };
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            brand::display_font(16.0),
                            text_col,
                        );
                    } else if settings.mode == Mode::Sampler {
                        let name = slot.display_name();
                        let name = if name.chars().count() > 13 {
                            format!("{}…", name.chars().take(12).collect::<String>())
                        } else {
                            name
                        };
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            name,
                            FontId::proportional(13.0),
                            text_col,
                        );
                        let mut tags = Vec::new();
                        if slot.muted {
                            tags.push("M".to_string());
                        }
                        if slot.gate {
                            tags.push("G".to_string());
                        }
                        if slot.choke > 0 {
                            tags.push(format!("C{}", slot.choke));
                        }
                        if slot.tune != 0.0 {
                            tags.push(format!(
                                "{:+.0}st{}",
                                slot.tune,
                                if slot.stretch { " STR" } else { "" }
                            ));
                        }
                        p.text(
                            r.left_bottom() + Vec2::new(8.0, -6.0),
                            egui::Align2::LEFT_BOTTOM,
                            tags.join(" "),
                            FontId::proportional(11.0),
                            text_col,
                        );
                    } else if settings.mode == Mode::Keys {
                        let k = settings.keys.pads.get(pad).cloned().unwrap_or_default();
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            k.to_uppercase(),
                            FontId::proportional(16.0),
                            text_col,
                        );
                    } else {
                        let n = settings.midi.base_note as i32 + pad as i32 + status.octave * 12;
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("note {n}"),
                            FontId::proportional(13.0),
                            text_col,
                        );
                    }

                    if let Some(path) = resp.dnd_release_payload::<PathBuf>() {
                        self.send(Command::Assign {
                            pad,
                            path: (*path).clone(),
                        });
                    }
                    if pads_mode && slot.sample.is_some() {
                        resp.dnd_set_drag_payload(PadDrag(pad));
                    }
                    if let Some(from) = resp.dnd_release_payload::<PadDrag>()
                        && from.0 != pad
                    {
                        let copy = ui.input(|i| i.modifiers.command);
                        ops.push(if copy {
                            PadOp::CopyTo(from.0, pad)
                        } else {
                            PadOp::Swap(from.0, pad)
                        });
                    }
                    if resp.is_pointer_button_down_on() && self.gui_pad_down.is_none() {
                        self.gui_pad_down = Some(pad);
                        self.shared.lock().status.selected_pad = pad;
                        self.send(Command::TriggerPad {
                            pad,
                            velocity: 0.85,
                        });
                    }
                    resp.context_menu(|ui| {
                        if !pads_mode {
                            ui.label("Switch the pads to SAMPLES to edit them");
                            return;
                        }
                        self.shared.lock().status.selected_pad = pad;
                        let has = session.groups[session.current_group].pads[pad].sample.is_some();
                        let item = |ui: &mut egui::Ui, text: &str, keys: &str, enabled: bool| {
                            ui.add_enabled(enabled, egui::Button::new(text).shortcut_text(keys))
                                .clicked()
                        };
                        if item(ui, "Copy", "Ctrl+C", has) {
                            ops.push(PadOp::Copy(pad));
                        }
                        if item(ui, "Cut", "Ctrl+X", has) {
                            ops.push(PadOp::Cut(pad));
                        }
                        if item(ui, "Paste", "Ctrl+V", self.pad_clip.is_some()) {
                            ops.push(PadOp::Paste(pad));
                        }
                        if item(ui, "Duplicate to next empty pad", "Ctrl+D", has) {
                            ops.push(PadOp::Duplicate(pad));
                        }
                        ui.add_enabled_ui(has, |ui| {
                            ui.menu_button("Copy to group", |ui| {
                                for g in (0..GROUPS).filter(|g| *g != session.current_group) {
                                    let taken = session.groups[g].pads[pad].sample.is_some();
                                    let label = format!(
                                        "{}  {}{}",
                                        group_letter(g),
                                        session.groups[g].name,
                                        if taken { "  (replaces)" } else { "" }
                                    );
                                    if ui.button(label).clicked() {
                                        ops.push(PadOp::ToGroup(pad, g));
                                    }
                                }
                            });
                        });
                        if item(ui, "Clear", "Del", has) {
                            ops.push(PadOp::Clear(pad));
                        }
                        ui.separator();
                        let cg = session.current_group;
                        let names: Vec<String> =
                            (0..crate::mixer::TRACKS).map(|i| session.mixer.track_name(i)).collect();
                        let follow = session.mixer.group_routes.get(cg).copied().unwrap_or(0) as usize;
                        let slot = &mut session.groups[cg].pads[pad];
                        ui.menu_button(
                            format!(
                                "Mixer track: {}",
                                slot.track.map(|t| names[t as usize].clone()).unwrap_or_else(|| format!("group ({})", names[follow]))
                            ),
                            |ui| {
                                if ui
                                    .radio(slot.track.is_none(), format!("Follow group {} ({})", group_letter(cg), names[follow]))
                                    .clicked()
                                {
                                    slot.track = None;
                                }
                                ui.separator();
                                for (i, n) in names.iter().enumerate() {
                                    if ui.radio(slot.track == Some(i as u8), n).clicked() {
                                        slot.track = Some(i as u8);
                                    }
                                }
                            },
                        );
                        ui.horizontal(|ui| {
                            ui.label("Pitch");
                            ui.selectable_value(&mut slot.stretch, false, "Resample")
                                .on_hover_text("Tune plays the sample faster or slower: higher is also shorter, like a turntable");
                            ui.selectable_value(&mut slot.stretch, true, "Stretch")
                                .on_hover_text("Tune changes only the pitch: the length and groove stay the same");
                        });
                        ui.menu_button(format!("Tune  {:+.1} st", slot.tune), |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for st in [-12.0, -7.0, -5.0, -2.0, -1.0, 0.0, 1.0, 2.0, 5.0, 7.0, 12.0] {
                                    if ui.selectable_label((slot.tune - st).abs() < 0.05, format!("{st:+}")).clicked() {
                                        slot.tune = st;
                                    }
                                }
                            });
                        });
                        ui.checkbox(&mut slot.muted, "Mute");
                        ui.checkbox(&mut slot.gate, "Gate (stop on release)");
                        ui.separator();
                        if ui.add_enabled(has, egui::Button::new("Edit in Studio")).clicked() {
                            self.tab = Tab::Studio;
                            ui.close();
                        }
                        if ui.button("Choose file…").clicked() {
                            if let Some(f) = rfd::FileDialog::new()
                                .add_filter("Audio", audio::AUDIO_EXTENSIONS)
                                .pick_file()
                            {
                                self.send(Command::Assign { pad, path: f });
                            }
                            ui.close();
                        }
                        if let Some(u) = &self.pad_undo
                            && item(ui, &format!("Undo {}", u.what), "Ctrl+Z", true)
                        {
                            ops.push(PadOp::Undo);
                        }
                    });
                }
            }
            if let Some(pad) = self.gui_pad_down
                && !ui.input(|i| i.pointer.any_down())
            {
                self.gui_pad_down = None;
                self.send(Command::ReleasePad { pad });
            }
            // the pad under the pointer while it is dragged
            if let Some(d) = egui::DragAndDrop::payload::<PadDrag>(ui.ctx())
                && let Some(pos) = ui.ctx().pointer_interact_pos()
            {
                let copy = ui.input(|i| i.modifiers.command);
                let slot = &session.groups[session.current_group].pads[d.0];
                let text = format!(
                    "{}  {}",
                    if copy { "COPY" } else { "MOVE" },
                    slot.display_name()
                );
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    ui.scope_id().with("pad-drag"),
                ));
                let font = brand::display_font(11.0);
                let galley = painter.layout_no_wrap(text, font, Color32::BLACK);
                let r = Rect::from_min_size(pos + Vec2::new(14.0, 10.0), galley.size() + Vec2::new(16.0, 10.0));
                painter.rect_filled(r, CornerRadius::same(3), c32(theme.group_color(session.current_group)));
                painter.galley(r.min + Vec2::new(8.0, 5.0), galley, Color32::BLACK);
            }
            for op in ops.drain(..) {
                self.pad_op(ui.ctx(), session, op);
            }

            ui.add_space(14.0);
            // pad editor
            let mut pad_ops: Vec<PadOp> = Vec::new();
            ui.vertical(|ui| {
                let pad = status.selected_pad;
                let g = session.current_group;
                if sm.pad_mode == config::PadMode::Pads || !in_sampler {
                    card(
                        ui,
                        &format!("PAD {} · GROUP {}", pad + 1, group_letter(g)),
                        right_w,
                        |ui| {
                            let slot = &mut session.groups[g].pads[pad];
                            ui.label(
                                egui::RichText::new(
                                    slot.sample
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_else(|| "empty · drag a sample here".into()),
                                )
                                .small()
                                .color(brand::MUTED),
                            );
                            ui.add_space(4.0);
                            egui::Grid::new("pad_edit")
                                .num_columns(2)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label("Volume");
                                    ui.add(
                                        egui::Slider::new(&mut slot.gain, 0.0..=2.0)
                                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                                    );
                                    ui.end_row();
                                    ui.label("Tune");
                                    ui.add(
                                        egui::Slider::new(&mut slot.tune, -24.0..=24.0)
                                            .step_by(0.1)
                                            .suffix(" st"),
                                    )
                                    .on_hover_text("Double-click to type. On the controller: hold Pitch and turn the wheel (Shift: fine)");
                                    ui.end_row();
                                    ui.label("Pitch mode");
                                    ui.horizontal(|ui| {
                                        let mut st = slot.stretch;
                                        segmented(ui, &mut st, &[(false, "RESAMPLE"), (true, "STRETCH")], accent);
                                        slot.stretch = st;
                                    })
                                    .response
                                    .on_hover_text("Resample: higher is also shorter, like speeding up a record. Stretch: only the pitch moves, the length stays. Controller: hold Pitch and press the wheel");
                                    ui.end_row();
                                    ui.label("Pan");
                                    ui.add(egui::Slider::new(&mut slot.pan, -1.0..=1.0));
                                    ui.end_row();
                                    ui.label("Choke");
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt("choke")
                                            .width(70.0)
                                            .selected_text(if slot.choke == 0 {
                                                "none".to_string()
                                            } else {
                                                slot.choke.to_string()
                                            })
                                            .show_ui(ui, |ui| {
                                                for c in 0..=8u8 {
                                                    ui.selectable_value(
                                                        &mut slot.choke,
                                                        c,
                                                        if c == 0 {
                                                            "none".to_string()
                                                        } else {
                                                            c.to_string()
                                                        },
                                                    );
                                                }
                                            });
                                        toggle_chip(ui, &mut slot.gate, "GATE", accent);
                                        toggle_chip(ui, &mut slot.muted, "MUTE", accent);
                                    });
                                    ui.end_row();
                                });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui.button("▶ Play").clicked() {
                                    self.send(Command::TriggerPad { pad, velocity: 0.9 });
                                }
                                if ui.button("Choose file…").clicked()
                                    && let Some(f) = rfd::FileDialog::new()
                                        .add_filter("Audio", audio::AUDIO_EXTENSIONS)
                                        .pick_file()
                                {
                                    self.send(Command::Assign { pad, path: f });
                                }
                                if ui.button("Clear").clicked() {
                                    pad_ops.push(PadOp::Clear(pad));
                                }
                            });
                            ui.horizontal(|ui| {
                                let has = slot.sample.is_some();
                                if ui.add_enabled(has, egui::Button::new("Copy")).on_hover_text("Ctrl+C").clicked() {
                                    pad_ops.push(PadOp::Copy(pad));
                                }
                                if ui.add_enabled(self.pad_clip.is_some(), egui::Button::new("Paste")).on_hover_text("Ctrl+V").clicked() {
                                    pad_ops.push(PadOp::Paste(pad));
                                }
                                if ui.add_enabled(has, egui::Button::new("Duplicate")).on_hover_text("To the next empty pad · Ctrl+D").clicked() {
                                    pad_ops.push(PadOp::Duplicate(pad));
                                }
                                if let Some(u) = &self.pad_undo
                                    && ui.button(format!("Undo {}", u.what)).on_hover_text("Ctrl+Z").clicked()
                                {
                                    pad_ops.push(PadOp::Undo);
                                }
                            });
                            hint(ui, "Drag a pad onto another to swap them, hold Ctrl to copy. Drop on a group letter to copy it there.");
                        },
                    );
                } else {
                    card(ui, &format!("PAD {}", pad + 1), right_w, |ui| {
                        let (big, small) = if sm.pad_mode == config::PadMode::Keyboard {
                            let n = sm.scale.note(sm.notes_base, sm.root, pad);
                            (
                                crate::synth::note_name(n),
                                format!(
                                    "{} · {} {}",
                                    sm.instrument.label(),
                                    crate::synth::KEYS[sm.root as usize],
                                    sm.scale.label()
                                ),
                            )
                        } else {
                            let (notes, name) =
                                crate::synth::chord(sm.notes_base, sm.root, sm.scale, pad);
                            (
                                name,
                                notes
                                    .iter()
                                    .map(|n| crate::synth::note_name(*n))
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                            )
                        };
                        ui.label(egui::RichText::new(big).font(brand::display_font(22.0)));
                        ui.label(egui::RichText::new(small).color(brand::MUTED));
                    });
                }
                ui.add_space(10.0);
                card(ui, "LIGHTS", right_w, |ui| {
                    self.lights_editor(ui, pad, session, settings, theme);
                });
                ui.add_space(10.0);
                if !self.live_column {
                    ui.collapsing("Controller guide", |ui| guide(ui, accent));
                }
            });
            for op in pad_ops {
                self.pad_op(ui.ctx(), session, op);
            }
        });
    }

    // ------------------------------------------------------------------ MIDI
    fn midi_tab(&mut self, ui: &mut egui::Ui, settings: &mut config::Settings) {
        ui.heading("MIDI controller mode");
        ui.label("Pads send notes, buttons send CCs, encoder and touch strip send CC / pitch bend. Your DAW can light the buttons and pads by sending MIDI back.");
        ui.add_space(8.0);
        let before = settings.midi.clone();
        let m = &mut settings.midi;
        egui::Grid::new("midi")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Port name");
                ui.text_edit_singleline(&mut m.port_name);
                ui.end_row();
                ui.label("Output port");
                port_combo(
                    ui,
                    "midi_out",
                    &mut m.output_port,
                    &self.midi_outs,
                    if cfg!(unix) {
                        "virtual port (recommended)"
                    } else {
                        "choose a port (loopMIDI)"
                    },
                );
                ui.end_row();
                ui.label("Feedback input");
                port_combo(
                    ui,
                    "midi_in",
                    &mut m.input_port,
                    &self.midi_ins,
                    if cfg!(unix) { "virtual port" } else { "none" },
                );
                ui.end_row();
                ui.label("Pad channel");
                ui.add(egui::DragValue::new(&mut m.pad_channel).range(1..=16));
                ui.end_row();
                ui.label("Button / encoder channel");
                ui.add(egui::DragValue::new(&mut m.control_channel).range(1..=16));
                ui.end_row();
                ui.label("Pad 1 note");
                ui.add(egui::DragValue::new(&mut m.base_note).range(0..=127));
                ui.end_row();
                ui.label("Velocity curve");
                ui.add(egui::Slider::new(&mut m.velocity_curve, 0.3..=2.5));
                ui.end_row();
                ui.label("Aftertouch");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut m.aftertouch, Aftertouch::Poly, "Poly");
                    ui.selectable_value(&mut m.aftertouch, Aftertouch::Channel, "Channel");
                    ui.selectable_value(&mut m.aftertouch, Aftertouch::Off, "Off");
                });
                ui.end_row();
                ui.label("First button CC");
                ui.add(egui::DragValue::new(&mut m.button_cc_base).range(0..=86));
                ui.end_row();
                ui.label("Encoder");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut m.encoder_cc)
                            .range(0..=127)
                            .prefix("CC "),
                    );
                    ui.selectable_value(&mut m.encoder_mode, EncoderMode::Relative, "Relative");
                    ui.selectable_value(&mut m.encoder_mode, EncoderMode::Absolute, "Absolute");
                });
                ui.end_row();
                ui.label("Touch strip");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut m.strip, StripMode::Cc, "CC");
                    ui.selectable_value(&mut m.strip, StripMode::Pitchbend, "Pitch bend");
                    if m.strip == StripMode::Cc {
                        ui.add(
                            egui::DragValue::new(&mut m.strip_cc)
                                .range(0..=127)
                                .prefix("CC "),
                        );
                    }
                });
                ui.end_row();
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Apply / reconnect").clicked()
                || (settings.midi.output_port != before.output_port
                    || settings.midi.input_port != before.input_port)
            {
                self.send(Command::SettingsChanged {
                    audio: false,
                    midi: true,
                });
            }
            if ui.button("Refresh ports").clicked() {
                self.refresh_devices();
            }
        });
        let status = self.shared.lock().status.midi.clone();
        ui.label(egui::RichText::new(status).small());
        ui.add_space(10.0);
        ui.collapsing("Button → CC table", |ui| {
            egui::Grid::new("cc_table").striped(true).show(ui, |ui| {
                for (i, b) in Button::ALL.iter().enumerate() {
                    let note = match b {
                        Button::Logo => "mode menu".to_string(),
                        Button::Left | Button::Right => "octave".to_string(),
                        Button::FixedVel => "fixed velocity".to_string(),
                        _ => format!("CC {}", settings.midi.button_cc_base as usize + b.index()),
                    };
                    ui.label(b.name());
                    ui.label(note);
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
    }

    // ------------------------------------------------------------------ Keys
    fn keys_tab(&mut self, ui: &mut egui::Ui, settings: &mut config::Settings) {
        ui.heading("Keyboard mode");
        ui.label("Each pad and button types a key or shortcut, held for as long as you hold the pad. Examples: a · space · ctrl+z · shift+f5 · volumeup · playpause");
        if cfg!(target_os = "linux") {
            ui.label(
                egui::RichText::new("Linux: works on X11 and Wayland through /dev/uinput.")
                    .small()
                    .color(Color32::GRAY),
            );
        } else if cfg!(target_os = "macos") {
            ui.label(egui::RichText::new("macOS: allow Padisah under System Settings → Privacy & Security → Accessibility.").small().color(Color32::GRAY));
        }
        let status = self.shared.lock().status.keys.clone();
        if !status.is_empty() {
            ui.label(egui::RichText::new(status).small());
        }
        ui.add_space(8.0);
        egui::Grid::new("keys_pads")
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for row in 0..4 {
                    for col in 0..4 {
                        let pad = (3 - row) * 4 + col;
                        key_field(
                            ui,
                            &format!("Pad {}", pad + 1),
                            &mut settings.keys.pads[pad],
                        );
                    }
                    ui.end_row();
                }
            });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Encoder ←");
            key_edit(ui, &mut settings.keys.encoder_left, 110.0);
            ui.label("→");
            key_edit(ui, &mut settings.keys.encoder_right, 110.0);
        });
        ui.add_space(10.0);
        ui.collapsing("Buttons", |ui| {
            egui::Grid::new("keys_buttons")
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    for (i, b) in Button::ALL
                        .iter()
                        .filter(|b| **b != Button::Logo)
                        .enumerate()
                    {
                        let mut v = settings
                            .keys
                            .buttons
                            .get(b.name())
                            .cloned()
                            .unwrap_or_default();
                        ui.label(b.name());
                        if key_edit(ui, &mut v, 110.0) {
                            if v.trim().is_empty() {
                                settings.keys.buttons.remove(b.name());
                            } else {
                                settings.keys.buttons.insert(b.name().to_string(), v);
                            }
                        }
                        if i % 4 == 3 {
                            ui.end_row();
                        }
                    }
                });
        });
        if ui.button("Reset to defaults").clicked() {
            settings.keys = config::KeysSettings::default();
        }
    }

    // ------------------------------------------------------------------ Lights
    /// Per-pad light settings of the active mode: colour at rest, colour
    /// when hit and hit effect, each falling back to the theme.
    fn lights_editor(
        &mut self,
        ui: &mut egui::Ui,
        pad: usize,
        session: &mut config::Session,
        settings: &mut config::Settings,
        theme: &Theme,
    ) {
        let mode = settings.mode;
        let g = session.current_group;
        let (rest_default, label) = match mode {
            Mode::Sampler => (
                theme.group_color(g),
                format!("group {} colour", group_letter(g)),
            ),
            Mode::Midi => (theme::color(&theme.midi_color), "MIDI colour".to_string()),
            Mode::Keys => (theme::color(&theme.keys_color), "Keys colour".to_string()),
        };
        let hit_default = match theme.hit_style {
            HitStyle::Bright => rest_default,
            HitStyle::White => Rgb::WHITE,
            HitStyle::Accent => theme.accent(),
        };
        let mut look = match mode {
            Mode::Sampler => {
                let s = &session.groups[g].pads[pad];
                config::PadLook {
                    color: s.color.clone(),
                    hit_color: s.hit_color.clone(),
                    effect: s.effect,
                }
            }
            Mode::Midi => settings.midi.looks[pad].clone(),
            Mode::Keys => settings.keys.looks[pad].clone(),
        };
        let before = look.clone();
        let mut all = false;

        hint(
            ui,
            &format!("Pad {} in {} mode", pad + 1, mode.label().to_lowercase()),
        );
        egui::Grid::new("pad_lights")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Colour");
                color_override(ui, &mut look.color, rest_default, &label);
                ui.end_row();
                ui.label("When hit");
                color_override(ui, &mut look.hit_color, hit_default, "theme");
                ui.end_row();
                ui.label("Effect");
                let current = look
                    .effect
                    .map(|e| e.label().to_string())
                    .unwrap_or_else(|| format!("Theme ({})", theme.hit_effect.label()));
                egui::ComboBox::from_id_salt("pad_effect")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut look.effect,
                            None,
                            format!("Theme ({})", theme.hit_effect.label()),
                        );
                        for e in HitEffect::ALL {
                            ui.selectable_value(&mut look.effect, Some(e), e.label());
                        }
                    });
                ui.end_row();
            });
        ui.horizontal(|ui| {
            if ui
                .button("Apply to all pads")
                .on_hover_text("Copy these lights to all 16 pads")
                .clicked()
            {
                all = true;
            }
            if ui.button("Reset").clicked() {
                look = config::PadLook::default();
            }
        });

        if look == before && !all {
            return;
        }
        let targets: Vec<usize> = if all { (0..PADS).collect() } else { vec![pad] };
        for p in targets {
            match mode {
                Mode::Sampler => {
                    let s = &mut session.groups[g].pads[p];
                    s.color = look.color.clone();
                    s.hit_color = look.hit_color.clone();
                    s.effect = look.effect;
                }
                Mode::Midi => settings.midi.looks[p] = look.clone(),
                Mode::Keys => settings.keys.looks[p] = look.clone(),
            }
        }
        // preview the change on the hardware
        self.send(Command::PreviewLight { pad });
    }

    // ------------------------------------------------------------------ Browse
    /// Texture for a banner, created once per key.
    fn banner_texture(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        load: impl FnOnce() -> Option<crate::kit::Banner>,
    ) -> Option<egui::TextureId> {
        if !self.banners.contains_key(key) {
            let tex = load().map(|b| {
                let img = egui::ColorImage::from_rgba_unmultiplied([b.width, b.height], &b.rgba);
                ctx.load_texture(key.to_string(), img, egui::TextureOptions::LINEAR)
            });
            self.banners.insert(key.to_string(), tex);
        }
        self.banners
            .get(key)
            .and_then(|t| t.as_ref())
            .map(|t| t.id())
    }

    /// One library tile: banner (or a generated one from the pad colours),
    /// name, a line of details and an action chip. Returns true when clicked.
    #[allow(clippy::too_many_arguments)]
    fn kit_tile(
        ui: &mut egui::Ui,
        m: &crate::kit::KitManifest,
        banner: Option<(egui::TextureId, Vec2)>,
        detail: &str,
        action: &str,
        accent: Color32,
        enabled: bool,
    ) -> egui::Response {
        let w = ui.available_width();
        let h = (w / 2.8).round();
        let (r, resp) = ui.allocate_exact_size(
            Vec2::new(w, h),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, CornerRadius::same(3), PAD_BG);
        match banner {
            Some((tex, size)) => {
                // cover: crop the image to the tile's aspect ratio
                let (ta, ia) = (w / h, size.x / size.y.max(1.0));
                let uv = if ia > ta {
                    let k = ta / ia;
                    Rect::from_min_max(Pos2::new(0.5 - k / 2.0, 0.0), Pos2::new(0.5 + k / 2.0, 1.0))
                } else {
                    let k = ia / ta;
                    Rect::from_min_max(Pos2::new(0.0, 0.5 - k / 2.0), Pos2::new(1.0, 0.5 + k / 2.0))
                };
                p.image(tex, r, uv, Color32::WHITE);
            }
            None => {
                // generated banner: the kit's 16 pad colours as rising blocks
                let kit_col = m.color.as_deref().and_then(Rgb::from_hex);
                let bw = w / 16.0;
                for pad in 0..PADS {
                    let slot = m.pads.iter().find(|s| s.pad as usize == pad + 1);
                    let Some(slot) = slot else { continue };
                    let c = slot
                        .color
                        .as_deref()
                        .and_then(Rgb::from_hex)
                        .or(kit_col)
                        .unwrap_or(Rgb::WHITE);
                    let bh = h * (0.35 + 0.6 * (((pad * 7 + m.name.len() * 3) % 11) as f32 / 10.0));
                    p.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(r.left() + pad as f32 * bw, r.bottom() - bh),
                            Vec2::new(bw - 2.0, bh),
                        ),
                        0.0,
                        c32(c).gamma_multiply(0.75),
                    );
                }
            }
        }
        // legibility band, name, details
        let band = Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 40.0), r.max);
        p.rect_filled(band, 0.0, Color32::from_black_alpha(205));
        p.text(
            band.min + Vec2::new(9.0, 5.0),
            egui::Align2::LEFT_TOP,
            &m.name,
            brand::display_font(13.0),
            brand::INK,
        );
        p.text(
            band.min + Vec2::new(9.0, 23.0),
            egui::Align2::LEFT_TOP,
            detail,
            FontId::proportional(11.0),
            brand::MUTED,
        );
        // action chip
        let font = brand::display_font(10.0);
        let tw = action.chars().count() as f32 * 7.6 + 14.0;
        let chip = Rect::from_min_size(
            Pos2::new(r.right() - tw - 8.0, band.top() + 10.0),
            Vec2::new(tw, 20.0),
        );
        let hot = resp.hovered() && enabled;
        p.rect_filled(
            chip,
            CornerRadius::same(2),
            if hot { accent } else { Color32::from_gray(60) },
        );
        p.text(
            chip.center(),
            egui::Align2::CENTER_CENTER,
            action,
            font,
            if hot { Color32::BLACK } else { brand::INK },
        );
        ui.painter().rect_stroke(
            r,
            CornerRadius::same(3),
            Stroke::new(1.0, if hot { accent } else { brand::LINE }),
            StrokeKind::Inside,
        );
        resp
    }

    fn browse_panel(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        settings: &config::Settings,
        theme: &Theme,
        wheel_kit: Option<usize>,
        scroll_to: Option<(bool, usize)>,
    ) {
        use crate::{kit, store};
        let ctx = ui.ctx().clone();
        let accent = c32(theme.accent());
        let g = session.current_group;
        let library = settings.primary_library();

        // a finished download lands in the current group
        let done = self.store.lock().installed.take();
        if let Some((name, group)) = done {
            session.groups[g] = group;
            self.installed = None;
            self.send(Command::RescanLibrary);
            self.notify(format!(
                "Installed \"{name}\" into group {}",
                group_letter(g)
            ));
        }
        if self.installed.is_none() {
            self.installed = Some(kit::installed(&library));
        }
        let (kits, loading, loaded_once, error, installing) = {
            let s = self.store.lock();
            (
                s.kits.clone(),
                s.loading,
                s.loaded_once,
                s.error.clone(),
                s.installing.clone(),
            )
        };
        if !loaded_once && !loading {
            store::refresh(&self.store);
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.store_search)
                    .hint_text("🔍 search kits")
                    .desired_width(ui.available_width() - 44.0),
            );
            if ui.button("⟳").on_hover_text("Refresh").clicked() {
                self.installed = None;
                self.banners.clear();
                store::refresh(&self.store);
            }
        });
        ui.label(
            egui::RichText::new(format!(
                "Click a kit to load it into group {}",
                group_letter(g)
            ))
            .small()
            .color(brand::MUTED),
        );
        let q = self.store_search.to_lowercase();
        let matches = |m: &kit::KitManifest, extra: &str| {
            q.is_empty()
                || m.name.to_lowercase().contains(&q)
                || m.author.to_lowercase().contains(&q)
                || m.tags.iter().any(|t| t.to_lowercase().contains(&q))
                || extra.to_lowercase().contains(&q)
        };

        egui::ScrollArea::vertical().auto_shrink(false).max_height(ui.available_height() - 44.0).show(ui, |ui| {
            let installed = self.installed.clone().unwrap_or_default();
            ui.add_space(4.0);
            ui.label(egui::RichText::new("INSTALLED").font(brand::display_font(10.5)).color(brand::MUTED));
            if installed.is_empty() {
                ui.label(egui::RichText::new("Nothing installed yet.").small());
            }
            for (ki, k) in installed.iter().enumerate().filter(|(_, k)| matches(&k.manifest, "")) {
                let key = format!("local:{}", k.dir.display());
                let dir = k.dir.clone();
                let tex = self.banner_texture(&ctx, &key, || {
                    std::fs::read(dir.join(kit::BANNER)).ok().and_then(|b| kit::decode_banner(&b).ok())
                });
                let size = self.banners.get(&key).and_then(|t| t.as_ref()).map(|t| t.size_vec2());
                let by = if k.manifest.author.is_empty() { String::new() } else { format!("{} · ", k.manifest.author) };
                let detail = format!("{by}{} pads", k.manifest.pads.len());
                let resp = Self::kit_tile(ui, &k.manifest, tex.zip(size), &detail, "LOAD", accent, true);
                // the controller's wheel is on this kit
                if wheel_kit == Some(ki) {
                    ui.painter().rect_stroke(resp.rect.expand(1.0), CornerRadius::same(3), Stroke::new(2.5, accent), StrokeKind::Outside);
                    if scroll_to == Some((true, ki)) {
                        resp.scroll_to_me(Some(egui::Align::Center));
                    }
                }
                if resp.clicked() {
                    session.groups[g] = kit::load_installed(k);
                    self.notify(format!("Loaded \"{}\" into group {}", k.manifest.name, group_letter(g)));
                }
                resp.context_menu(|ui| {
                    if ui.button("Open folder").clicked() {
                        open_path(&k.dir);
                        ui.close();
                    }
                    if ui.button("Remove from library").clicked() {
                        let _ = std::fs::remove_dir_all(&k.dir);
                        self.installed = None;
                        self.send(Command::RescanLibrary);
                        ui.close();
                    }
                });
                ui.add_space(2.0);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("COMMUNITY").font(brand::display_font(10.5)).color(brand::MUTED));
                if loading {
                    ui.label(egui::RichText::new("loading…").small().color(brand::MUTED));
                }
            });
            if let Some(e) = &error {
                ui.colored_label(Color32::from_rgb(255, 90, 90), e);
            }
            let shown: Vec<&store::StoreKit> =
                kits.iter().filter(|k| k.manifest.as_ref().is_some_and(|m| matches(m, &k.owner))).collect();
            if shown.is_empty() && loaded_once && !loading && error.is_none() {
                ui.label(egui::RichText::new("No kits published yet. Be the first: use Share kit below.").small());
            }
            for k in shown {
                let m = k.manifest.as_ref().unwrap();
                let key = format!("store:{}", k.repo);
                let banner = k.banner.clone();
                let tex = self.banner_texture(&ctx, &key, || banner.map(|b| (*b).clone()));
                let size = self.banners.get(&key).and_then(|t| t.as_ref()).map(|t| t.size_vec2());
                let busy = installing.as_deref() == Some(k.repo.as_str());
                let lic = if m.license.is_empty() { "no licence" } else { m.license.as_str() };
                let detail = format!("{} · {lic} · ★ {}", k.owner, k.stars);
                let resp = Self::kit_tile(ui, m, tex.zip(size), &detail, if busy { "…" } else { "INSTALL" }, accent, installing.is_none());
                if resp.clicked() {
                    store::install(&self.store, k, library.clone());
                }
                let resp = if m.description.is_empty() { resp } else { resp.on_hover_text(&m.description) };
                resp.context_menu(|ui| {
                    ui.hyperlink_to("View or report on GitHub", &k.url);
                });
                ui.add_space(2.0);
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Community kits are published by their authors on GitHub. Padisah does not host or review them. \
                     Kits are sounds only: on install every sample is re-encoded and nothing else is kept.",
                )
                .small()
                .color(brand::MUTED),
            );
        });

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Share kit…").clicked() {
                self.share_open = true;
            }
            if ui.button("From folder…").clicked()
                && let Some(d) = rfd::FileDialog::new().pick_folder()
            {
                self.finish_local_install(kit::install_from_dir(&d, &library), session);
            }
            if ui.button("From zip…").clicked()
                && let Some(f) = rfd::FileDialog::new()
                    .add_filter("Kit archive", &["zip", "padkit"])
                    .pick_file()
            {
                let r = std::fs::read(&f)
                    .map_err(anyhow::Error::from)
                    .and_then(|b| kit::install_from_zip(&b, &library, ""));
                self.finish_local_install(r, session);
            }
        });
    }

    fn finish_local_install(
        &mut self,
        r: anyhow::Result<config::Group>,
        session: &mut config::Session,
    ) {
        match r {
            Ok(group) => {
                let g = session.current_group;
                session.groups[g] = group;
                self.installed = None;
                self.send(Command::RescanLibrary);
                self.notify("Kit installed");
            }
            Err(e) => self.notify(format!("Could not install: {e:#}")),
        }
    }

    fn share_window(
        &mut self,
        ctx: &egui::Context,
        session: &config::Session,
        settings: &config::Settings,
        theme: &Theme,
    ) {
        use crate::kit;
        if !self.share_open {
            return;
        }
        let g = session.current_group;
        if self.share.name.is_empty() {
            self.share.name = session.groups[g].name.clone();
        }
        let mut open = true;
        egui::Window::new(format!("Share group {} as a kit", group_letter(g)))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Exports the sounds, pad settings and pad colours of this group as a kit folder.");
                egui::Grid::new("share").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label("Kit name");
                    ui.text_edit_singleline(&mut self.share.name);
                    ui.end_row();
                    ui.label("Author");
                    ui.text_edit_singleline(&mut self.share.author);
                    ui.end_row();
                    ui.label("Description");
                    ui.text_edit_singleline(&mut self.share.description);
                    ui.end_row();
                    ui.label("Licence");
                    egui::ComboBox::from_id_salt("kit_license").width(300.0).selected_text(&self.share.license).show_ui(ui, |ui| {
                        for (id, what) in kit::LICENSES {
                            ui.selectable_value(&mut self.share.license, id.to_string(), format!("{id} — {what}"));
                        }
                    });
                    ui.end_row();
                    ui.label("Banner");
                    ui.horizontal(|ui| {
                        if ui.button("Choose image…").clicked()
                            && let Some(f) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg"]).pick_file()
                        {
                            self.share_banner = Some(f);
                        }
                        match &self.share_banner {
                            Some(b) => {
                                ui.label(b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                                if ui.small_button("✕").clicked() {
                                    self.share_banner = None;
                                }
                            }
                            None => {
                                ui.label(egui::RichText::new("optional · PNG or JPEG, about 1280×460").small().color(brand::MUTED));
                            }
                        }
                    });
                    ui.end_row();
                });
                ui.label(
                    egui::RichText::new("Only share sounds you made yourself or are allowed to redistribute. You are responsible for what you publish.")
                        .small()
                        .color(brand::MUTED),
                );
                if ui.button("Export kit folder…").clicked()
                    && let Some(dest) = rfd::FileDialog::new().set_directory(settings.primary_library()).pick_folder()
                {
                    let color = Some(theme.group_color(g).to_hex());
                    match kit::export(&session.groups[g], self.share.clone(), color, self.share_banner.as_deref(), &dest) {
                        Ok(dir) => {
                            open_path(&dir);
                            self.notify(format!("Exported to {}", dir.display()));
                        }
                        Err(e) => self.notify(format!("Could not export: {e:#}")),
                    }
                }
                ui.separator();
                ui.label(egui::RichText::new("To publish it in Browse:").strong());
                ui.label("1. Create a public repository on GitHub and upload the contents of the exported folder.");
                ui.horizontal(|ui| {
                    ui.label("2. Add the topic");
                    ui.code(kit::TOPIC);
                    ui.label("(About → ⚙ → Topics).");
                });
            });
        self.share_open = open;
    }

    // ------------------------------------------------------------------ Theme
    fn theme_tab(&mut self, ui: &mut egui::Ui, theme: &mut Theme, settings: &mut config::Settings) {
        ui.heading("Theme");
        ui.label("Colours, animations and boot screen of your controller. Changes show on the hardware right away.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Preset");
            egui::ComboBox::from_id_salt("theme_pick")
                .selected_text(&theme.name)
                .show_ui(ui, |ui| {
                    for t in theme::all_themes() {
                        if ui.selectable_label(t.name == theme.name, &t.name).clicked() {
                            settings.theme = t.name.clone();
                            *theme = t;
                            self.send(Command::ThemeChanged);
                        }
                    }
                });
            if ui.button("▶ Play boot animation").clicked() {
                self.send(Command::ThemeChanged);
            }
        });
        ui.add_space(8.0);
        egui::Grid::new("theme")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Name");
                if ui.text_edit_singleline(&mut theme.name).changed() {
                    settings.theme = theme.name.clone();
                }
                ui.end_row();
                ui.label("Accent colours");
                ui.horizontal(|ui| {
                    hex_color(ui, &mut theme.accent);
                    hex_color(ui, &mut theme.accent2);
                });
                ui.end_row();
                ui.label("Group colours A–H");
                ui.horizontal(|ui| {
                    for c in theme.group_colors.iter_mut() {
                        hex_color(ui, c);
                    }
                });
                ui.end_row();
                ui.label("MIDI / Keys pads");
                ui.horizontal(|ui| {
                    hex_color(ui, &mut theme.midi_color);
                    hex_color(ui, &mut theme.keys_color);
                });
                ui.end_row();
                ui.label("Hit colour");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut theme.hit_style, HitStyle::Bright, "Brighter");
                    ui.selectable_value(&mut theme.hit_style, HitStyle::White, "White");
                    ui.selectable_value(&mut theme.hit_style, HitStyle::Accent, "Accent");
                });
                ui.end_row();
                ui.label("Hit effect");
                ui.horizontal_wrapped(|ui| {
                    for e in HitEffect::ALL {
                        ui.selectable_value(&mut theme.hit_effect, e, e.label());
                    }
                });
                ui.end_row();
                ui.label("Flash fade");
                ui.add(egui::Slider::new(&mut theme.hit_decay_ms, 100.0..=2000.0).suffix(" ms"));
                ui.end_row();
                ui.label("LED fades");
                ui.checkbox(&mut theme.smooth_leds, "fast switching (may flicker)")
                    .on_hover_text("The pad and button lights only have four brightness steps. Off (default): a fade spreads over the grid from the centre out, with no flicker. On: each light switches quickly between two steps for the levels in between, finer but it can flicker.");
                ui.end_row();
                ui.label("Pad brightness");
                ui.add(egui::Slider::new(&mut theme.idle_level, 0.05..=1.0));
                ui.end_row();
                ui.label("Empty pads");
                ui.add(egui::Slider::new(&mut theme.empty_level, 0.0..=0.5));
                ui.end_row();
                ui.label("Idle animation");
                ui.horizontal(|ui| {
                    for (v, n) in [
                        (IdleAnimation::None, "None"),
                        (IdleAnimation::Breathe, "Breathe"),
                        (IdleAnimation::Wave, "Wave"),
                        (IdleAnimation::Rainbow, "Rainbow"),
                        (IdleAnimation::Sparkle, "Sparkle"),
                    ] {
                        ui.selectable_value(&mut theme.idle_animation, v, n);
                    }
                });
                ui.end_row();
                ui.label("Idle after");
                ui.add(
                    egui::Slider::new(&mut theme.idle_after_s, 3.0..=300.0)
                        .suffix(" s")
                        .logarithmic(true),
                );
                ui.end_row();
                ui.label("Boot animation");
                ui.horizontal(|ui| {
                    for (v, n) in [
                        (BootAnimation::Cube, "Cube"),
                        (BootAnimation::Sweep, "Sweep"),
                        (BootAnimation::Rainbow, "Rainbow"),
                        (BootAnimation::None, "None"),
                    ] {
                        ui.selectable_value(&mut theme.boot_animation, v, n);
                    }
                });
                ui.end_row();
                ui.label("Boot text");
                ui.add(egui::TextEdit::singleline(&mut theme.boot_text).char_limit(8));
                ui.end_row();
            });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button("💾 Save theme").clicked() {
                match theme::save_user_theme(theme) {
                    Ok(p) => self.notify(format!("Saved {}", p.display())),
                    Err(e) => self.notify(format!("Could not save: {e}")),
                }
            }
            if ui.button("Open themes folder").clicked() {
                let dir = theme::user_theme_dir();
                let _ = std::fs::create_dir_all(&dir);
                open_path(&dir);
            }
        });
        ui.label(
            egui::RichText::new("Themes are plain TOML files — share them with others!")
                .small()
                .color(Color32::GRAY),
        );
    }

    // ------------------------------------------------------------------ Settings
    fn settings_tab(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut config::Settings,
        status: &crate::engine::Status,
    ) {
        ui.heading("Audio");
        let before = settings.audio.clone();
        egui::Grid::new("audio")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Output");
                device_combo(
                    ui,
                    "out_dev",
                    &mut settings.audio.output_device,
                    &self.out_devices,
                );
                ui.end_row();
                ui.label("Sampling input");
                device_combo(
                    ui,
                    "in_dev",
                    &mut settings.audio.input_device,
                    &self.in_devices,
                );
                ui.end_row();
                ui.label("Master volume");
                ui.add(
                    egui::Slider::new(&mut settings.audio.master, 0.0..=1.5)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
                ui.end_row();
            });
        ui.label(egui::RichText::new(&status.audio).small());
        if settings.audio.output_device != before.output_device {
            // the engine reads settings from the shared state; write first
            self.shared.lock().settings.audio = settings.audio.clone();
            self.send(Command::SettingsChanged {
                audio: true,
                midi: false,
            });
        }
        if ui.button("Refresh devices").clicked() {
            self.refresh_devices();
        }
        ui.add_space(12.0);
        ui.heading("Sampler");
        egui::Grid::new("sampler")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Velocity curve");
                ui.add(egui::Slider::new(
                    &mut settings.sampler.velocity_curve,
                    0.2..=2.5,
                ))
                .on_hover_text("< 1: soft hits are louder");
                ui.end_row();
                ui.label("Recordings");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut settings.sampler.trim_recordings, "Trim silence");
                    ui.checkbox(&mut settings.sampler.normalize_recordings, "Normalize");
                });
                ui.end_row();
                ui.label("Library folder");
                ui.horizontal(|ui| {
                    ui.label(settings.primary_library().display().to_string());
                    if ui.button("Open").clicked() {
                        let d = settings.primary_library();
                        let _ = std::fs::create_dir_all(&d);
                        open_path(&d);
                    }
                });
                ui.end_row();
            });
        ui.add_space(12.0);
        ui.heading("About");
        ui.label(format!(
            "Padisah {} — open-source software for Maschine controllers. MIT licensed.",
            env!("CARGO_PKG_VERSION")
        ));
        ui.label(egui::RichText::new("Not affiliated with Native Instruments. Maschine is a trademark of Native Instruments GmbH.").small().color(Color32::GRAY));
        ui.label(
            egui::RichText::new(format!("Config: {}", config::config_dir().display()))
                .small()
                .color(Color32::GRAY),
        );
    }
}

/// Controller guide, grouped: (section, [(control, what it does)]).
const SAMPLER_GUIDE: &[(&str, &[(&str, &str)])] = &[
    (
        "PLAY",
        &[
            ("Pads", "play, velocity sensitive"),
            ("Scene + pad 1–8", "group A–H (also ◀ ▶)"),
            (
                "Pad Mode / Keyboard / Chords",
                "samples, instrument notes, chords",
            ),
            ("Shift + Keyboard / Chords", "next scale / next key"),
            ("Fixed Vel", "every hit at full velocity"),
            (
                "Note Repeat + pad",
                "repeat; strip = rate, pressure = velocity",
            ),
            ("Step", "hits snap to the grid; Shift + Step: grid size"),
            ("Tempo + wheel, Tap", "BPM"),
            ("Follow", "metronome"),
        ],
    ),
    (
        "LOOP",
        &[
            (
                "Auto + pad",
                "the pad repeats on the beat; hit it again to go faster",
            ),
            ("Auto + wheel", "repeat interval for the next pad"),
            (
                "Group",
                "looper view: 16 pads = 16 loops (hold it like Shift, or tap)",
            ),
            (
                "Pad in looper view",
                "select the loop; tap it again to record",
            ),
            (
                "Mute / Solo / Erase + loop",
                "stop or start, play alone, clear",
            ),
            ("Duplicate + loop", "copy the selected loop there"),
            ("Wheel in looper view", "loop length in bars"),
            (
                "Rec",
                "record into the selected loop; the first hit starts it",
            ),
            (
                "Play / Restart / Stop",
                "start or stop the loops, beat one, stop everything",
            ),
            ("Events", "undo the last recording"),
            ("Variation", "quantize the selected loop to the Step grid"),
            ("Pattern", "double the loop length"),
            ("Lock", "record everything you hear to a file (a take)"),
        ],
    ),
    (
        "SOUND",
        &[
            ("Pitch", "strip bends the pitch (Shift: ±12)"),
            ("Mod", "DJ build-up roll; Shift + Mod: snap"),
            (
                "Perform",
                "strip plays the effect and leaves it on; Shift + Perform: next effect",
            ),
            (
                "Notes",
                "strip slides notes or plays like a ribbon; Shift + Notes: next instrument",
            ),
            ("Volume + wheel", "master volume (Shift: pad volume)"),
            ("Pitch / Swing + wheel", "tune / pan of the selected pad"),
            ("Pitch + press wheel", "tune by Resample (speed) or Stretch (length kept)"),
        ],
    ),
    (
        "PADS",
        &[
            ("Wheel", "browse samples or kits; press: preview / load"),
            ("Pad while browsing", "assign the sample to it"),
            ("Sampling", "arm, hit a pad to record into it"),
            ("Mute / Solo / Erase + pad", "mute, play alone, clear"),
            ("Duplicate + pad", "copy the selected pad there"),
            ("Select + pad", "select without playing"),
            ("Logo + pad 1/2/3", "Sampler / MIDI / Keys mode"),
        ],
    ),
];

fn port_combo(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut Option<String>,
    ports: &[String],
    none_label: &str,
) {
    egui::ComboBox::from_id_salt(id)
        .width(260.0)
        .selected_text(value.clone().unwrap_or_else(|| none_label.to_string()))
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, none_label);
            for p in ports.iter().filter(|p| !p.contains("Padisah")) {
                ui.selectable_value(value, Some(p.clone()), p);
            }
        });
}

fn device_combo(ui: &mut egui::Ui, id: &str, value: &mut Option<String>, devices: &[String]) {
    egui::ComboBox::from_id_salt(id)
        .width(300.0)
        .selected_text(value.clone().unwrap_or_else(|| "System default".into()))
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "System default");
            for d in devices {
                ui.selectable_value(value, Some(d.clone()), d);
            }
        });
}

fn key_edit(ui: &mut egui::Ui, v: &mut String, width: f32) -> bool {
    let ok = keys::parse_combo(v).is_ok();
    let mut te = egui::TextEdit::singleline(v).desired_width(width);
    if !ok {
        te = te.text_color(Color32::from_rgb(255, 90, 90));
    }
    ui.add(te).changed()
}

fn key_field(ui: &mut egui::Ui, label: &str, v: &mut String) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).small().color(Color32::GRAY));
        key_edit(ui, v, 120.0);
    });
}

/// A titled panel of fixed width.
fn card<R>(ui: &mut egui::Ui, title: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(Color32::from_rgb(19, 19, 23))
        .stroke(Stroke::new(1.0, brand::LINE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            // always stack the contents, even when the card sits in a row
            ui.vertical(|ui| {
                ui.set_width(width - 26.0);
                ui.label(
                    egui::RichText::new(title)
                        .font(brand::display_font(10.5))
                        .color(brand::MUTED),
                );
                ui.add_space(6.0);
                add(ui)
            })
            .inner
        })
        .inner
}

/// A row of equal buttons, one selected.
fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    items: &[(T, &str)],
    accent: Color32,
) {
    let w = (ui.available_width() - 4.0 * (items.len() as f32 - 1.0)) / items.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (v, label) in items {
            let sel = *value == *v;
            let text = egui::RichText::new(*label).font(brand::display_font(11.0));
            let b = egui::Button::new(if sel {
                text.color(Color32::BLACK)
            } else {
                text
            })
            .fill(if sel { accent } else { PAD_BG })
            .min_size(Vec2::new(w, 30.0));
            if ui.add(b).clicked() {
                *value = *v;
            }
        }
    });
}

/// Small selectable chip in a colour.
fn chip(ui: &mut egui::Ui, label: &str, selected: bool, color: Color32) -> egui::Response {
    let text = egui::RichText::new(label).font(brand::display_font(10.5));
    let b = egui::Button::new(if selected {
        text.color(Color32::BLACK)
    } else {
        text.color(color)
    })
    .fill(if selected { color } else { PAD_BG })
    .min_size(Vec2::new(0.0, 24.0));
    ui.add(b)
}

/// On/off chip.
fn toggle_chip(ui: &mut egui::Ui, value: &mut bool, label: &str, color: Color32) -> egui::Response {
    let mut r = chip(ui, label, *value, color);
    if r.clicked() {
        *value = !*value;
        r.mark_changed();
    }
    r
}

/// The controller guide in sections.
fn guide(ui: &mut egui::Ui, accent: Color32) {
    for (section, rows) in SAMPLER_GUIDE {
        ui.label(
            egui::RichText::new(*section)
                .font(brand::display_font(10.0))
                .color(brand::MUTED),
        );
        egui::Grid::new(("guide", section))
            .num_columns(2)
            .min_col_width(176.0)
            .spacing([12.0, 3.0])
            .show(ui, |ui| {
                for (k, v) in *rows {
                    ui.label(egui::RichText::new(*k).small().strong().color(accent));
                    ui.add(egui::Label::new(egui::RichText::new(*v).small()).wrap());
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
    }
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().color(brand::MUTED));
}

/// The controller display, scaled to `width`.
fn screen_mirror(ui: &mut egui::Ui, status: &crate::engine::Status, width: f32) {
    let (w, h) = status
        .screen
        .as_ref()
        .map(|s| (s.0, s.1))
        .unwrap_or((128, 32));
    let px = ((width - 16.0) / w as f32).floor().max(1.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, h as f32 * px + 16.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(4), Color32::BLACK);
    p.rect_stroke(
        r,
        CornerRadius::same(4),
        Stroke::new(1.0, brand::LINE),
        StrokeKind::Inside,
    );
    let off = r.min + Vec2::new((width - w as f32 * px) / 2.0, 8.0);
    match &status.screen {
        Some((w, _h, pix)) => {
            for (i, v) in pix.iter().enumerate() {
                if *v >= 128 {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    p.rect_filled(
                        Rect::from_min_size(
                            off + Vec2::new(x * px, y * px),
                            Vec2::splat(px - 0.25),
                        ),
                        CornerRadius::ZERO,
                        Color32::from_rgb(235, 235, 255),
                    );
                }
            }
        }
        None => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "controller display",
                FontId::proportional(13.0),
                Color32::DARK_GRAY,
            );
        }
    }
}

/// Colour picker with a "use default" state.
fn color_override(
    ui: &mut egui::Ui,
    value: &mut Option<String>,
    default: Rgb,
    default_label: &str,
) {
    ui.horizontal(|ui| {
        let mut custom = value.is_some();
        if ui.checkbox(&mut custom, "custom").changed() {
            *value = custom.then(|| default.to_hex());
        }
        match value {
            Some(hex) => hex_color(ui, hex),
            None => {
                let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), c32(default));
                ui.label(
                    egui::RichText::new(default_label)
                        .small()
                        .color(brand::MUTED),
                );
            }
        }
    });
}

fn hex_color(ui: &mut egui::Ui, hex: &mut String) {
    let c = Rgb::from_hex(hex).unwrap_or(Rgb::WHITE);
    let mut rgb = [c.0, c.1, c.2];
    if ui.color_edit_button_srgb(&mut rgb).changed() {
        *hex = Rgb(rgb[0], rgb[1], rgb[2]).to_hex();
    }
}

fn open_path(p: &std::path::Path) {
    #[cfg(target_os = "linux")]
    let cmd = "xdg-open";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    let _ = std::process::Command::new(cmd).arg(p).spawn();
}
