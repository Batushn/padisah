//! A Padisah FX effect's controls as its poster, the way the plugin looks on
//! its own: flat brand colour, the main control as giant numerals with the
//! effect's mascot standing on them, outline knobs, word pills.

use super::*;
use egui::Align2;
use crate::mixer::{self, Slot};
use padisah_fx_art::{triangulate, Mascot, Mood, Prim};
use padisah_fx_dsp::effect::{ParamInfo, ParamKind};

const HEIGHT: f32 = 360.0;

/// The mascot's springs, kept between frames.
#[derive(Default)]
pub(super) struct PosterAnim {
    effect: String,
    hop_y: f32,
    hop_v: f32,
    squash: f32,
    squash_v: f32,
    look: Vec2,
    happy: f32,
    energy: f32,
    last_energy: f32,
    shown: f32,
    shown_v: f32,
    bounds: Option<Rect>,
    /// The user's presets, read when the list opens.
    user: Vec<padisah_fx_dsp::preset::UserPreset>,
    naming: String,
}

/// Mix two colours (`t` = 0 is `a`).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn col(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn approach(dt: f32, secs: f32) -> f32 {
    1.0 - (-dt / secs.max(1e-3)).exp()
}

fn hash(n: u64) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x % 10_000) as f32 / 10_000.0
}

fn blink(time: f64, seed: u64) -> f32 {
    let slot = 3.2;
    let i = (time / slot).floor() as u64;
    let at = hash(i ^ seed) * (slot - 0.5) as f32;
    let local = (time - i as f64 * slot) as f32 - at;
    let one = |t: f32| if (0.0..0.16).contains(&t) { (t / 0.16 * std::f32::consts::PI).sin() } else { 0.0 };
    let double = if hash(i.wrapping_add(77) ^ seed) > 0.7 { one(local - 0.22) } else { 0.0 };
    one(local).max(double)
}

/// Paint flat vector prims from a mascot's design space.
fn paint(p: &egui::Painter, prims: &[Prim], anchor: [f32; 2], origin: Pos2, scale: f32) {
    let to = |q: [f32; 2]| origin + Vec2::new((q[0] - anchor[0]) * scale, (q[1] - anchor[1]) * scale);
    for prim in prims {
        match prim {
            Prim::Fill(pts, c) => {
                let mut m = egui::epaint::Mesh::default();
                let c = col(*c);
                for q in pts {
                    m.colored_vertex(to(*q), c);
                }
                for [a, b, d] in triangulate(pts) {
                    m.add_triangle(a, b, d);
                }
                p.add(egui::Shape::mesh(m));
            }
            Prim::Line(pts, w, c) => {
                let c = col(*c);
                let w = w * scale;
                let screen: Vec<Pos2> = pts.iter().map(|q| to(*q)).collect();
                for q in [screen[0], *screen.last().unwrap()] {
                    p.circle_filled(q, w * 0.5, c);
                }
                p.add(egui::Shape::line(screen, Stroke::new(w, c)));
            }
        }
    }
}

/// The effect's poster. `activity` is how hard it works (0..1).
pub(super) fn poster(ui: &mut egui::Ui, slot: &mut Slot, activity: f32, anim: &mut PosterAnim) {
    let Some(info) = slot.info() else { return };
    let Some(mascot) = mixer::mascot(info.id) else { return };
    let [paper, bone, ink] = mascot.poster.map(col);
    let soft = bone.gamma_multiply(0.72);
    let faint = bone.gamma_multiply(0.32);
    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.1);
    let now = ui.input(|i| i.time);
    if anim.effect != info.id {
        *anim = PosterAnim { effect: info.id.into(), hop_y: -200.0, user: mixer::user_presets(info), ..Default::default() };
    }

    // as tall as the controls need: word rows, one row of switches, knobs
    let width = ui.available_width();
    let left_w = width * 0.4;
    let pill_room = width - 18.0 - left_w - 8.0;
    let measurer = ui.painter().clone();
    let measure = move |text: &str, size: f32| measurer.layout_no_wrap(text.to_string(), brand::poster_sans(size), bone).size().x;
    // a word choice too wide for its row becomes a ‹ value › stepper
    let stepper = |names: &[&str], label: &str| {
        names.len() > 6 || names.iter().map(|n| measure(n, 13.5) + 24.0).sum::<f32>() + measure(label, 12.5) + 8.0 > pill_room
    };
    let choices = info.params.iter().filter(|p| matches!(p.kind, ParamKind::Choice(_))).count();
    let toggles: Vec<&ParamInfo> = info.params.iter().filter(|p| p.kind == ParamKind::Toggle).collect();
    let n_knobs = info.params.iter().filter(|p| !p.main && matches!(p.kind, ParamKind::Linear(_) | ParamKind::Db | ParamKind::Percent)).count();
    let per_row_est = (((width - 14.0 - left_w) / 64.0).floor() as usize).max(1);
    let word_rows = choices + usize::from(!toggles.is_empty());
    let height = (64.0 + word_rows as f32 * 30.0 + n_knobs.div_ceil(per_row_est) as f32 * 62.0 + 10.0).max(HEIGHT);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    let bypass = !slot.on;
    let paper = if bypass { paper.gamma_multiply(0.45) } else { paper };
    painter.rect_filled(rect, CornerRadius::same(10), paper);
    let o = rect.min;

    // ------------------------------------------------------------- title
    let main = info.params.iter().find(|p| p.main);
    if let Some(p) = main {
        painter.text(o + Vec2::new(22.0, 50.0), Align2::LEFT_CENTER, p.name.to_lowercase(), brand::poster_sans(14.0), soft);
    }

    // ------------------------------------------------------------- on / reset
    let mut x = rect.max.x - 18.0;
    for (label, on) in [("Reset", false), (if slot.on { "On" } else { "Bypassed" }, slot.on)] {
        let r = pill(ui, &painter, Pos2::new(x, o.y + 26.0), label, on, bone, paper, 14.0);
        if r.clicked() {
            if label == "Reset" {
                slot.params.clear();
                slot.preset.clear();
            } else {
                slot.on = !slot.on;
            }
        }
        x = r.rect.min.x - 6.0;
    }
    // the title gives up its "Padisah FX" when the preset name needs room
    let full = format!("Padisah FX {}", info.name);
    let full_w = painter.layout_no_wrap(full.clone(), brand::poster_sans(21.0), bone).size().x;
    let title_text = if x - 8.0 - (o.x + 22.0 + full_w + 12.0) >= 90.0 + 150.0 { full } else { info.name.to_string() };
    let title = painter.text(o + Vec2::new(22.0, 26.0), Align2::LEFT_CENTER, title_text, brand::poster_sans(21.0), bone);
    presets(ui, &painter, slot, info, anim, Pos2::new(x - 8.0, o.y + 26.0), title.max.x + 12.0, bone, paper);

    // ------------------------------------------------------------- word choices
    let mut y = o.y + 64.0;
    for p in info.params {
        let ParamKind::Choice(names) = p.kind else { continue };
        let label = p.name.to_lowercase();
        let cur = (slot.value(p.id, p.default).round().max(0.0) as usize).min(names.len() - 1);
        let mut x = rect.max.x - 18.0;
        if stepper(names, &label) {
            // step through a long list (note values) or one too wide
            for (arrow, step) in [("›", 1i32), ("", 0), ("‹", -1)] {
                let text = if step == 0 { names[cur] } else { arrow };
                let r = pill(ui, &painter, Pos2::new(x, y), text, step == 0, bone, paper, 13.5);
                if r.clicked() && step != 0 {
                    let k = (cur as i32 + step).clamp(0, names.len() as i32 - 1);
                    slot.params.insert(p.id.into(), k as f32);
                    anim.hop_v = -300.0;
                }
                x = r.rect.min.x - 2.0;
            }
        } else {
            for (k, n) in names.iter().enumerate().rev() {
                let r = pill(ui, &painter, Pos2::new(x, y), n, cur == k, bone, paper, 13.5);
                if r.clicked() {
                    slot.params.insert(p.id.into(), k as f32);
                    anim.hop_v = -360.0;
                }
                x = r.rect.min.x - 2.0;
            }
        }
        painter.text(Pos2::new(x - 8.0, y), Align2::RIGHT_CENTER, label, brand::poster_sans(12.5), faint);
        y += 30.0;
    }
    // the switches share one row
    if !toggles.is_empty() {
        let mut x = rect.max.x - 18.0;
        for p in toggles.iter().rev() {
            let on = slot.value(p.id, p.default) >= 0.5;
            let r = pill(ui, &painter, Pos2::new(x, y), p.name, on, bone, paper, 13.5);
            if r.clicked() {
                slot.params.insert(p.id.into(), if on { 0.0 } else { 1.0 });
            }
            x = r.rect.min.x - 4.0;
        }
        y += 30.0;
    }

    // ------------------------------------------------------------- knobs
    let knobs: Vec<&ParamInfo> = info.params.iter().filter(|p| !p.main && matches!(p.kind, ParamKind::Linear(_) | ParamKind::Db | ParamKind::Percent)).collect();
    let left = rect.min.x + left_w;
    let (kw, kh) = (64.0, 74.0);
    let per_row = (((rect.max.x - 14.0 - left) / kw).floor() as usize).max(1);
    let rows = knobs.len().div_ceil(per_row);
    // squeeze the rows a little when there are many knobs, so they all fit
    let kh = ((rect.max.y - 8.0 - (y - 8.0)) / rows.max(1) as f32).clamp(60.0, kh);
    let top = (rect.max.y - 8.0 - rows as f32 * kh).max(y - 8.0);
    for (i, p) in knobs.iter().enumerate() {
        let (r, c) = (i / per_row, i % per_row);
        let in_row = (knobs.len() - r * per_row).min(per_row);
        let x0 = rect.max.x - 14.0 - in_row as f32 * kw;
        let cell = Rect::from_min_size(Pos2::new(x0 + c as f32 * kw, top + r as f32 * kh), Vec2::new(kw, kh));
        let mut v = slot.value(p.id, p.default);
        if knob(ui, &painter, cell, p, &mut v, bone, soft, faint) {
            slot.params.insert(p.id.into(), v);
        }
    }

    // ------------------------------------------------------------- numerals
    let Some(mp) = main else { return };
    // synced to the tempo, the numerals are the note value instead (the
    // Delay's time)
    let synced = info.params.iter().any(|p| p.id == "sync" && slot.value(p.id, p.default) >= 0.5);
    let mp = match info.params.iter().find(|p| p.id == "division") {
        Some(d) if synced => d,
        _ => mp,
    };
    let value = slot.value(mp.id, mp.default);
    let target = mp.normalize(value);
    // the numerals roll to a new value on a spring
    anim.shown_v += (170.0 * (target - anim.shown) - 24.0 * anim.shown_v) * dt;
    anim.shown += anim.shown_v * dt;
    let text = mp.format(mp.denormalize(anim.shown.clamp(0.0, 1.0)));
    let (num, unit) = match text.split_once(' ') {
        Some((n, u)) => (n.to_string(), u.to_string()),
        None => match mp.kind {
            ParamKind::Percent => (text.trim_end_matches('%').to_string(), "%".to_string()),
            ParamKind::Choice(_) => (mp.format(value), "note".to_string()),
            _ => (text.clone(), String::new()),
        },
    };
    let room = left - rect.min.x - 40.0;
    let mut size = 172.0;
    let mut galley = painter.layout_no_wrap(num.clone(), brand::poster_font(size), bone);
    if galley.size().x > room {
        size *= room / galley.size().x;
        galley = painter.layout_no_wrap(num, brand::poster_font(size), bone);
    }
    let gpos = Pos2::new(rect.min.x + 20.0, rect.max.y - galley.size().y * 0.98);
    let grect = Rect::from_min_size(gpos, galley.size());
    // the mascot is the star: it stands in the middle of the numerals, on a
    // big flat sun just off the paper colour
    // the same presence for every mascot: smaller drawings get scaled up
    let tall = (mascot.feet[1] - mascot.centre[1]).max(20.0);
    let scale = 0.7 * (84.0 / tall).sqrt() * (rect.height() / HEIGHT).min(1.0);
    let feet = Pos2::new(grect.center().x, grect.min.y + size * 0.3);
    let sun = feet + Vec2::new(0.0, (mascot.centre[1] - mascot.feet[1]) * scale + 6.0);
    let sun_r = (138.0 * scale).min(sun.y - o.y - 58.0).max(40.0);
    painter.circle_filled(sun, sun_r, mix(paper, bone, 0.09));
    painter.circle_stroke(sun, sun_r + 8.0, Stroke::new(1.5, mix(paper, bone, 0.14)));
    let echo = 6.0;
    painter.galley_with_override_text_color(gpos + Vec2::new(echo, -echo * 0.5), galley.clone(), ink.gamma_multiply(0.22));
    painter.galley(gpos, galley, bone);
    if !unit.is_empty() {
        painter.text(Pos2::new(grect.max.x + 4.0, grect.max.y - size * 0.13), Align2::LEFT_BOTTOM, unit, brand::poster_sans(20.0), soft);
    }
    let num_resp = ui.interact(grect.shrink2(Vec2::new(0.0, size * 0.15)), ui.scope_id().with(("poster-num", info.id)), Sense::click_and_drag());
    if num_resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let k = (target - num_resp.drag_delta().y * if fine { 0.0006 } else { 0.003 } + num_resp.drag_delta().x * 0.001).clamp(0.0, 1.0);
        slot.params.insert(mp.id.into(), mp.denormalize(k));
    }
    if num_resp.double_clicked() {
        slot.params.insert(mp.id.into(), mp.default);
    }
    if num_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }

    // ------------------------------------------------------------- mascot
    let (flag, tone, style) = mixer::mascot_traits(slot);
    mascot_step(ui, anim, activity, dt);
    let mood = Mood {
        t: now as f32,
        energy: if bypass { 0.0 } else { anim.energy },
        amount: target,
        flag,
        tone,
        style,
        look: [anim.look.x, anim.look.y],
        blink: blink(now, info.id.len() as u64 * 13),
        happy: anim.happy,
        squash: anim.squash,
        hop: anim.hop_y / scale,
    };
    draw_mascot(&painter, mascot, &mood, feet, scale);
    let centre = feet + Vec2::new(0.0, (mascot.centre[1] - mascot.feet[1]) * scale + anim.hop_y);
    let bounds = Rect::from_center_size(centre, Vec2::splat(130.0 * scale));
    let hit = ui.interact(bounds, ui.scope_id().with(("poster-mascot", info.id)), Sense::click());
    anim.bounds = Some(bounds);
    if hit.clicked() && anim.hop_y > -2.0 {
        anim.hop_v = -520.0;
    }
    if hit.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    anim.happy += ((hit.hovered() as u8 as f32) - anim.happy) * approach(dt, 0.07);
    let aim = match ui.input(|i| i.pointer.hover_pos()) {
        Some(p) if rect.contains(p) => (p - centre) / 180.0,
        _ => Vec2::ZERO,
    };
    let aim = if aim.length() > 1.0 { aim.normalized() } else { aim };
    anim.look += (aim - anim.look) * approach(dt, 0.08);
    ui.ctx().request_repaint();
}

fn draw_mascot(p: &egui::Painter, m: &Mascot, mood: &Mood, feet: Pos2, scale: f32) {
    paint(p, &(m.draw)(mood), m.feet, feet, scale);
}

/// Hops, squash on hits and landings.
fn mascot_step(ui: &egui::Ui, a: &mut PosterAnim, activity: f32, dt: f32) {
    let _ = ui;
    if activity > a.last_energy + 0.06 && activity > 0.05 && a.hop_y > -1.0 {
        a.squash_v -= activity.min(1.0) * 3.5 + 0.6;
    }
    a.last_energy += (activity - a.last_energy) * approach(dt, 0.04);
    let speed = if activity > a.energy { 0.06 } else { 0.4 };
    a.energy += (activity - a.energy) * approach(dt, speed);
    // gravity
    if a.hop_y < 0.0 || a.hop_v < 0.0 {
        a.hop_v += 1500.0 * dt;
        a.hop_y += a.hop_v * dt;
        if a.hop_y >= 0.0 {
            a.squash_v -= (a.hop_v / 170.0).min(6.0);
            a.hop_y = 0.0;
            a.hop_v = 0.0;
        }
    }
    if a.hop_v < -60.0 {
        a.squash = a.squash.max(0.35);
    }
    for _ in 0..2 {
        let h = dt * 0.5;
        a.squash_v += (-220.0 * a.squash - 9.0 * a.squash_v) * h;
        a.squash += a.squash_v * h;
    }
    a.squash = a.squash.clamp(-1.2, 1.2);
}

/// `‹ preset ›`, right-aligned at `right_mid`: the arrows step through the
/// factory presets and the user's own, the name opens the list (with a
/// field to save the current sound).
#[allow(clippy::too_many_arguments)]
fn presets(ui: &mut egui::Ui, p: &egui::Painter, slot: &mut Slot, info: &'static padisah_fx_dsp::effect::EffectInfo, anim: &mut PosterAnim, right_mid: Pos2, left_limit: f32, bone: Color32, paper: Color32) {
    use padisah_fx_dsp::preset;
    const USER: &str = "user/";
    // every entry by key: "" is Init (all defaults)
    let mut keys: Vec<String> = vec![String::new()];
    keys.extend(info.presets.iter().map(|p| p.name.to_string()));
    keys.extend(anim.user.iter().map(|u| format!("{USER}{}", u.name)));
    let lookup = |key: &str, user: &[preset::UserPreset], id: &str| -> Option<f32> {
        if let Some(n) = key.strip_prefix(USER) {
            user.iter().find(|u| u.name == n).and_then(|u| u.value(id))
        } else {
            info.presets.iter().find(|p| p.name == key).and_then(|p| p.value(id))
        }
    };
    let cur = slot.preset.clone();
    let modified = !slot.matches_preset(|id| lookup(&cur, &anim.user, id));
    let mut name = if cur.is_empty() { "Init".to_string() } else { cur.strip_prefix(USER).unwrap_or(&cur).to_string() };
    if modified {
        name.push('*');
    }
    // shorten a long name to fit between the title and the switches
    let room = right_mid.x - left_limit - 90.0;
    let wide = |t: &str| p.layout_no_wrap(t.to_string(), brand::poster_sans(14.0), bone).size().x;
    while wide(&name) > room && name.chars().count() > 4 {
        let keep: String = name.trim_end_matches('…').chars().collect();
        let mut keep: Vec<char> = keep.chars().collect();
        keep.pop();
        name = keep.into_iter().collect::<String>().trim_end().to_string() + "…";
    }
    let mut load: Option<String> = None;
    let at = keys.iter().position(|k| *k == cur);
    let mut x = right_mid.x;
    let mut name_resp = None;
    for (text, step) in [("›", 1i32), ("", 0), ("‹", -1)] {
        let label = if step == 0 { name.as_str() } else { text };
        let r = pill(ui, p, Pos2::new(x, right_mid.y), label, false, bone, paper, 14.0);
        if step != 0 && r.clicked() {
            let n = keys.len() as i32;
            let i = at.map(|i| (i as i32 + step).rem_euclid(n)).unwrap_or(0);
            load = Some(keys[i as usize].clone());
        }
        x = r.rect.min.x - 2.0;
        if step == 0 {
            name_resp = Some(r);
        }
    }
    let name_resp = name_resp.unwrap();
    if name_resp.clicked() {
        anim.user = crate::mixer::user_presets(info);
        anim.naming = cur.strip_prefix(USER).unwrap_or("").to_string();
    }
    egui::Popup::menu(&name_resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(220.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            if ui.selectable_label(cur.is_empty(), "Init").clicked() {
                load = Some(String::new());
            }
            let mut tag = "";
            for pr in info.presets {
                if pr.tag != tag {
                    tag = pr.tag;
                    ui.add_space(4.0);
                    ui.weak(tag);
                }
                if ui.selectable_label(cur == pr.name, pr.name).clicked() {
                    load = Some(pr.name.into());
                }
            }
            ui.add_space(4.0);
            ui.weak("Yours");
            if anim.user.is_empty() {
                ui.weak("Save a sound below and it shows up here");
            }
            let mut gone = None;
            for u in &anim.user {
                let key = format!("{USER}{}", u.name);
                ui.horizontal(|ui| {
                    if ui.selectable_label(cur == key, &u.name).clicked() {
                        load = Some(key.clone());
                    }
                    if ui.small_button("×").on_hover_text("Delete this preset").clicked() {
                        gone = Some(u.name.clone());
                    }
                });
            }
            if let Some(n) = gone {
                let _ = preset::delete_user(info.id, &n);
                anim.user = crate::mixer::user_presets(info);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut anim.naming).hint_text("Name your sound").desired_width(150.0));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ok = !anim.naming.trim().is_empty();
            if (ui.add_enabled(ok, egui::Button::new("Save")).clicked() || (enter && ok)) && preset::save_user(info.id, &slot.to_preset(&anim.naming)).is_ok() {
                slot.preset = format!("{USER}{}", anim.naming.trim());
                anim.user = crate::mixer::user_presets(info);
                ui.close();
            }
        });
    });
    if let Some(key) = load {
        let user = std::mem::take(&mut anim.user);
        slot.load_preset(&key, |id| lookup(&key, &user, id));
        anim.user = user;
        anim.hop_v = -360.0;
    }
}

/// A word pill, right-aligned at `right_mid`. Selected: filled in bone.
#[allow(clippy::too_many_arguments)]
fn pill(ui: &mut egui::Ui, p: &egui::Painter, right_mid: Pos2, label: &str, selected: bool, bone: Color32, paper: Color32, size: f32) -> egui::Response {
    let g = p.layout_no_wrap(label.to_string(), brand::poster_sans(size), bone);
    let w = g.size().x + 22.0;
    let r = Rect::from_min_size(Pos2::new(right_mid.x - w, right_mid.y - 13.0), Vec2::new(w, 26.0));
    let resp = ui.interact(r, ui.scope_id().with(("pill", label, right_mid.y as i32)), Sense::click());
    if selected {
        p.rect_filled(r, CornerRadius::same(13), bone);
    } else if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(13), bone.gamma_multiply(0.16));
    }
    let c = if selected { paper } else { bone.gamma_multiply(if resp.hovered() { 1.0 } else { 0.8 }) };
    p.text(r.center(), Align2::CENTER_CENTER, label, brand::poster_sans(size), c);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// An outline knob in a cell. Returns true when the value changed.
#[allow(clippy::too_many_arguments)]
fn knob(ui: &mut egui::Ui, p: &egui::Painter, cell: Rect, info: &ParamInfo, value: &mut f32, bone: Color32, soft: Color32, faint: Color32) -> bool {
    let d = 36.0;
    let c = Pos2::new(cell.center().x, cell.min.y + d * 0.5 + 2.0);
    let hit = Rect::from_center_size(c, Vec2::splat(d + 8.0));
    let resp = ui.interact(hit, ui.scope_id().with(("poster-knob", info.id)), Sense::click_and_drag());
    let before = *value;
    let mut norm = info.normalize(*value);
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let speed = if fine { 0.0008 } else { 0.005 };
        norm = (norm - resp.drag_delta().y * speed + resp.drag_delta().x * speed * 0.3).clamp(0.0, 1.0);
        *value = info.denormalize(norm);
    }
    if resp.double_clicked() {
        *value = info.default;
        norm = info.normalize(*value);
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            norm = (norm + scroll * 0.0015).clamp(0.0, 1.0);
            *value = info.denormalize(norm);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let active = resp.hovered() || resp.dragged();
    let start = 0.75 * std::f32::consts::PI;
    let sweep = 1.5 * std::f32::consts::PI;
    let r = d * 0.5;
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        let n = ((to - from).abs() * r / 3.0).ceil().max(2.0) as usize;
        (0..=n).map(|k| c + Vec2::angled(from + (to - from) * k as f32 / n as f32) * r).collect()
    };
    p.add(egui::Shape::line(arc(start, start + sweep), Stroke::new(2.0, faint)));
    let from = if info.bipolar { start + sweep * 0.5 } else { start };
    let to = start + sweep * norm;
    if (to - from).abs() > 0.01 {
        p.add(egui::Shape::line(arc(from.min(to), from.max(to)), Stroke::new(3.5, bone)));
    }
    let dir = Vec2::angled(to);
    p.line_segment([c + dir * r * 0.15, c + dir * r * 0.72], Stroke::new(3.0, bone));
    let label = if active { info.format(*value) } else { info.name.to_string() };
    p.text(Pos2::new(c.x, c.y + r + 14.0), Align2::CENTER_CENTER, label, brand::poster_sans(12.5), if active { bone } else { soft });
    *value != before
}
