//! Brand identity: the cube mark, the block wordmark, fonts and the
//! opening animation. The wordmark is drawn from a pixel grid (every letter
//! the same height), so it looks identical in the app and on the controller
//! display.

use eframe::egui::{self, Color32, FontFamily, FontId, Pos2, Rect, Stroke, Vec2};

/// "padisah" in 5-row block letters, lowercase forms at one common height.
const LETTERS: [[&str; 5]; 7] = [
    ["####", "#..#", "####", "#...", "#..."], // p
    ["####", "...#", "####", "#..#", "####"], // a
    ["...#", "...#", "####", "#..#", "####"], // d
    ["#", ".", "#", "#", "#"],                // i
    ["####", "#...", "####", "...#", "####"], // s
    ["####", "...#", "####", "#..#", "####"], // a
    ["#...", "#...", "####", "#..#", "#..#"], // h
];

pub const WORDMARK_ROWS: usize = 5;

/// Lit cells of the wordmark as (column, row), and the total column count.
pub fn wordmark() -> (Vec<(usize, usize)>, usize) {
    let mut cells = Vec::new();
    let mut x = 0;
    for letter in LETTERS {
        for (row, line) in letter.iter().enumerate() {
            for (col, ch) in line.chars().enumerate() {
                if ch == '#' {
                    cells.push((x + col, row));
                }
            }
        }
        x += letter[0].len() + 1;
    }
    (cells, x - 1)
}

pub const INK: Color32 = Color32::from_rgb(242, 242, 245);
pub const BG: Color32 = Color32::from_rgb(9, 9, 11);
pub const PANEL: Color32 = Color32::from_rgb(15, 15, 18);
pub const RAISED: Color32 = Color32::from_rgb(26, 26, 31);
pub const LINE: Color32 = Color32::from_rgb(42, 42, 49);
pub const MUTED: Color32 = Color32::from_rgb(132, 132, 144);

pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// Install Instrument Sans (text) and Martian Mono (labels, numbers,
/// headings). Both are SIL Open Font License; see assets/fonts.
/// Anton, the Padisah FX posters' numerals.
pub fn poster_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("poster".into()))
}

/// Barlow SemiBold, the Padisah FX posters' words.
pub fn poster_sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("poster-sans".into()))
}

pub fn install_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontTweak, VariationCoords};
    use egui::{FontData, FontDefinitions};
    use std::sync::Arc;

    const SANS: &[u8] = include_bytes!("../../../assets/fonts/InstrumentSans.ttf");
    const MONO: &[u8] = include_bytes!("../../../assets/fonts/MartianMono.ttf");
    let face = |bytes: &'static [u8], wght: f32, wdth: f32| {
        Arc::new(FontData::from_static(bytes).tweak(FontTweak {
            coords: VariationCoords::new([(b"wght", wght), (b"wdth", wdth)]),
            ..Default::default()
        }))
    };
    let mut f = FontDefinitions::default();
    f.font_data.insert("sans".into(), face(SANS, 500.0, 100.0));
    f.font_data.insert("mono".into(), face(MONO, 450.0, 100.0));
    f.font_data
        .insert("display".into(), face(MONO, 750.0, 112.5));
    let fallback = f
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    f.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "sans".into());
    f.families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "mono".into());
    // the Padisah FX posters' faces
    f.font_data.insert("poster".into(), Arc::new(FontData::from_static(padisah_fx_art::fonts::ANTON)));
    f.font_data.insert("poster-sans".into(), Arc::new(FontData::from_static(padisah_fx_art::fonts::BARLOW_SEMIBOLD)));
    for name in ["poster", "poster-sans"] {
        let mut stack = vec![name.to_string()];
        stack.extend(fallback.clone());
        f.families.insert(FontFamily::Name(name.into()), stack);
    }
    let mut display = vec!["display".to_string()];
    display.extend(fallback);
    f.families
        .insert(FontFamily::Name("display".into()), display);
    ctx.set_fonts(f);

    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Heading, display_font(15.0)),
            (Body, FontId::proportional(14.5)),
            (Button, FontId::proportional(14.0)),
            (Small, FontId::proportional(11.5)),
            (Monospace, FontId::monospace(12.0)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 7.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
    });
}

/// Draw the wordmark with square cells of `unit` points. `reveal` 0..1
/// brings the columns in from the left, each dropping into place.
pub fn draw_wordmark(
    p: &egui::Painter,
    origin: Pos2,
    unit: f32,
    color: Color32,
    reveal: f32,
) -> f32 {
    let (cells, cols) = wordmark();
    let gap = if unit < 6.0 { 0.0 } else { unit * 0.14 };
    for (col, row) in cells {
        let t = (reveal * (cols as f32 + 6.0) - col as f32) / 6.0;
        if t <= 0.0 {
            continue;
        }
        let t = t.min(1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let drop = (1.0 - ease) * unit * 2.5;
        let min = origin + Vec2::new(col as f32 * unit, row as f32 * unit - drop);
        p.rect_filled(
            Rect::from_min_size(min, Vec2::splat(unit - gap)),
            0.0,
            color.gamma_multiply(ease),
        );
    }
    cols as f32 * unit
}

/// The three faces of the isometric cube mark, each as 4 points in a unit
/// space where the cube spans x -0.866..0.866 and y -1..1.
pub const CUBE_FACES: [[(f32, f32); 4]; 3] = [
    [(0.0, -1.0), (0.866, -0.5), (0.0, 0.0), (-0.866, -0.5)], // top
    [(-0.866, -0.5), (0.0, 0.0), (0.0, 1.0), (-0.866, 0.5)],  // left
    [(0.866, -0.5), (0.866, 0.5), (0.0, 1.0), (0.0, 0.0)],    // right
];

/// Face colours: accent on top, ink on the left, shadow on the right.
pub fn cube_colors(accent: Color32) -> [Color32; 3] {
    [accent, INK, Color32::from_rgb(70, 70, 80)]
}

/// Draw the cube centred at `c` with half-height `s`. `build` 0..1
/// assembles it face by face.
pub fn draw_cube(p: &egui::Painter, c: Pos2, s: f32, accent: Color32, build: f32) {
    let colors = cube_colors(accent);
    for (i, face) in CUBE_FACES.iter().enumerate() {
        let t = (build * 3.0 - i as f32).clamp(0.0, 1.0);
        if t <= 0.0 {
            continue;
        }
        let ease = 1.0 - (1.0 - t).powi(3);
        // faces fly in from their own direction and are inset a little so
        // the cube reads as three separate blocks
        let (cx, cy) = face
            .iter()
            .fold((0.0, 0.0), |a, v| (a.0 + v.0 / 4.0, a.1 + v.1 / 4.0));
        let off = Vec2::new(cx, cy) * s * (1.0 - ease) * 1.6;
        let pts: Vec<Pos2> = face
            .iter()
            .map(|(x, y)| {
                let (x, y) = (cx + (x - cx) * 0.9, cy + (y - cy) * 0.9);
                c + Vec2::new(x, y) * s + off
            })
            .collect();
        p.add(egui::Shape::convex_polygon(
            pts,
            colors[i].gamma_multiply(ease),
            Stroke::NONE,
        ));
    }
}

pub const SPLASH_SECS: f32 = 2.3;

/// Opening animation over the whole window. `t` is seconds since start.
pub fn draw_splash(p: &egui::Painter, rect: Rect, accent: Color32, t: f32) {
    let fade = (1.0 - (t - (SPLASH_SECS - 0.45)) / 0.45).clamp(0.0, 1.0);
    p.rect_filled(rect, 0.0, BG.gamma_multiply(fade));
    let unit = (rect.width() / 90.0).clamp(7.0, 14.0);
    let (_, cols) = wordmark();
    let word_w = cols as f32 * unit;
    let cube_s = unit * 4.2;
    let total = cube_s * 1.732 + unit * 3.0 + word_w;
    let left = rect.center().x - total / 2.0;
    let cy = rect.center().y;
    let build = (t / 0.75).clamp(0.0, 1.0);
    draw_cube(
        p,
        Pos2::new(left + cube_s * 0.866, cy),
        cube_s,
        accent.gamma_multiply(fade),
        build * fade.ceil(),
    );
    let reveal = ((t - 0.45) / 0.9).clamp(0.0, 1.0);
    let wx = left + cube_s * 1.732 + unit * 3.0;
    draw_wordmark(
        p,
        Pos2::new(wx, cy - unit * WORDMARK_ROWS as f32 / 2.0),
        unit,
        INK.gamma_multiply(fade),
        reveal,
    );
    // loading line under the wordmark
    let line = ((t - 0.9) / 0.8).clamp(0.0, 1.0);
    let y = cy + unit * 4.6;
    p.rect_filled(
        Rect::from_min_size(
            Pos2::new(wx, y),
            Vec2::new(word_w * line, (unit * 0.22).max(2.0)),
        ),
        0.0,
        accent.gamma_multiply(fade),
    );
    if t > 1.0 {
        p.text(
            Pos2::new(wx, y + unit * 0.9),
            egui::Align2::LEFT_TOP,
            "OPEN GROOVE ENGINE",
            display_font(unit * 1.05),
            MUTED.gamma_multiply(fade * ((t - 1.0) / 0.3).min(1.0)),
        );
    }
}

/// Window icon: the cube on a dark tile, rasterised in code.
pub fn icon(n: u32) -> egui::IconData {
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    let accent = [220u8, 255, 42];
    let colors = [accent, [242, 242, 245], [70, 70, 80]];
    let inside = |poly: &[(f32, f32)], x: f32, y: f32| {
        let mut c = false;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let ((xi, yi), (xj, yj)) = (poly[i], poly[j]);
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    for py in 0..n {
        for px in 0..n {
            // unit space: tile is -1.6..1.6
            let x = ((px as f32 + 0.5) / n as f32 - 0.5) * 3.2;
            let y = ((py as f32 + 0.5) / n as f32 - 0.5) * 3.2;
            let r = 0.55;
            let dx = (x.abs() - (1.6 - r)).max(0.0);
            let dy = (y.abs() - (1.6 - r)).max(0.0);
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let mut c = [9u8, 9, 11];
            for (f, face) in CUBE_FACES.iter().enumerate() {
                let (cx, cy) = face
                    .iter()
                    .fold((0.0, 0.0), |a, v| (a.0 + v.0 / 4.0, a.1 + v.1 / 4.0));
                let inset: Vec<(f32, f32)> = face
                    .iter()
                    .map(|(x, y)| (cx + (x - cx) * 0.9, cy + (y - cy) * 0.9))
                    .collect();
                if inside(&inset, x, y) {
                    c = colors[f];
                }
            }
            let i = ((py * n + px) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    egui::IconData {
        rgba,
        width: n,
        height: n,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wordmark_shape() {
        let (cells, cols) = super::wordmark();
        assert_eq!(cols, 31);
        assert!(cells.iter().all(|(c, r)| *c < cols && *r < 5));
    }
}
