//! Color tokens that follow light and dark mode, the accent color and high contrast.

use glint_core::config::Rgb;
use glint_platform::theme;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_HIGHLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, SYS_COLOR_INDEX,
};

pub type Color = D2D1_COLOR_F;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub background: Color,
    pub card: Color,
    pub border: Color,
    pub control: Color,
    pub control_hover: Color,
    pub control_border: Color,
    pub popup: Color,
    pub text: Color,
    pub secondary: Color,
    pub faint: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub hover: Color,
    pub accent_rgb: Rgb,
}

pub const fn rgba(rgb: u32, a: f32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

pub fn from_rgb(c: Rgb) -> Color {
    rgba((c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32, 1.0)
}

fn luminance(c: Color) -> f32 {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Shifts a color towards white or black until it stands out from the background.
fn readable(color: Color, background: Color) -> Color {
    let target = if luminance(background) < 0.2 { 1.0 } else { 0.0 };
    let mut c = color;
    for _ in 0..20 {
        if contrast(c, background) >= 4.5 {
            break;
        }
        c.r += (target - c.r) * 0.08;
        c.g += (target - c.g) * 0.08;
        c.b += (target - c.b) * 0.08;
    }
    c
}

impl Theme {
    pub fn current() -> Self {
        if theme::high_contrast() {
            return Self::high_contrast();
        }
        Self::new(theme::apps_use_dark(), theme::accent())
    }

    pub fn new(dark: bool, accent_rgb: Rgb) -> Self {
        let mut t = if dark {
            Self {
                dark,
                background: rgba(0x202020, 1.0),
                card: rgba(0x2B2B2B, 1.0),
                border: rgba(0x1D1D1D, 1.0),
                control: rgba(0x373737, 1.0),
                control_hover: rgba(0x3F3F3F, 1.0),
                control_border: rgba(0x454545, 1.0),
                popup: rgba(0x2C2C2C, 1.0),
                text: rgba(0xFFFFFF, 1.0),
                secondary: rgba(0xFFFFFF, 0.72),
                faint: rgba(0xFFFFFF, 0.50),
                accent: rgba(0, 1.0),
                on_accent: rgba(0, 1.0),
                hover: rgba(0xFFFFFF, 0.06),
                accent_rgb,
            }
        } else {
            Self {
                dark,
                background: rgba(0xF3F3F3, 1.0),
                card: rgba(0xFBFBFB, 1.0),
                border: rgba(0xE5E5E5, 1.0),
                control: rgba(0xFFFFFF, 1.0),
                control_hover: rgba(0xF6F6F6, 1.0),
                control_border: rgba(0xCFCFCF, 1.0),
                popup: rgba(0xFCFCFC, 1.0),
                text: rgba(0x1A1A1A, 1.0),
                secondary: rgba(0x000000, 0.64),
                faint: rgba(0x000000, 0.50),
                accent: rgba(0, 1.0),
                on_accent: rgba(0, 1.0),
                hover: rgba(0x000000, 0.045),
                accent_rgb,
            }
        };
        t.accent = readable(from_rgb(accent_rgb), t.card);
        let (black, white) = (rgba(0, 1.0), rgba(0xFFFFFF, 1.0));
        t.on_accent = if contrast(t.accent, black) > contrast(t.accent, white) { black } else { white };
        t
    }

    fn high_contrast() -> Self {
        let system = |index: SYS_COLOR_INDEX| {
            let v = unsafe { GetSysColor(index) };
            rgba((v & 0xFF) << 16 | (v & 0xFF00) | (v >> 16 & 0xFF), 1.0)
        };
        let (window, text, highlight) =
            (system(COLOR_WINDOW), system(COLOR_WINDOWTEXT), system(COLOR_HIGHLIGHT));
        let accent_rgb = [highlight.r, highlight.g, highlight.b].map(|v| (v * 255.0) as u8);
        let mut t = Self::new(luminance(window) < 0.2, accent_rgb);
        for surface in [&mut t.background, &mut t.card, &mut t.control, &mut t.control_hover, &mut t.popup] {
            *surface = window;
        }
        for line in [&mut t.border, &mut t.control_border, &mut t.text, &mut t.secondary, &mut t.faint] {
            *line = text;
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accent_color_stays_readable() {
        for dark in [false, true] {
            for accent in
                [[0, 120, 212], [255, 255, 0], [0, 0, 0], [255, 255, 255], [16, 16, 90], [120, 120, 120]]
            {
                let t = Theme::new(dark, accent);
                assert!(contrast(t.accent, t.card) >= 4.4, "{accent:?} dark {dark}");
                assert!(contrast(t.accent, t.on_accent) >= 4.4, "{accent:?} dark {dark}");
            }
        }
    }
}
