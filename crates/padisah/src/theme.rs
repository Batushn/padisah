//! Themes: the colours, light animations and boot screen of the controller
//! (and the accent colours of the desktop app). Built-in themes live here;
//! user themes are TOML files in `<config>/themes/`.

use padisah_hw::Rgb;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HitStyle {
    /// Pad flashes brighter in its own colour.
    Bright,
    /// Pad flashes white.
    White,
    /// Pad flashes in the theme accent colour.
    Accent,
}

/// What happens on the pads when one is hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HitEffect {
    /// No light change.
    None,
    /// Only the hit pad lights up and fades.
    Flash,
    /// The hit pad lights up and fades out slowly.
    Glow,
    /// A ring expands to the neighbouring pads.
    Ripple,
    /// The row and column of the pad light up.
    Cross,
    /// A few random pads twinkle.
    Sparkle,
}

impl HitEffect {
    pub const ALL: [HitEffect; 6] = [
        HitEffect::Flash,
        HitEffect::Glow,
        HitEffect::Ripple,
        HitEffect::Cross,
        HitEffect::Sparkle,
        HitEffect::None,
    ];
    pub fn label(self) -> &'static str {
        match self {
            HitEffect::None => "None",
            HitEffect::Flash => "Flash",
            HitEffect::Glow => "Glow",
            HitEffect::Ripple => "Ripple",
            HitEffect::Cross => "Cross",
            HitEffect::Sparkle => "Sparkle",
        }
    }
    pub fn from_name(s: &str) -> Option<HitEffect> {
        HitEffect::ALL
            .into_iter()
            .find(|e| e.label().eq_ignore_ascii_case(s))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IdleAnimation {
    None,
    Breathe,
    Wave,
    Rainbow,
    Sparkle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BootAnimation {
    None,
    #[serde(alias = "crown")]
    Cube,
    Sweep,
    Rainbow,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub accent: String,
    pub accent2: String,
    /// One colour per group A..H; sampler pads take their group's colour.
    pub group_colors: Vec<String>,
    pub midi_color: String,
    pub keys_color: String,
    pub hit_style: HitStyle,
    /// Brightness of loaded pads at rest (0..1).
    pub idle_level: f32,
    /// Brightness of empty pads at rest (0..1).
    pub empty_level: f32,
    /// How long a hit flash takes to fade out.
    pub hit_decay_ms: f32,
    /// Default hit effect; pads can override it.
    pub hit_effect: HitEffect,
    pub idle_animation: IdleAnimation,
    /// Seconds without input before the idle animation starts.
    pub idle_after_s: f32,
    pub boot_animation: BootAnimation,
    /// Text on the boot screen.
    pub boot_text: String,
    /// Fades and breathing switch the LEDs between their few brightness
    /// steps very fast, for in-between levels. Finer, but can flicker; off
    /// (the default) spreads the levels over the grid instead.
    pub smooth_leds: bool,
}

impl Default for Theme {
    fn default() -> Self {
        builtin_themes().remove(0)
    }
}

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

pub fn builtin_themes() -> Vec<Theme> {
    #[allow(clippy::too_many_arguments)]
    fn t(
        name: &str,
        accent: &str,
        accent2: &str,
        groups: [&str; 8],
        midi: &str,
        keys: &str,
        hit_style: HitStyle,
        hit_effect: HitEffect,
        idle: IdleAnimation,
        boot: BootAnimation,
    ) -> Theme {
        Theme {
            name: name.into(),
            accent: accent.into(),
            accent2: accent2.into(),
            group_colors: v(&groups),
            midi_color: midi.into(),
            keys_color: keys.into(),
            hit_style,
            idle_level: 0.75,
            empty_level: 0.22,
            hit_decay_ms: 450.0,
            hit_effect,
            idle_animation: idle,
            idle_after_s: 45.0,
            boot_animation: boot,
            boot_text: "padisah".into(),
            smooth_leds: false,
        }
    }
    use BootAnimation as B;
    use HitEffect as E;
    use HitStyle as H;
    use IdleAnimation as I;
    vec![
        // the house look: bright white pads, volt-green hits
        t(
            "Padisah",
            "#dcff2a",
            "#ffffff",
            [
                "#ffffff", "#00e5ff", "#9a4dff", "#ff2bd6", "#dcff2a", "#2f6bff", "#00ffa3",
                "#ff2d55",
            ],
            "#9a4dff",
            "#00e5ff",
            H::Accent,
            E::Flash,
            I::Breathe,
            B::Cube,
        ),
        t(
            "Neon",
            "#ff2bd6",
            "#00e5ff",
            [
                "#ff2bd6", "#00e5ff", "#a0ff00", "#7a00ff", "#00ff88", "#2f6bff", "#ff0055",
                "#ffffff",
            ],
            "#00e5ff",
            "#a0ff00",
            H::White,
            E::Ripple,
            I::Rainbow,
            B::Rainbow,
        ),
        t(
            "Ocean",
            "#00a0ff",
            "#00ffa0",
            [
                "#0050ff", "#00a0ff", "#00ffff", "#00ffa0", "#2060ff", "#4080ff", "#00c0c0",
                "#80c0ff",
            ],
            "#00a0ff",
            "#00ffa0",
            H::White,
            E::Ripple,
            I::Wave,
            B::Sweep,
        ),
        t(
            "Ultraviolet",
            "#9a4dff",
            "#ff2bd6",
            [
                "#9a4dff", "#6a3dff", "#d000ff", "#ff2bd6", "#4040ff", "#b080ff", "#ff0080",
                "#ffffff",
            ],
            "#d000ff",
            "#6a3dff",
            H::White,
            E::Sparkle,
            I::Sparkle,
            B::Cube,
        ),
        t(
            "Mono",
            "#ffffff",
            "#ffffff",
            ["#ffffff"; 8],
            "#ffffff",
            "#ffffff",
            H::Bright,
            E::Glow,
            I::None,
            B::Cube,
        ),
    ]
}

pub fn color(s: &str) -> Rgb {
    Rgb::from_hex(s).unwrap_or(Rgb::WHITE)
}

impl Theme {
    pub fn accent(&self) -> Rgb {
        color(&self.accent)
    }
    pub fn accent2(&self) -> Rgb {
        color(&self.accent2)
    }
    pub fn group_color(&self, g: usize) -> Rgb {
        self.group_colors
            .get(g)
            .map(|s| color(s))
            .unwrap_or_else(|| self.accent())
    }

    pub fn normalize(&mut self) {
        let fallback = self.accent.clone();
        self.group_colors.resize(8, fallback);
    }
}

pub fn user_theme_dir() -> PathBuf {
    crate::config::config_dir().join("themes")
}

/// Built-in themes followed by user themes. A user theme with the same name
/// as a built-in one overrides it.
pub fn all_themes() -> Vec<Theme> {
    let mut themes = builtin_themes();
    if let Ok(entries) = std::fs::read_dir(user_theme_dir()) {
        let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        {
            match std::fs::read_to_string(&path)
                .map_err(anyhow::Error::from)
                .and_then(|s| Ok(toml::from_str::<Theme>(&s)?))
            {
                Ok(mut t) => {
                    t.normalize();
                    if let Some(existing) = themes.iter_mut().find(|e| e.name == t.name) {
                        *existing = t;
                    } else {
                        themes.push(t);
                    }
                }
                Err(e) => log::error!("theme {}: {e}", path.display()),
            }
        }
    }
    themes
}

pub fn find_theme(name: &str) -> Theme {
    all_themes()
        .into_iter()
        .find(|t| t.name == name)
        .unwrap_or_default()
}

pub fn save_user_theme(theme: &Theme) -> anyhow::Result<PathBuf> {
    let dir = user_theme_dir();
    std::fs::create_dir_all(&dir)?;
    let file: String = theme
        .name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{file}.toml"));
    std::fs::write(&path, toml::to_string_pretty(theme)?)?;
    Ok(path)
}
