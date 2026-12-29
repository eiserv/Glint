//! The pages of the settings window.

use crate::dialogs;
use crate::gfx::{Align, Font, Rect};
use crate::library::Library;
use crate::preview::{Kind, Preview};
use crate::ui::{icon, id, Ui};
use glint_core::config::*;
use glint_core::pack::Pack;
use glint_core::CursorRole;
use glint_platform::store::Store;
use glint_platform::{autostart, ipc};
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Motion,
    Cursors,
    Text,
    Effects,
    Profiles,
    System,
}

impl Page {
    pub const ALL: [(Page, &'static str, &'static str); 6] = [
        (Page::Motion, icon::MOTION, "Motion"),
        (Page::Cursors, icon::CURSORS, "Cursors"),
        (Page::Text, icon::TEXT, "Text cursor"),
        (Page::Effects, icon::EFFECTS, "Effects"),
        (Page::Profiles, icon::PROFILES, "Profiles"),
        (Page::System, icon::SYSTEM, "System"),
    ];
}

const FPS: [(u32, &str); 7] = [
    (0, "Match display"),
    (30, "30 fps"),
    (60, "60 fps"),
    (90, "90 fps"),
    (120, "120 fps"),
    (144, "144 fps"),
    (240, "240 fps"),
];

pub struct App {
    pub ui: Ui,
    pub window: HWND,
    pub config: Config,
    pub store: Store,
    pub library: Library,
    pub preview: Preview,
    pub page: Page,
    /// Time of the last change that is not saved yet.
    pub changed: Option<f64>,
    pub status: isize,
    pub autostart: bool,
    pub expanded: Option<CursorRole>,
    pub name: Option<String>,
    pub apps: Vec<String>,
    /// The installed setup program, which also updates Glint.
    pub setup: Option<PathBuf>,
}

pub fn setup_path() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|p| p.with_file_name("glint-setup.exe")).filter(|p| p.is_file())
}

fn engine_path() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|p| p.with_file_name("glint.exe")).filter(|p| p.is_file())
}

/// A color choice with a picker that only appears for a custom color.
fn tint(
    ui: &mut Ui,
    label: &str,
    help: &str,
    options: &[(Tint, &str)],
    value: &mut Tint,
    color: &mut Rgb,
    color_end: Option<&mut Rgb>,
) -> bool {
    let row = ui.row(label, help);
    let names: Vec<_> = options.iter().map(|(_, n)| n.to_string()).collect();
    let selected = options.iter().position(|(t, _)| t == value).unwrap_or(0);
    let r = row.right_box(200.0, 32.0);
    let mut changed = false;
    if let Some(i) = ui.dropdown(id(("tint", label)), r, &names[selected], &names, Some(selected)) {
        *value = options[i].0;
        changed = true;
    }
    let swatch = |i: f32| Rect::new(r.x - 48.0 * i, r.y, 40.0, r.h);
    match (*value, color_end) {
        (Tint::Gradient, Some(end)) => {
            changed |= ui.color(id(("color", label)), swatch(2.0), color);
            changed |= ui.color(id(("end color", label)), swatch(1.0), end);
        }
        (Tint::Custom, _) => changed |= ui.color(id(("color", label)), swatch(1.0), color),
        _ => {}
    }
    changed
}

/// A row that records a global shortcut.
fn shortcut(ui: &mut Ui, label: &str, help: &str, value: &mut Option<Hotkey>) -> bool {
    let row = ui.row(label, help);
    let text = value.map_or("None".into(), |h| {
        let parts =
            [(Hotkey::CTRL, "Ctrl"), (Hotkey::ALT, "Alt"), (Hotkey::SHIFT, "Shift"), (Hotkey::WIN, "Win")];
        let mut names: Vec<_> =
            parts.iter().filter(|(m, _)| h.modifiers & m != 0).map(|(_, n)| n.to_string()).collect();
        names.push(dialogs::key_name(h.key));
        names.join(" + ")
    });
    let r = row.right_box(200.0, 32.0);
    let before = *value;
    if let Some(key) = ui.key_field(id(("shortcut", label)), r, &text) {
        let modifiers = dialogs::held_modifiers();
        // A lone key would no longer reach any other application.
        if modifiers & !Hotkey::SHIFT != 0 {
            *value = Some(Hotkey { modifiers, key: key.0 as u32 });
        }
    }
    let clear = Rect::new(r.x - 40.0, r.y, 32.0, 32.0);
    if value.is_some() && ui.icon_button(id(("clear shortcut", label)), clear, icon::DELETE) {
        *value = None;
    }
    *value != before
}

const EFFECT_TINTS: [(Tint, &str); 2] = [(Tint::Accent, "Accent color"), (Tint::Custom, "Custom")];

impl App {
    /// Draws the whole window.
    pub fn frame(&mut self) -> windows::core::Result<()> {
        self.ui.begin();
        self.library.begin_frame();
        let (w, h) = self.ui.size;
        let nav = 212.0;
        for (i, (page, glyph, label)) in Page::ALL.into_iter().enumerate() {
            let r = Rect::new(8.0, 12.0 + i as f32 * 40.0, nav - 16.0, 36.0);
            if self.ui.navigation(r, glyph, label, self.page == page) && self.page != page {
                self.page = page;
                self.expanded = None;
                self.ui.scroll_to_top();
            }
        }
        self.footer(Rect::new(8.0, h - 100.0, nav - 16.0, 92.0));

        let title = Page::ALL.iter().find(|p| p.0 == self.page).map_or("", |p| p.2);
        let column = (w - nav - 48.0).min(860.0);
        let heading = Rect::new(nav + 24.0, 10.0, column, 44.0);
        let theme = self.ui.theme;
        self.ui.gfx.text(title, heading, Font::Title, Align::Left, theme.text);
        if !matches!(self.page, Page::Profiles | Page::System) {
            self.profile_switch(heading);
        }

        let mut top = 62.0;
        let kind = match self.page {
            Page::Motion => Some(Kind::Motion),
            Page::Text => Some(Kind::Caret),
            Page::Effects => Some(Kind::Effects),
            _ => None,
        };
        if let Some(kind) = kind {
            // Small windows keep most of their height for the settings.
            let area = Rect::new(nav + 24.0, top, column, (h * 0.27).clamp(130.0, 210.0));
            let profile = self.config.active().clone();
            let now = self.ui.now();
            self.preview.draw(&mut self.ui.gfx, &theme, &self.store, kind, &profile, area, now)?;
            top += area.h + 6.0;
        }
        self.ui.begin_page(Rect::new(nav, top, w - nav, h - top));
        let changed = match self.page {
            Page::Motion => self.motion(),
            Page::Cursors => self.cursors(),
            Page::Text => self.text(),
            Page::Effects => self.effects(),
            Page::Profiles => self.profiles(),
            Page::System => self.system(),
        };
        self.ui.end_page();
        if changed {
            self.changed = Some(self.ui.now());
            // Parts of the frame were drawn before the change.
            self.ui.animate = true;
        }
        self.ui.animate |= self.library.pending;
        self.ui.end()
    }

    /// Whether the current page contains a moving preview.
    pub fn has_preview(&self) -> bool {
        matches!(self.page, Page::Motion | Page::Text | Page::Effects)
    }

    /// Writes changes to disk and tells the engine. Slider movement is bundled.
    pub fn save(&mut self) {
        if self.changed.take().is_some() {
            self.config.sanitize();
            match self.store.save(&self.config) {
                Ok(()) => drop(ipc::post(ipc::RELOAD)),
                Err(e) => dialogs::error(self.window, "The settings could not be saved", &e.to_string()),
            }
        }
    }

    pub fn reload_library(&mut self) {
        self.library = Library::new(&self.store);
    }

    fn footer(&mut self, r: Rect) {
        let theme = self.ui.theme;
        let running = self.status & ipc::STATUS_RUNNING != 0;
        let paused = self.status & ipc::STATUS_PAUSED != 0;
        let (text, glyph) = match (running, paused) {
            (false, _) => ("Not running", icon::PLAY),
            (_, true) => ("Paused", icon::PLAY),
            _ => ("Active", icon::PAUSE),
        };
        let line = Rect::new(r.x, r.bottom() - 40.0, r.w, 36.0);
        let dot = if running && !paused { theme.accent } else { theme.faint };
        self.ui.gfx.circle((line.x + 22.0, line.y + 18.0), 4.0, dot);
        let label = Rect::new(line.x + 44.0, line.y, 100.0, line.h);
        self.ui.gfx.text(text, label, Font::Body, Align::Left, theme.secondary);
        if self.ui.icon_button(id("power"), line.right_box(36.0, 36.0), glyph) {
            if running {
                ipc::post(ipc::TOGGLE_PAUSE);
                self.status ^= ipc::STATUS_PAUSED;
            } else if let Some(engine) = engine_path() {
                let _ = std::process::Command::new(engine).arg("--background").spawn();
                self.status = ipc::STATUS_RUNNING;
            }
        }
    }

    fn profile_switch(&mut self, heading: Rect) {
        let names: Vec<_> = self.config.profiles.iter().map(|p| p.name.clone()).collect();
        if names.len() < 2 {
            return;
        }
        let selected = names.iter().position(|n| *n == self.config.active_profile);
        let r = heading.right_box(180.0, 32.0);
        let text = self.config.active_profile.clone();
        if let Some(i) = self.ui.dropdown(id("profile switch"), r, &text, &names, selected) {
            self.config.active_profile = names[i].clone();
            self.changed = Some(self.ui.now());
        }
    }

    fn motion(&mut self) -> bool {
        let ui = &mut self.ui;
        let profile = self.config.active_mut();
        let m = &mut profile.motion;
        let mut c = false;
        ui.space(6.0);
        c |= ui.toggle("Motion blur", "", &mut m.enabled);
        if !m.enabled {
            return c;
        }
        let mut i = BlurStyle::ALL.iter().position(|s| *s == m.style).unwrap_or(0);
        if ui.choice("Style", "Silk is the smoothest: a trail that gets softer and fainter. Shutter smears the sharp cursor like a camera. Comet is a slim tail of light. Ink draws a pen stroke that gets finer with speed. Mist spreads and dissolves. Frame blend shows previous frames, as known from game clients. Echo leaves separate copies.",
            &["Silk", "Shutter", "Comet", "Ink", "Mist", "Frame blend", "Echo"], &mut i) {
            m.style = BlurStyle::ALL[i];
            c = true;
        }
        c |= ui.percent(
            "Intensity",
            "How dense the blur is. Slow and precise movement always stays clean.",
            &mut m.intensity,
        );
        c |= ui.slider(
            "Length",
            "The longest trail in pixels at 100% display scaling. Slower movement leaves a shorter one.",
            &mut m.length,
            20.0..=1200.0,
            10.0,
            |v| format!("{v:.0} px"),
        );
        c |= ui.percent("Opacity", "The strongest coverage the blur can reach.", &mut m.opacity);
        c |= ui.slider(
            "Afterglow",
            "How long a point of the trail stays visible after the pointer has passed it.",
            &mut m.persistence_ms,
            20.0..=600.0,
            5.0,
            |v| format!("{v:.0} ms"),
        );
        c |= ui.percent("Taper", "Narrows the trail towards its end.", &mut m.taper);
        c |= tint(
            ui,
            "Color",
            "Cursor colors look like a real motion blur. A single color or a gradient turns the blur into a light trail.",
            &[
                (Tint::Cursor, "Cursor"),
                (Tint::Accent, "Accent color"),
                (Tint::Custom, "Custom"),
                (Tint::Gradient, "Gradient"),
            ],
            &mut m.tint,
            &mut m.color,
            Some(&mut m.color_end),
        );

        ui.section("Animation");
        c |= ui.slider(
            "Speed",
            "Applies to all animations of this profile, including the text cursor and effects.",
            &mut profile.animation_speed,
            0.25..=3.0,
            0.05,
            |v| format!("{v:.2}x"),
        );
        let m = &mut profile.motion;
        let mut i = (m.interpolation == Interpolation::Smooth) as usize;
        if ui.segmented("Interpolation", "Smooth follows curves between the positions Windows reports. Linear connects them with straight lines.", &["Linear", "Smooth"], &mut i) {
            m.interpolation = [Interpolation::Linear, Interpolation::Smooth][i];
            c = true;
        }
        const AA: [Antialiasing; 3] = [Antialiasing::Off, Antialiasing::Standard, Antialiasing::High];
        let mut i = AA.iter().position(|a| *a == m.antialiasing).unwrap_or(1);
        if ui.segmented(
            "Edge smoothing",
            "The density of samples along the trail. High needs about twice the GPU time of Standard.",
            &["Off", "Standard", "High"],
            &mut i,
        ) {
            m.antialiasing = AA[i];
            c = true;
        }
        c |= ui.percent("Latency compensation", "Extends the blur in the direction of movement, because Windows shows overlays slightly later than the pointer. Lower it if the blur runs ahead of the pointer.", &mut m.prediction);
        c
    }

    fn cursors(&mut self) -> bool {
        let mut c = false;
        let accent = self.ui.theme.accent_rgb;
        let scale = self.ui.gfx.scale;
        let pixels = (32.0 * scale).round() as u32;

        let area = self.ui.area(0.0);
        let columns = ((area.w + 8.0) / 196.0).floor().max(1.0) as usize;
        let width = (area.w - 8.0 * (columns - 1) as f32) / columns as f32;
        let current = self.config.active().design.clone();
        let (mut section, mut column, mut line) = ("", 0, area);
        for i in 0..self.library.entries.len() {
            let entry = &self.library.entries[i];
            let (source, name, title) = (entry.source.clone(), entry.name.clone(), entry.section);
            if section != title {
                section = title;
                column = 0;
                self.ui.section(title);
            }
            if column == 0 {
                line = self.ui.area(92.0);
            }
            let r = Rect::new(line.x + column as f32 * (width + 8.0), line.y, width, 84.0);
            column = (column + 1) % columns;
            if r.bottom() < 0.0 || r.y > self.ui.size.1 {
                continue;
            }
            if self.ui.tile(id(("design", &source)), r, current == source) && current != source {
                self.config.active_mut().design = source.clone();
                c = true;
            }
            for (n, role) in [CursorRole::Arrow, CursorRole::Link, CursorRole::Text, CursorRole::Wait]
                .into_iter()
                .enumerate()
            {
                let image = self.library.thumbnail(&self.ui.gfx, &self.store, &source, role, pixels, accent);
                if let Some(image) = image {
                    let x = self.ui.gfx.snap(r.x + 12.0 + n as f32 * (width - 24.0 - 32.0) / 3.0);
                    self.ui.gfx.draw(&image, Rect::new(x, self.ui.gfx.snap(r.y + 12.0), 32.0, 32.0));
                }
            }
            let theme = self.ui.theme;
            let label = Rect::new(r.x + 12.0, r.bottom() - 32.0, r.w - 24.0, 24.0);
            self.ui.gfx.text(&name, label, Font::Small, Align::Left, theme.secondary);
        }

        self.ui.section("Pointer");
        c |= {
            let profile = self.config.active_mut();
            self.ui.slider("Pointer size", "Relative to the size chosen in the Windows accessibility settings. Affects cursors shown by Glint, not those of the Windows design.",
                &mut profile.size, 0.5..=4.0, 0.05, |v| format!("{:.0}%", v * 100.0))
        };
        let row = self.ui.row(
            "Cursor packs",
            "Imports .cur and .ani files from a zip archive, a folder or the .inf file of a cursor theme.",
        );
        let removable = current.starts_with("pack:");
        let labels: &[&str] = if removable { &["Remove", "Folder", "File"] } else { &["Folder", "File"] };
        if let Some(i) = self.ui.buttons("packs", row, labels) {
            match labels[i] {
                "Remove" => c |= self.remove_pack(&current),
                "Folder" => c |= dialogs::open_folder(self.window).is_some_and(|p| self.import_pack(&p)),
                _ => {
                    let filters = [("Cursor packs", "*.zip;*.inf")];
                    c |= dialogs::open_file(self.window, &filters).is_some_and(|p| self.import_pack(&p));
                }
            }
        }

        self.ui.section("Cursor types");
        for role in CursorRole::ALL {
            c |= self.role_row(role, pixels, accent);
        }
        c
    }

    fn role_row(&mut self, role: CursorRole, pixels: u32, accent: Rgb) -> bool {
        let mut c = false;
        let card = self.ui.card(52.0);
        let source = self.config.active().source_for(role).to_owned();
        if card.bottom() > 0.0 && card.y < self.ui.size.1 {
            if let Some(image) =
                self.library.thumbnail(&self.ui.gfx, &self.store, &source, role, pixels, accent)
            {
                let (x, y) = (self.ui.gfx.snap(card.x + 14.0), self.ui.gfx.snap(card.y + 10.0));
                self.ui.gfx.draw(&image, Rect::new(x, y, 32.0, 32.0));
            }
        }
        self.ui.label(card, 62.0, role.label(), "");
        let settings = self.config.active().roles.get(&role).cloned().unwrap_or_default();

        let inner = Rect::new(card.x, card.y, card.w - 16.0, card.h);
        let blur = inner.right_box(128.0, 32.0);
        let design = Rect::new(blur.x - 8.0 - 176.0, blur.y, 176.0, blur.h);

        let mut names = vec!["Profile design".to_string()];
        names.extend(self.library.entries.iter().map(|e| e.name.clone()));
        names.push("Import file...".into());
        let selected = settings
            .source
            .as_ref()
            .and_then(|s| self.library.entries.iter().position(|e| e.source == *s))
            .map_or(0, |i| i + 1);
        let text = settings.source.as_ref().map_or("Profile design", |s| self.library.name(s)).to_owned();
        if let Some(i) = self.ui.dropdown(id(("source", role)), design, &text, &names, Some(selected)) {
            if i == names.len() - 1 {
                c |= self.import_cursor(role);
            } else {
                let source = (i > 0).then(|| self.library.entries[i - 1].source.clone());
                self.config.active_mut().role_mut(role).source = source;
                c = true;
            }
        }

        let mode = match &settings.motion {
            None => 0,
            Some(m) if m.enabled => 1,
            Some(_) => 2,
        };
        let modes = ["Profile blur", "Custom blur", "No blur"].map(String::from);
        if let Some(i) = self.ui.dropdown(id(("blur", role)), blur, &modes[mode], &modes, Some(mode)) {
            let profile = self.config.active_mut();
            let base = MotionOverride::from(&profile.motion);
            profile.role_mut(role).motion = match i {
                0 => None,
                1 => Some(MotionOverride { enabled: true, ..base }),
                _ => Some(MotionOverride { enabled: false, ..base }),
            };
            self.expanded = (i == 1).then_some(role);
            return true;
        }
        if mode == 1 {
            if let Some(m) = self.config.active_mut().role_mut(role).motion.as_mut() {
                let name = |s: &str| format!("{}: {s}", role.label());
                let ui = &mut self.ui;
                c |= ui.percent(&name("Intensity"), "", &mut m.intensity);
                c |= ui.slider(&name("Length"), "", &mut m.length, 20.0..=1200.0, 10.0, |v| {
                    format!("{v:.0} px")
                });
                c |= ui.percent(&name("Opacity"), "", &mut m.opacity);
                c |= ui.slider(&name("Afterglow"), "", &mut m.persistence_ms, 20.0..=600.0, 5.0, |v| {
                    format!("{v:.0} ms")
                });
            }
        }
        c
    }

    fn add_pack(&mut self, pack: Result<Pack, String>) -> Option<String> {
        match pack.and_then(|p| self.store.add_pack(&p).map_err(|e| e.to_string())) {
            Ok(id) => {
                self.reload_library();
                Some(format!("pack:{id}"))
            }
            Err(e) => {
                dialogs::error(self.window, "The import failed", &e);
                None
            }
        }
    }

    fn import_pack(&mut self, path: &std::path::Path) -> bool {
        let source = self.add_pack(Store::read_pack(path));
        source.map(|s| self.config.active_mut().design = s).is_some()
    }

    fn import_cursor(&mut self, role: CursorRole) -> bool {
        let Some(path) = dialogs::open_file(self.window, &[("Cursors", "*.cur;*.ani")]) else { return false };
        let source = self.add_pack(Store::read_cursor(&path, role));
        source.map(|s| self.config.active_mut().role_mut(role).source = Some(s)).is_some()
    }

    fn remove_pack(&mut self, source: &str) -> bool {
        let text = "Profiles that use this pack show the default design instead.";
        if !dialogs::confirm(self.window, "Remove this cursor pack?", text, "Remove") {
            return false;
        }
        for profile in &mut self.config.profiles {
            if profile.design == source {
                profile.design = Profile::default().design;
            }
            for role in profile.roles.values_mut().filter(|r| r.source.as_deref() == Some(source)) {
                role.source = None;
            }
        }
        self.store.remove_pack(source.trim_start_matches("pack:"));
        self.reload_library();
        true
    }

    fn text(&mut self) -> bool {
        let ui = &mut self.ui;
        let t = &mut self.config.active_mut().caret;
        let mut c = false;
        ui.space(6.0);
        c |= ui.toggle("Animated text cursor", "Attaches a trail to the caret that stretches, bends and snaps back. The caret of the application itself is never delayed.", &mut t.enabled);
        if !t.enabled {
            return c;
        }
        c |= ui.percent("Stiffness", "How quickly the trail catches up with the caret.", &mut t.stiffness);
        c |= ui.percent("Trail length", "How far the tip lags behind the caret.", &mut t.trail);
        c |= ui.percent(
            "Elasticity",
            "How much the trail swings when the caret stops or turns.",
            &mut t.elasticity,
        );
        c |= ui.percent("Opacity", "", &mut t.opacity);
        c |= ui.percent("Edge softness", "Blurs the edges of the trail towards its tip.", &mut t.blur);
        c |= tint(
            ui,
            "Color",
            "Automatic uses a light trail in dark text fields and a dark one in light text fields.",
            &[(Tint::Cursor, "Automatic"), (Tint::Accent, "Accent color"), (Tint::Custom, "Custom")],
            &mut t.tint,
            &mut t.color,
            None,
        );
        c |= ui.toggle(
            "Animate while typing",
            "Includes steps from one character to the next. Without it, only larger jumps are animated.",
            &mut t.while_typing,
        );
        c |= ui.toggle("Extended app support", "Also asks applications that do not announce their caret, such as Windows Terminal. This uses the accessibility interface, which can slow down browsers and editors a little.", &mut t.extended_support);
        c
    }

    fn effects(&mut self) -> bool {
        let ui = &mut self.ui;
        let e = &mut self.config.active_mut().effects;
        let mut c = false;
        ui.space(6.0);
        c |= ui.toggle(
            "Shake to find",
            "Enlarges the pointer while you move it quickly from side to side.",
            &mut e.shake,
        );
        if e.shake {
            c |= ui.slider("Enlarged size", "", &mut e.shake_scale, 1.5..=6.0, 0.1, |v| format!("{v:.1}x"));
            c |= ui.percent(
                "Sensitivity",
                "Higher values react to shorter and fewer movements.",
                &mut e.shake_sensitivity,
            );
        }
        c |= ui.toggle("Click animation", "Shows a short animation at every click.", &mut e.click);
        if e.click {
            let mut i = ClickStyle::ALL.iter().position(|s| *s == e.click_style).unwrap_or(0);
            if ui.segmented("Click style", "", &["Ring", "Ripple", "Burst"], &mut i) {
                e.click_style = ClickStyle::ALL[i];
                c = true;
            }
            c |= ui.slider("Click size", "", &mut e.click_size, 8.0..=80.0, 1.0, |v| format!("{v:.0} px"));
            c |= tint(ui, "Click color", "", &EFFECT_TINTS, &mut e.click_tint, &mut e.click_color, None);
        }
        c |= ui.toggle(
            "Sparks",
            "Small lights fall off the pointer while it moves quickly. They pause in power saving mode.",
            &mut e.sparks,
        );
        if e.sparks {
            c |= ui.percent("Amount of sparks", "", &mut e.sparks_amount);
            c |= tint(ui, "Spark color", "", &EFFECT_TINTS, &mut e.sparks_tint, &mut e.sparks_color, None);
        }
        c |= ui.toggle(
            "Glow",
            "A soft light around the pointer. It stays visible at rest and pauses in power saving mode.",
            &mut e.glow,
        );
        if e.glow {
            c |= ui.slider("Glow size", "", &mut e.glow_size, 12.0..=120.0, 1.0, |v| format!("{v:.0} px"));
            c |= ui.percent("Glow strength", "", &mut e.glow_strength);
            c |= tint(ui, "Glow color", "", &EFFECT_TINTS, &mut e.glow_tint, &mut e.glow_color, None);
        }
        c
    }

    fn profiles(&mut self) -> bool {
        let mut c = false;
        self.ui.space(6.0);
        let theme = self.ui.theme;
        for i in 0..self.config.profiles.len() {
            let name = self.config.profiles[i].name.clone();
            let active = name == self.config.active_profile;
            let r = self.ui.area(47.0);
            let r = Rect::new(r.x, r.y, r.w, 44.0);
            if self.ui.tile(id(("profile", i)), r, active) && !active {
                self.config.active_profile = name.clone();
                self.name = None;
                c = true;
            }
            let text = Rect::new(r.x + 16.0, r.y, r.w - 60.0, r.h);
            self.ui.gfx.text(&name, text, Font::Body, Align::Left, theme.text);
            if active {
                let check = Rect::new(r.right() - 40.0, r.y, 24.0, r.h);
                self.ui.gfx.text(icon::CHECK, check, Font::Icon, Align::Center, theme.accent);
            }
        }
        self.ui.space(6.0);
        let row = self.ui.row("Name", "");
        let key = id("profile name");
        let mut name = self.name.clone().unwrap_or_else(|| self.config.active_profile.clone());
        if self.ui.text_field(key, row.right_box(260.0, 32.0), &mut name, 48) {
            self.name = Some(name);
        }
        if !self.ui.is_focused(key) {
            if let Some(name) = self.name.take() {
                self.config.rename_active(&name);
                c = true;
            }
        }
        let row = self
            .ui
            .row("Manage", "Exported profiles contain all settings and imported cursors in a single file.");
        let labels = ["New", "Duplicate", "Import", "Export", "Delete"];
        let labels = if self.config.profiles.len() > 1 { &labels[..] } else { &labels[..4] };
        if let Some(i) = self.ui.buttons("profiles", row, labels) {
            c |= self.manage_profile(i);
        }

        self.ui.section("Applications");
        let row = self.ui.row(
            "Add application",
            "Uses another profile, pauses all effects or keeps them in games and full screen while the application is in the foreground.",
        );
        let mut items = self.apps.clone();
        items.push("Browse...".into());
        if let Some(i) = self.ui.dropdown(id("add app"), row.right_box(200.0, 32.0), "Choose", &items, None) {
            let exe = match self.apps.get(i) {
                Some(exe) => Some(exe.clone()),
                None => dialogs::open_file(self.window, &[("Applications", "*.exe")])
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())),
            };
            if let Some(exe) = exe.filter(|e| self.config.rule_for(e).is_none()) {
                self.config.app_rules.push(AppRule { exe, action: AppAction::Pause });
                c = true;
            }
        }
        let names: Vec<_> = self.config.profiles.iter().map(|p| p.name.clone()).collect();
        let mut actions = vec!["Pause effects".to_string(), "Always show effects".to_string()];
        actions.extend(names.iter().map(|n| format!("Profile: {n}")));
        let mut remove = None;
        for (i, rule) in self.config.app_rules.iter_mut().enumerate() {
            let row = self.ui.row(&rule.exe, "");
            if self.ui.icon_button(id(("remove rule", &rule.exe)), row.right_box(32.0, 32.0), icon::DELETE) {
                remove = Some(i);
            }
            let selected = match &rule.action {
                AppAction::Pause => 0,
                AppAction::Show => 1,
                AppAction::Profile(name) => names.iter().position(|n| n == name).map_or(0, |i| i + 2),
            };
            let r = row.right_box(200.0, 32.0);
            let r = Rect::new(r.x - 40.0, r.y, r.w, r.h);
            if let Some(i) =
                self.ui.dropdown(id(("rule", &rule.exe)), r, &actions[selected], &actions, Some(selected))
            {
                rule.action = match i {
                    0 => AppAction::Pause,
                    1 => AppAction::Show,
                    _ => AppAction::Profile(names[i - 2].clone()),
                };
                c = true;
            }
        }
        if let Some(i) = remove {
            self.config.app_rules.remove(i);
            c = true;
        }
        c
    }

    fn manage_profile(&mut self, action: usize) -> bool {
        const FILTER: [(&str, &str); 1] = [("Glint profile", "*.glintprofile")];
        self.name = None;
        match action {
            0 => self.config.add_profile(Profile { name: "Profile".into(), ..Default::default() }).is_some(),
            1 => self.config.add_profile(self.config.active().clone()).is_some(),
            2 => {
                let Some(path) = dialogs::open_file(self.window, &FILTER) else { return false };
                match self.store.import_profile(&path) {
                    Ok(profile) => {
                        self.reload_library();
                        self.config.add_profile(profile).is_some()
                    }
                    Err(e) => {
                        dialogs::error(self.window, "The import failed", &e);
                        false
                    }
                }
            }
            3 => {
                let name = self.config.active_profile.clone();
                if let Some(path) = dialogs::save_file(self.window, &name, "glintprofile", &FILTER) {
                    if let Err(e) = self.store.export_profile(self.config.active(), &path) {
                        dialogs::error(self.window, "The export failed", &e);
                    }
                }
                false
            }
            _ => {
                let title = format!("Delete the profile \"{}\"?", self.config.active_profile);
                let delete = dialogs::confirm(self.window, &title, "This cannot be undone.", "Delete");
                if delete {
                    self.config.delete_active();
                }
                delete
            }
        }
    }

    fn system(&mut self) -> bool {
        let mut c = false;
        let ui = &mut self.ui;
        let g = &mut self.config.general;
        ui.space(6.0);
        if ui.toggle("Start with Windows", "", &mut self.autostart) {
            autostart::set(engine_path().filter(|_| self.autostart).as_deref());
            self.autostart = autostart::is_enabled();
        }
        c |= shortcut(
            ui,
            "Pause shortcut",
            "Turns all effects off and on again from anywhere. Your cursor design stays.",
            &mut g.hotkey,
        );
        c |= shortcut(
            ui,
            "Find pointer shortcut",
            "Lets rings close in on the pointer, even if it is hidden after typing.",
            &mut g.find_hotkey,
        );

        ui.section("Pause automatically");
        const GAMES: [GamePause; 3] = [GamePause::PointerHidden, GamePause::Always, GamePause::Never];
        let mut i = GAMES.iter().position(|p| *p == g.games).unwrap_or(0);
        if ui.choice(
            "In games",
            "Strategy and building games are played with the pointer and keep the effects. Games that hide it to look around pause them, which lets Windows show those games without a detour.",
            &["If pointer is hidden", "Always", "Never"],
            &mut i,
        ) {
            g.games = GAMES[i];
            c = true;
        }
        c |= ui.toggle(
            "In other full screen applications",
            "Includes videos and presentations. A full screen game that neither confines nor hides the pointer counts as well, add it under Profiles to keep its effects.",
            &mut g.pause_in_fullscreen,
        );
        c |= ui.toggle(
            "When Windows animations are off",
            "Follows the animation effects switch in the Windows accessibility settings.",
            &mut g.respect_reduced_motion,
        );

        ui.section("Keep awake");
        let a = &mut g.awake;
        c |= ui.toggle("Keep awake", "Keeps the computer and the display on, and shows you as present in chat applications while nobody uses the mouse or keyboard. Stops when you lock the computer or the battery saver starts. Also available in the menu next to the clock.", &mut a.enabled);
        if a.enabled {
            c |= ui.toggle("Move the pointer", "Moves the pointer a few pixels and back. It waits during games, videos, presentations and open menus.", &mut a.move_pointer);
            c |= ui.toggle("Click", "Clicks on a tiny invisible window that Glint puts below the pointer for a moment. The click never reaches another application, and there is none if anything covers that window.", &mut a.click);
        }
        if a.enabled && (a.move_pointer || a.click) {
            let mut minutes = a.after_s as f32 / 60.0;
            if ui.slider(
                "Start after",
                "Time without any input before Glint acts.",
                &mut minutes,
                0.5..=30.0,
                0.5,
                |v| format!("{v:.1} min"),
            ) {
                a.after_s = (minutes * 60.0).round() as u32;
                c = true;
            }
            let mut seconds = a.interval_s as f32;
            if ui.slider(
                "Repeat every",
                "Most chat applications show you as away after five minutes.",
                &mut seconds,
                10.0..=600.0,
                10.0,
                |v| format!("{v:.0} s"),
            ) {
                a.interval_s = seconds.round() as u32;
                c = true;
            }
        }

        ui.section("Performance");
        let options: Vec<_> = FPS.iter().map(|(_, name)| *name).collect();
        let mut i = FPS.iter().position(|(fps, _)| *fps == g.max_fps).unwrap_or(0);
        if ui.choice(
            "Frame rate limit",
            "Match display follows the refresh rate of the screen the pointer is on.",
            &options,
            &mut i,
        ) {
            g.max_fps = FPS[i].0;
            c = true;
        }
        c |= ui.toggle(
            "Adaptive frame rate",
            "Draws slow movement at half the frame rate. Nothing is drawn while the pointer rests.",
            &mut g.adaptive_fps,
        );
        const POWER: [PowerSaving; 3] = [PowerSaving::Off, PowerSaving::BatterySaver, PowerSaving::OnBattery];
        let mut i = POWER.iter().position(|p| *p == g.power_saving).unwrap_or(1);
        if ui.choice(
            "Power saving",
            "Limits effects to 60 fps and turns off glow and sparks.",
            &["Never", "With battery saver", "On battery"],
            &mut i,
        ) {
            g.power_saving = POWER[i];
            c = true;
        }

        ui.section("Privacy");
        c |= ui.toggle("Hide effects in recordings", "Keeps the effects out of screenshots, recordings and screen sharing. The pointer itself is not affected.", &mut g.hide_from_capture);

        // The portable version is updated by hand.
        if let Some(setup) = &self.setup {
            ui.section("Updates");
            c |= ui.toggle("Install updates automatically", "Asks GitHub once a day for a new version. Glint restarts in the background for an update, but never while effects are paused or this window is open. Nothing else is sent.", &mut g.auto_update);
            let row = ui.row("New version", "");
            if ui.buttons("update", row, &["Check now"]).is_some() {
                let _ = std::process::Command::new(setup).args(["--update", "--interactive"]).spawn();
            }
        }

        ui.section("Reset");
        let row = ui.row("All settings", "Restores the defaults and removes your profiles and application rules. Imported cursor packs are kept.");
        if ui.buttons("reset", row, &["Reset"]).is_some() {
            let text = "All profiles and application rules will be removed. This cannot be undone.";
            if dialogs::confirm(self.window, "Reset all settings?", text, "Reset") {
                self.config = Config::default();
                self.name = None;
                c = true;
            }
        }
        self.ui.space(10.0);
        let theme = self.ui.theme;
        let r = self.ui.area(24.0);
        self.ui.gfx.text(
            concat!("Glint ", env!("CARGO_PKG_VERSION")),
            r,
            Font::Small,
            Align::Left,
            theme.faint,
        );
        c
    }
}
