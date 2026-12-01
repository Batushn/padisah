//! The Studio's mixer (F9): FL-style channel strips, each track's effect
//! slots, the selected effect's controls and the routing of groups.

use super::*;
use crate::mixer::{self, MixerState, SLOTS, Slot, TRACKS};
use padisah_fx_dsp::effect::{ParamInfo, ParamKind};

pub(super) struct MixerView {
    /// The Studio shows the mixer instead of the pattern editor.
    pub(super) open: bool,
    sel: usize,
    slot: Option<usize>,
    levels: [f32; TRACKS],
    activity: [[f32; SLOTS]; TRACKS],
    poster: super::fx_poster::PosterAnim,
}

impl MixerView {
    pub(super) fn new(open: bool) -> Self {
        Self {
            open,
            sel: std::env::var("PADISAH_MIXER_TRACK").ok().and_then(|v| v.parse().ok()).unwrap_or(1),
            slot: std::env::var("PADISAH_MIXER_SLOT").ok().and_then(|v| v.parse().ok()),
            levels: [0.0; TRACKS],
            activity: [[0.0; SLOTS]; TRACKS],
            poster: Default::default(),
        }
    }
}

const STRIP_W: f32 = 64.0;
const STRIP_H: f32 = 296.0;
const FADER_H: f32 = 150.0;
const FADER_MAX_DB: f32 = 6.0;
const FADER_MIN_DB: f32 = -60.0;

fn gain_db(g: f32) -> f32 {
    if g <= 1e-4 { -100.0 } else { 20.0 * g.log10() }
}

/// Fader position 0..1 of a gain (0 dB sits at about 70%).
fn fader_pos(gain: f32) -> f32 {
    let db = gain_db(gain).clamp(FADER_MIN_DB, FADER_MAX_DB);
    1.0 - ((FADER_MAX_DB - db) / (FADER_MAX_DB - FADER_MIN_DB)).sqrt()
}

fn fader_gain(pos: f32) -> f32 {
    let p = pos.clamp(0.0, 1.0);
    if p <= 0.001 {
        return 0.0;
    }
    let db = FADER_MAX_DB - (1.0 - p).powi(2) * (FADER_MAX_DB - FADER_MIN_DB);
    10f32.powf(db / 20.0)
}

fn db_text(gain: f32) -> String {
    let db = gain_db(gain);
    if db < -59.5 {
        "-inf".into()
    } else if db.abs() < 0.05 {
        "0.0".into()
    } else {
        format!("{db:+.1}")
    }
}

fn effect_color(slot: &Slot) -> Color32 {
    slot.info()
        .map(|i| Color32::from_rgb(i.accent[0], i.accent[1], i.accent[2]))
        .unwrap_or(brand::MUTED)
}

fn level_color(db: f32) -> Color32 {
    if db > -0.5 {
        Color32::from_rgb(255, 70, 80)
    } else if db > -9.0 {
        Color32::from_rgb(255, 200, 60)
    } else {
        Color32::from_rgb(40, 220, 110)
    }
}

/// Small text helper.
fn small(text: impl Into<String>, color: Color32) -> egui::RichText {
    egui::RichText::new(text.into())
        .font(brand::display_font(10.0))
        .color(color)
}

fn mx_name_upper(s: &str) -> String {
    s.to_uppercase()
}

impl PadisahApp {
    pub(super) fn mixer_view(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut config::Session,
        theme: &Theme,
        status: &crate::engine::Status,
    ) {
        let accent = c32(theme.accent());
        let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.1);
        let fall = (-dt * 6.0).exp();
        for i in 0..TRACKS {
            let p = status.mixer.peaks[i];
            let v = &mut self.mixer_ui.levels[i];
            *v = if p > *v { p } else { (*v * fall).max(p) };
            for s in 0..SLOTS {
                let a = status.mixer.activity[i][s];
                let v = &mut self.mixer_ui.activity[i][s];
                *v = if a > *v { a } else { *v * fall };
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(33));

        let width = ui.available_width() - 8.0;
        let groups = session.groups.clone();
        let mx = &mut session.mixer;
        let view = &mut self.mixer_ui;

        card(ui, "MIXER · F9 TO HIDE", width, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("mixer-strips")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for i in 0..TRACKS {
                            let inputs = mx.inputs(i, &groups);
                            let selected = view.sel == i;
                            if strip(ui, mx, i, view.levels[i], selected, &inputs, accent) {
                                if view.sel != i {
                                    view.slot = None;
                                }
                                view.sel = i;
                            }
                            if i == 0 {
                                ui.add_space(8.0);
                            }
                        }
                    });
                });
        });
        ui.add_space(8.0);

        let sel = view.sel.min(TRACKS - 1);
        if view.slot.is_some_and(|s| s >= mx.tracks[sel].slots.len()) {
            view.slot = None;
        }
        if view.slot.is_none() && !mx.tracks[sel].slots.is_empty() {
            view.slot = Some(0);
        }
        let left = 300.0f32.min(width * 0.4);
        let sel_name = mx.track_name(sel);
        ui.horizontal_top(|ui| {
            let title = format!("{} · EFFECTS", mx.track_name(sel).to_uppercase());
            card(ui, &title, left, |ui| {
                slots_panel(ui, mx, sel, &mut view.slot, &view.activity[sel], accent);
            });
            ui.add_space(8.0);
            let right = width - left - 8.0;
            let act = view.slot.map(|s| view.activity[sel][s.min(SLOTS - 1)]).unwrap_or(0.0);
            match view.slot.and_then(|s| mx.tracks[sel].slots.get_mut(s)) {
                Some(slot) if mixer::mascot(&slot.effect).is_some() => {
                    let title = format!("{} · SLOT {}", mx_name_upper(sel_name.as_str()), view.slot.unwrap_or(0) + 1);
                    card(ui, &title, right, |ui| super::fx_poster::poster(ui, slot, act, &mut view.poster));
                }
                Some(slot) => {
                    let info = slot.info();
                    let title = info
                        .map(|i| format!("{} · {}", i.name.to_uppercase(), i.kind.to_uppercase()))
                        .unwrap_or_default();
                    card(ui, &title, right, |ui| effect_editor(ui, slot));
                }
                None => {
                    card(ui, "EFFECT", right, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "Add an effect to a slot on the left. Every track has 8 slots; \
                                 the master's run on everything.",
                            )
                            .color(brand::MUTED),
                        );
                    });
                }
            }
        });
        ui.add_space(8.0);
        card(ui, "ROUTING", width, |ui| routing(ui, mx, &groups, accent));
    }
}

/// One channel strip. Returns true when it was clicked (to select it).
fn strip(
    ui: &mut egui::Ui,
    mx: &mut MixerState,
    i: usize,
    level: f32,
    selected: bool,
    inputs: &str,
    accent: Color32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(STRIP_W, STRIP_H), Sense::click());
    let id = resp.id;
    let p = ui.painter_at(rect);
    let master = i == 0;
    p.rect_filled(rect, CornerRadius::same(3), if selected { RAISED_SEL } else { PAD_BG });
    p.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { accent } else { brand::LINE }),
        StrokeKind::Inside,
    );

    // name and inputs
    let name = mx.track_name(i);
    p.text(
        Pos2::new(rect.center().x, rect.top() + 12.0),
        egui::Align2::CENTER_CENTER,
        if master { "MASTER".to_string() } else { format!("{i}") },
        brand::display_font(if master { 10.5 } else { 12.0 }),
        if selected { accent } else { brand::INK },
    );
    let short: String = if master {
        String::new()
    } else if !mx.tracks[i].name.is_empty() {
        name.chars().take(9).collect()
    } else {
        inputs.chars().take(9).collect()
    };
    p.text(
        Pos2::new(rect.center().x, rect.top() + 27.0),
        egui::Align2::CENTER_CENTER,
        short,
        FontId::proportional(10.5),
        brand::MUTED,
    );

    // effect dots
    let t = &mx.tracks[i];
    for s in 0..SLOTS {
        let c = Pos2::new(rect.left() + 9.0 + s as f32 * 6.6, rect.top() + 41.0);
        match t.slots.get(s) {
            Some(slot) => {
                let col = effect_color(slot);
                p.circle_filled(c, 2.4, if slot.on { col } else { col.gamma_multiply(0.35) });
            }
            None => {
                p.circle_filled(c, 1.4, brand::LINE);
            }
        }
    }

    // fader and meter
    let groove = Rect::from_min_size(
        Pos2::new(rect.center().x + 6.0, rect.top() + 54.0),
        Vec2::new(4.0, FADER_H),
    );
    let meter = Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, groove.top()),
        Vec2::new(6.0, FADER_H),
    );
    p.rect_filled(meter, CornerRadius::same(1), Color32::from_rgb(12, 12, 14));
    let ldb = gain_db(level);
    if ldb > FADER_MIN_DB {
        let k = fader_pos(level);
        let top = meter.bottom() - k * meter.height();
        p.rect_filled(
            Rect::from_min_max(Pos2::new(meter.left(), top), meter.max),
            CornerRadius::same(1),
            level_color(ldb),
        );
    }
    let zero = groove.bottom() - fader_pos(1.0) * FADER_H;
    p.line_segment(
        [Pos2::new(meter.left() - 2.0, zero), Pos2::new(groove.right() + 10.0, zero)],
        Stroke::new(1.0, brand::LINE),
    );
    p.rect_filled(groove, CornerRadius::same(2), Color32::from_rgb(8, 8, 10));
    let fader_area = Rect::from_min_max(
        Pos2::new(groove.left() - 16.0, groove.top() - 6.0),
        Pos2::new(groove.right() + 16.0, groove.bottom() + 6.0),
    );
    let fr = ui.interact(fader_area, id.with("fader"), Sense::click_and_drag());
    let mut touched = fr.drag_started() || fr.clicked();
    let track = &mut mx.tracks[i];
    if fr.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let k = if fine { 0.15 } else { 1.0 };
        let pos = fader_pos(track.volume) - fr.drag_delta().y / FADER_H * k;
        track.volume = fader_gain(pos).min(2.0);
    }
    if fr.double_clicked() {
        track.volume = 1.0;
    }
    if fr.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            track.volume = fader_gain(fader_pos(track.volume) + scroll * 0.001).min(2.0);
        }
    }
    let cap_y = groove.bottom() - fader_pos(track.volume) * FADER_H;
    let cap = Rect::from_center_size(Pos2::new(groove.center().x, cap_y), Vec2::new(28.0, 12.0));
    p.rect_filled(
        cap,
        CornerRadius::same(2),
        if fr.hovered() || fr.dragged() { brand::INK } else { Color32::from_gray(190) },
    );
    p.line_segment(
        [Pos2::new(cap.left() + 4.0, cap_y), Pos2::new(cap.right() - 4.0, cap_y)],
        Stroke::new(1.5, Color32::from_gray(40)),
    );
    fr.on_hover_text("Drag (Shift: fine), scroll, double-click: 0 dB");
    p.text(
        Pos2::new(rect.center().x, groove.bottom() + 16.0),
        egui::Align2::CENTER_CENTER,
        db_text(track.volume),
        FontId::monospace(10.5),
        brand::INK,
    );

    // pan
    let pan_c = Pos2::new(rect.center().x, groove.bottom() + 44.0);
    let pan_rect = Rect::from_center_size(pan_c, Vec2::splat(28.0));
    let pr = ui.interact(pan_rect, id.with("pan"), Sense::click_and_drag());
    touched |= pr.drag_started() || pr.clicked();
    if pr.dragged() {
        let d = pr.drag_delta();
        track.pan = (track.pan + (d.x - d.y) * 0.008).clamp(-1.0, 1.0);
    }
    if pr.double_clicked() {
        track.pan = 0.0;
    }
    p.circle_filled(pan_c, 11.0, Color32::from_rgb(12, 12, 14));
    p.circle_stroke(pan_c, 11.0, Stroke::new(1.0, brand::LINE));
    let a0 = -std::f32::consts::FRAC_PI_2;
    let a1 = a0 + track.pan * 2.3;
    let n = 16;
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let a = a0 + (a1 - a0) * k as f32 / n as f32;
            pan_c + Vec2::angled(a) * 11.0
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.5, accent)));
    p.line_segment(
        [pan_c, pan_c + Vec2::angled(a1) * 9.0],
        Stroke::new(2.0, brand::INK),
    );
    pr.on_hover_text(if track.pan.abs() < 0.01 {
        "Pan: centre (drag, double-click resets)".to_string()
    } else {
        format!("Pan: {:.0}% {}", track.pan.abs() * 100.0, if track.pan < 0.0 { "L" } else { "R" })
    });

    // mute / solo
    let by = rect.bottom() - 22.0;
    let mute = Rect::from_min_size(Pos2::new(rect.left() + 6.0, by), Vec2::new(24.0, 16.0));
    let solo = Rect::from_min_size(Pos2::new(rect.right() - 30.0, by), Vec2::new(24.0, 16.0));
    for (r, label, on, col, which) in [
        (mute, "M", track.muted, Color32::from_rgb(255, 200, 60), 0),
        (solo, "S", track.solo, Color32::from_rgb(70, 130, 255), 1),
    ] {
        if master && which == 1 {
            continue;
        }
        let b = ui.interact(r, id.with(label), Sense::click());
        p.rect_filled(r, CornerRadius::same(2), if on { col } else { Color32::from_rgb(12, 12, 14) });
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            label,
            brand::display_font(10.0),
            if on { Color32::BLACK } else { brand::MUTED },
        );
        if b.clicked() {
            if which == 0 {
                track.muted = !track.muted;
            } else {
                track.solo = !track.solo;
            }
        }
    }
    resp.clicked() || touched
}

const RAISED_SEL: Color32 = Color32::from_rgb(32, 32, 38);

/// The selected track's effect slots.
#[allow(clippy::needless_range_loop)]
fn slots_panel(
    ui: &mut egui::Ui,
    mx: &mut MixerState,
    sel: usize,
    current: &mut Option<usize>,
    activity: &[f32; SLOTS],
    accent: Color32,
) {
    let mut remove = None;
    let mut swap = None;
    let count = mx.tracks[sel].slots.len();
    for s in 0..SLOTS {
        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        let p = ui.painter_at(row);
        let selected = *current == Some(s);
        match mx.tracks[sel].slots.get_mut(s) {
            Some(slot) => {
                let col = effect_color(slot);
                p.rect_filled(
                    row,
                    CornerRadius::same(2),
                    if selected { Color32::from_rgb(34, 30, 28) } else { PAD_BG },
                );
                if selected {
                    p.rect_stroke(row, CornerRadius::same(2), Stroke::new(1.0, col), StrokeKind::Inside);
                }
                // activity glow behind the name
                let a = activity[s].clamp(0.0, 1.0);
                if a > 0.01 && slot.on {
                    let w = (row.width() - 80.0) * a;
                    p.rect_filled(
                        Rect::from_min_size(row.min + Vec2::new(30.0, 4.0), Vec2::new(w, row.height() - 8.0)),
                        CornerRadius::same(2),
                        col.gamma_multiply(0.18),
                    );
                }
                // on/off LED
                let led = Rect::from_center_size(Pos2::new(row.left() + 15.0, row.center().y), Vec2::splat(14.0));
                let lr = ui.interact(led, resp.id.with("led"), Sense::click());
                p.circle_filled(led.center(), 5.0, if slot.on { col } else { Color32::from_gray(50) });
                if lr.clicked() {
                    slot.on = !slot.on;
                }
                lr.on_hover_text(if slot.on { "On (click to bypass)" } else { "Bypassed (click to turn on)" });
                let name = slot.info().map(|i| i.name).unwrap_or("?");
                p.text(
                    Pos2::new(row.left() + 30.0, row.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{}  {}", s + 1, name),
                    brand::display_font(11.5),
                    if slot.on { brand::INK } else { brand::MUTED },
                );
                // move and remove
                let btn = |dx: f32| Rect::from_center_size(Pos2::new(row.right() - dx, row.center().y), Vec2::splat(18.0));
                for (r, label, action) in [(btn(52.0), "▲", 0), (btn(32.0), "▼", 1), (btn(12.0), "✕", 2)] {
                    let b = ui.interact(r, resp.id.with(label), Sense::click());
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        FontId::proportional(11.0),
                        if b.hovered() { brand::INK } else { brand::MUTED },
                    );
                    if b.clicked() {
                        match action {
                            0 if s > 0 => swap = Some((s, s - 1)),
                            1 if s + 1 < count => swap = Some((s, s + 1)),
                            2 => remove = Some(s),
                            _ => {}
                        }
                    }
                }
                if resp.clicked() {
                    *current = Some(s);
                }
                resp.context_menu(|ui| {
                    if ui.button(if slot.on { "Bypass" } else { "Turn on" }).clicked() {
                        slot.on = !slot.on;
                    }
                    if ui.button("Reset to defaults").clicked() {
                        slot.params.clear();
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(s);
                    }
                });
            }
            None if s == count => {
                p.rect_stroke(row, CornerRadius::same(2), Stroke::new(1.0, brand::LINE), StrokeKind::Inside);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(row.shrink2(Vec2::new(6.0, 2.0))));
                child.menu_button(egui::RichText::new("+  Add effect").color(accent), |ui| {
                    for info in mixer::effects() {
                        let col = Color32::from_rgb(info.accent[0], info.accent[1], info.accent[2]);
                        let label = egui::RichText::new(format!("{}  ·  {}", info.name, info.kind)).color(col);
                        if ui.button(label).clicked() {
                            mx.tracks[sel].slots.push(Slot::new(info.id));
                            *current = Some(count);
                        }
                    }
                    ui.separator();
                    ui.label(small("More Padisah FX effects are coming", brand::MUTED));
                });
            }
            None => {
                p.rect_stroke(
                    row,
                    CornerRadius::same(2),
                    Stroke::new(1.0, brand::LINE.gamma_multiply(0.5)),
                    StrokeKind::Inside,
                );
                p.text(
                    Pos2::new(row.left() + 30.0, row.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{}", s + 1),
                    brand::display_font(11.0),
                    brand::LINE,
                );
            }
        }
        ui.add_space(2.0);
    }
    let slots = &mut mx.tracks[sel].slots;
    if let Some((a, b)) = swap {
        slots.swap(a, b);
        if *current == Some(a) {
            *current = Some(b);
        }
    }
    if let Some(s) = remove {
        slots.remove(s);
        *current = if slots.is_empty() { None } else { Some(s.min(slots.len() - 1)) };
    }
}

/// Controls of one effect, drawn from its parameter list.
fn effect_editor(ui: &mut egui::Ui, slot: &mut Slot) {
    let Some(info) = slot.info() else { return };
    let col = Color32::from_rgb(info.accent[0], info.accent[1], info.accent[2]);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(info.name).font(brand::display_font(20.0)).color(col));
        ui.add_space(8.0);
        let mut on = slot.on;
        let label = if on { "ON" } else { "BYPASSED" };
        if toggle_chip(ui, &mut on, label, col).clicked() {
            slot.on = on;
        }
        if ui.button("Reset").on_hover_text("All controls to their defaults").clicked() {
            slot.params.clear();
        }
    });
    ui.add_space(6.0);
    // choices and switches first, as chip rows
    for p in info.params {
        match p.kind {
            ParamKind::Choice(names) => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_sized(Vec2::new(96.0, 24.0), egui::Label::new(small(p.name.to_uppercase(), brand::MUTED)));
                    let cur = slot.value(p.id, p.default).round() as usize;
                    for (k, n) in names.iter().enumerate() {
                        if chip(ui, n, cur == k, col).clicked() {
                            slot.params.insert(p.id.into(), k as f32);
                        }
                    }
                });
            }
            ParamKind::Toggle => {
                ui.horizontal(|ui| {
                    ui.add_sized(Vec2::new(96.0, 24.0), egui::Label::new(small(p.name.to_uppercase(), brand::MUTED)));
                    let mut on = slot.value(p.id, p.default) >= 0.5;
                    let label = if on { "ON" } else { "OFF" };
                    if toggle_chip(ui, &mut on, label, col).clicked() {
                        slot.params.insert(p.id.into(), if on { 1.0 } else { 0.0 });
                    }
                });
            }
            _ => {}
        }
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for p in info.params.iter().filter(|p| p.main) {
            knob_param(ui, slot, p, col, 84.0);
        }
        for p in info.params.iter().filter(|p| !p.main) {
            if matches!(p.kind, ParamKind::Choice(_) | ParamKind::Toggle) {
                continue;
            }
            knob_param(ui, slot, p, col, 52.0);
        }
    });
    ui.add_space(4.0);
    ui.label(small("DRAG · SHIFT FOR FINE · DOUBLE-CLICK RESETS · SCROLL", brand::LINE));
}

fn knob_param(ui: &mut egui::Ui, slot: &mut Slot, p: &ParamInfo, col: Color32, size: f32) {
    let mut v = slot.value(p.id, p.default);
    if knob(ui, p, &mut v, col, size) {
        slot.params.insert(p.id.into(), v);
    }
}

/// A rotary knob for one parameter. Returns true when the value changed.
fn knob(ui: &mut egui::Ui, p: &ParamInfo, value: &mut f32, col: Color32, d: f32) -> bool {
    let w = d.max(74.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, d + 34.0), Sense::click_and_drag());
    let id = resp.id;
    let before = *value;
    let mut norm = p.normalize(*value);
    if resp.drag_started() {
        ui.data_mut(|m| m.insert_temp(id, norm));
    }
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let speed = if fine { 0.0008 } else { 0.005 } * (120.0 / d).min(1.6);
        let acc: f32 = ui.data(|m| m.get_temp(id)).unwrap_or(norm);
        let acc = (acc - resp.drag_delta().y * speed + resp.drag_delta().x * speed * 0.3).clamp(0.0, 1.0);
        ui.data_mut(|m| m.insert_temp(id, acc));
        norm = acc;
        *value = p.denormalize(norm);
    }
    if resp.double_clicked() {
        *value = p.default;
        norm = p.normalize(*value);
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            norm = (norm + scroll * 0.0015).clamp(0.0, 1.0);
            *value = p.denormalize(norm);
        }
    }
    let active = resp.hovered() || resp.dragged();
    let painter = ui.painter_at(rect.expand(4.0));
    let c = Pos2::new(rect.center().x, rect.top() + d * 0.5);
    let start = 0.75 * std::f32::consts::PI;
    let sweep = 1.5 * std::f32::consts::PI;
    let arc = |from: f32, to: f32, r: f32| -> Vec<Pos2> {
        let n = ((to - from).abs() * r / 3.0).ceil().max(2.0) as usize;
        (0..=n)
            .map(|k| c + Vec2::angled(from + (to - from) * k as f32 / n as f32) * r)
            .collect()
    };
    let r = d * 0.45;
    let wdt = (d * 0.06).clamp(2.5, 5.0);
    painter.add(egui::Shape::line(arc(start, start + sweep, r), Stroke::new(wdt, Color32::from_rgb(34, 34, 40))));
    let from = if p.bipolar { start + sweep * 0.5 } else { start };
    let to = start + sweep * norm;
    if (to - from).abs() > 0.01 {
        let pts = arc(from.min(to), from.max(to), r);
        painter.add(egui::Shape::line(pts.clone(), Stroke::new(wdt * 2.6, col.gamma_multiply(0.15))));
        painter.add(egui::Shape::line(pts, Stroke::new(wdt, if active { col.gamma_multiply(1.2) } else { col })));
    }
    let body = d * 0.33;
    painter.circle_filled(c + Vec2::new(0.0, d * 0.03), body + 1.5, Color32::from_black_alpha(140));
    painter.circle_filled(c, body, Color32::from_rgb(40, 38, 40));
    painter.circle_filled(c - Vec2::new(body * 0.2, body * 0.3), body * 0.6, Color32::from_rgb(50, 48, 50));
    painter.circle_stroke(c, body, Stroke::new(1.0, brand::LINE));
    let dir = Vec2::angled(to);
    painter.line_segment([c + dir * body * 0.4, c + dir * body * 0.88], Stroke::new(2.5, brand::INK));
    painter.text(
        Pos2::new(c.x, rect.top() + d + 8.0),
        egui::Align2::CENTER_CENTER,
        p.name.to_uppercase(),
        brand::display_font(9.5),
        if active { brand::INK } else { brand::MUTED },
    );
    painter.text(
        Pos2::new(c.x, rect.top() + d + 23.0),
        egui::Align2::CENTER_CENTER,
        p.format(*value),
        FontId::proportional(12.5),
        if active { col } else { brand::INK },
    );
    *value != before
}

/// Which track each group and the instruments play on.
fn routing(ui: &mut egui::Ui, mx: &mut MixerState, groups: &[config::Group], accent: Color32) {
    let names: Vec<String> = (0..TRACKS).map(|i| mx.track_name(i)).collect();
    let pick = |ui: &mut egui::Ui, id: &str, value: &mut u8| {
        egui::ComboBox::from_id_salt(id)
            .width(110.0)
            .selected_text(names[*value as usize].clone())
            .show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() {
                    ui.selectable_value(value, i as u8, n);
                }
            });
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        for g in 0..GROUPS.min(mx.group_routes.len()) {
            let letter = group_letter(g).to_string();
            let label = match groups.get(g).map(|g| g.name.as_str()) {
                Some(n) if !n.is_empty() && n != letter => format!("{letter} · {n}"),
                _ => letter,
            };
            ui.label(egui::RichText::new(label).color(accent));
            let mut v = mx.group_routes[g];
            pick(ui, &format!("route-{g}"), &mut v);
            mx.group_routes[g] = v;
            ui.add_space(6.0);
        }
        ui.label(egui::RichText::new("Keys").color(accent));
        let mut v = mx.keys_route;
        pick(ui, "route-keys", &mut v);
        mx.keys_route = v;
    });
    ui.add_space(4.0);
    ui.label(small(
        "RIGHT-CLICK A PAD → MIXER TRACK TO SEND ONE PAD ELSEWHERE",
        brand::LINE,
    ));
}
