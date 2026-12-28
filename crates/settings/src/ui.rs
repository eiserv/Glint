//! A small immediate mode toolkit. Widgets lay themselves out, react to input and draw in one call,
//! so there is no widget tree to keep in sync with the configuration.

use crate::gfx::{Align, Font, Gfx, Rect};
use crate::theme::{from_rgb, rgba, Theme};
use glint_core::config::Rgb;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub type Id = u64;

pub fn id(value: impl Hash) -> Id {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub mod icon {
    pub const HELP: &str = "?";
    pub const CHEVRON: &str = "\u{E70D}";
    pub const CHECK: &str = "\u{E73E}";
    pub const DELETE: &str = "\u{E74D}";
    pub const MOTION: &str = "\u{E7C9}";
    pub const CURSORS: &str = "\u{E771}";
    pub const TEXT: &str = "\u{E8D2}";
    pub const EFFECTS: &str = "\u{E945}";
    pub const PROFILES: &str = "\u{E77B}";
    pub const SYSTEM: &str = "\u{E713}";
    pub const PAUSE: &str = "\u{E769}";
    pub const PLAY: &str = "\u{E768}";
}

const ROW: f32 = 52.0;
const GAP: f32 = 3.0;
const PAD: f32 = 16.0;
const RADIUS: f32 = 5.0;
const CONTROL: f32 = 32.0;
const POPUP_ITEM: f32 = 34.0;

/// Input collected since the last frame.
#[derive(Default)]
pub struct Input {
    pub mouse: (f32, f32),
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub wheel: f32,
    pub keys: Vec<VIRTUAL_KEY>,
    pub text: String,
    pub shift: bool,
}

impl Input {
    fn take(&mut self, key: VIRTUAL_KEY) -> bool {
        let found = self.keys.iter().position(|k| *k == key);
        found.map(|i| self.keys.remove(i)).is_some()
    }
}

enum Popup {
    List { id: Id, anchor: Rect, items: Vec<String>, selected: Option<usize>, highlight: usize, scroll: f32 },
    Color { id: Id, anchor: Rect, hsv: [f32; 3] },
}

impl Popup {
    fn id(&self) -> Id {
        match self {
            Popup::List { id, .. } | Popup::Color { id, .. } => *id,
        }
    }
}

struct Tip {
    text: String,
    anchor: Rect,
}

pub struct Ui {
    pub gfx: Gfx,
    pub theme: Theme,
    pub input: Input,
    pub size: (f32, f32),
    /// The pointer should look like a hand.
    pub hand: bool,
    /// Another frame is needed soon.
    pub animate: bool,

    start: Instant,
    dt: f32,
    last: f64,
    eased: HashMap<Id, f32>,
    active: Option<Id>,
    focus: Option<Id>,
    focus_visible: bool,
    order: Vec<(Id, Rect)>,
    popup: Option<Popup>,
    popup_area: Rect,
    chosen: Option<(Id, usize)>,
    picked: Option<(Id, Rgb)>,
    tip: Option<Tip>,
    tip_id: Option<Id>,
    tip_since: f64,

    viewport: Rect,
    column: Rect,
    y: f32,
    scroll: f32,
    scroll_target: f32,
    content: f32,
    in_popup: bool,
}

impl Ui {
    pub fn new(gfx: Gfx, theme: Theme) -> Self {
        Self {
            gfx,
            theme,
            input: Input::default(),
            size: (0.0, 0.0),
            hand: false,
            animate: false,
            start: Instant::now(),
            dt: 0.0,
            last: 0.0,
            eased: HashMap::new(),
            active: None,
            focus: None,
            focus_visible: false,
            order: Vec::new(),
            popup: None,
            popup_area: Rect::default(),
            chosen: None,
            picked: None,
            tip: None,
            tip_id: None,
            tip_since: 0.0,
            viewport: Rect::default(),
            column: Rect::default(),
            y: 0.0,
            scroll: 0.0,
            scroll_target: 0.0,
            content: 0.0,
            in_popup: false,
        }
    }

    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    pub fn is_focused(&self, id: Id) -> bool {
        self.focus == Some(id)
    }

    pub fn begin(&mut self) {
        let now = self.now();
        self.dt = (now - self.last).clamp(0.0, 0.05) as f32;
        self.last = now;
        self.hand = false;
        self.animate = false;
        self.tip = None;
        self.viewport = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        if self.input.pressed {
            self.focus_visible = false;
            let outside = !self.popup_area.contains(self.input.mouse);
            if self.popup.is_some() && outside {
                self.popup = None;
                // The click only closes the popup, as in every other Windows menu.
                self.input.pressed = false;
                self.input.down = false;
            }
        }
        if self.popup.is_none() && self.input.take(VK_TAB) {
            self.move_focus(!self.input.shift);
        }
        self.order.clear();
        self.gfx.begin(self.theme.background);
    }

    fn move_focus(&mut self, forward: bool) {
        self.focus_visible = true;
        let count = self.order.len();
        if count == 0 {
            return;
        }
        let at = self.focus.and_then(|f| self.order.iter().position(|(id, _)| *id == f));
        let next = match (at, forward) {
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        };
        let (id, rect) = self.order[next];
        self.focus = Some(id);
        // Brings the widget into view. Only the scrolled column is wider than the navigation.
        if rect.x >= self.column.x {
            if rect.y < self.viewport_top() {
                self.scroll_target += rect.y - self.viewport_top() - 20.0;
            } else if rect.bottom() > self.size.1 {
                self.scroll_target += rect.bottom() - self.size.1 + 20.0;
            }
        }
    }

    fn viewport_top(&self) -> f32 {
        self.column.y
    }

    pub fn end(&mut self) -> windows::core::Result<()> {
        self.draw_popup();
        self.draw_tip();
        let result = self.gfx.end();
        if !self.input.down {
            self.active = None;
        }
        self.input.pressed = false;
        self.input.released = false;
        self.input.wheel = 0.0;
        self.input.keys.clear();
        self.input.text.clear();
        result
    }

    // Interaction

    pub fn hovered(&self, r: Rect) -> bool {
        r.contains(self.input.mouse)
            && self.viewport.contains(self.input.mouse)
            && (self.in_popup || self.popup.is_none() || !self.popup_area.contains(self.input.mouse))
            && (self.in_popup || self.popup.is_none())
    }

    /// Registers a clickable area. Returns whether it is hovered and whether it was activated.
    fn clickable(&mut self, id: Id, r: Rect, radius: f32) -> (bool, bool) {
        let hovered = self.hovered(r);
        self.order.push((id, r));
        if hovered {
            self.hand = true;
            if self.input.pressed {
                self.active = Some(id);
                self.focus = Some(id);
            }
        }
        let mut clicked = hovered && self.input.released && self.active == Some(id);
        if self.focus == Some(id) && self.popup.is_none() {
            clicked |= self.input.take(VK_SPACE) || self.input.take(VK_RETURN);
            if self.focus_visible {
                self.gfx.stroke(r.inset(-3.0), radius + 3.0, 2.0, self.theme.text);
            }
        }
        (hovered, clicked)
    }

    fn ease(&mut self, id: Id, target: f32, rate: f32) -> f32 {
        let value = self.eased.entry(id).or_insert(target);
        *value += (target - *value) * (1.0 - (-rate * self.dt).exp());
        if (target - *value).abs() < 0.005 {
            *value = target;
        } else {
            self.animate = true;
        }
        *value
    }

    // Layout

    /// Starts the scrolled column of a page.
    pub fn begin_page(&mut self, area: Rect) {
        let limit = (self.content - area.h).max(0.0);
        if self.popup.is_none() && area.contains(self.input.mouse) {
            self.scroll_target -= self.input.wheel * 90.0;
        }
        self.scroll_target = self.scroll_target.clamp(0.0, limit);
        self.scroll += (self.scroll_target - self.scroll) * (1.0 - (-22.0 * self.dt).exp());
        if (self.scroll - self.scroll_target).abs() < 0.4 {
            self.scroll = self.scroll_target;
        } else {
            self.animate = true;
        }
        self.viewport = area;
        self.gfx.push_clip(area);
        // Lines stay readable on wide windows.
        let width = (area.w - 48.0).min(860.0);
        self.column = Rect::new(area.x + 24.0, area.y, width, area.h);
        self.y = area.y - self.gfx.snap(self.scroll) + 4.0;
    }

    pub fn end_page(&mut self) {
        let area = self.viewport;
        self.content = self.y - area.y + self.scroll + 28.0;
        self.gfx.pop_clip();
        if self.content > area.h + 1.0 {
            let track = area.h - 12.0;
            let height = (area.h / self.content * track).max(32.0);
            let at = self.scroll / (self.content - area.h).max(1.0) * (track - height);
            let hovered = Rect::new(area.right() - 14.0, area.y, 14.0, area.h).contains(self.input.mouse);
            let id = id("scrollbar");
            if hovered && self.input.pressed && self.popup.is_none() {
                self.active = Some(id);
            }
            if self.active == Some(id) {
                let t = (self.input.mouse.1 - area.y - 6.0 - height / 2.0) / (track - height).max(1.0);
                self.scroll_target = t.clamp(0.0, 1.0) * (self.content - area.h);
            }
            let width = self.ease(id, if hovered || self.active == Some(id) { 6.0 } else { 2.5 }, 20.0);
            let bar = Rect::new(area.right() - width - 4.0, area.y + 6.0 + at, width, height);
            self.gfx.fill(bar, width / 2.0, self.theme.faint);
        }
        self.viewport = Rect::new(0.0, 0.0, self.size.0, self.size.1);
    }

    pub fn scroll_to_top(&mut self) {
        self.scroll = 0.0;
        self.scroll_target = 0.0;
    }

    pub fn space(&mut self, height: f32) {
        self.y += height;
    }

    pub fn section(&mut self, title: &str) {
        self.y += 14.0;
        let r = Rect::new(self.column.x + 2.0, self.y, self.column.w, 24.0);
        self.gfx.text(title, r, Font::Strong, Align::Left, self.theme.text);
        self.y += 30.0;
    }

    /// Reserves a card across the column.
    pub fn card(&mut self, height: f32) -> Rect {
        let r = Rect::new(self.column.x, self.y, self.column.w, height);
        self.y += height + GAP;
        self.gfx.fill(r, RADIUS, self.theme.card);
        self.gfx.stroke(r, RADIUS, 1.0, self.theme.border);
        r
    }

    /// Reserves space across the column without drawing anything.
    pub fn area(&mut self, height: f32) -> Rect {
        let r = Rect::new(self.column.x, self.y, self.column.w, height);
        self.y += height;
        r
    }

    fn visible(&self, r: Rect) -> bool {
        r.bottom() > self.viewport.y && r.y < self.viewport.bottom()
    }

    /// A card with a label and an optional explanation. Returns the space left for a control.
    pub fn row(&mut self, label: &str, help: &str) -> Rect {
        let card = self.card(ROW);
        self.label(card, PAD, label, help);
        Rect::new(card.x + PAD, card.y, card.w - PAD * 2.0, card.h)
    }

    pub fn label(&mut self, card: Rect, indent: f32, label: &str, help: &str) {
        if !self.visible(card) {
            return;
        }
        let width = self.gfx.measure(label, Font::Body, 600.0).0;
        let r = Rect::new(card.x + indent, card.y, width + 2.0, card.h);
        self.gfx.text(label, r, Font::Body, Align::Left, self.theme.text);
        if !help.is_empty() {
            self.help((r.right() + 14.0, card.y + card.h / 2.0), label, help);
        }
    }

    /// The question mark that explains a setting on hover or keyboard focus.
    pub fn help(&mut self, center: (f32, f32), key: &str, text: &str) {
        let r = Rect::new(center.0 - 9.0, center.1 - 9.0, 18.0, 18.0);
        let id = id(("help", key));
        self.order.push((id, r));
        let focused = self.focus == Some(id) && self.focus_visible;
        let hovered = self.hovered(r);
        let color = if hovered || focused { self.theme.text } else { self.theme.faint };
        self.gfx.ring(center, 7.0, 1.0, color);
        let glyph = Rect::new(r.x, r.y - 0.5, r.w, r.h);
        self.gfx.text(icon::HELP, glyph, Font::Small, Align::Center, color);
        if hovered || focused {
            if self.tip_id != Some(id) {
                self.tip_id = Some(id);
                self.tip_since = self.last;
            }
            // A short delay keeps tooltips from flashing while the pointer passes by.
            if self.last - self.tip_since > 0.12 || focused {
                self.tip = Some(Tip { text: text.into(), anchor: r });
            } else {
                self.animate = true;
            }
        } else if self.tip_id == Some(id) {
            self.tip_id = None;
        }
    }

    // Controls

    pub fn toggle(&mut self, label: &str, help: &str, value: &mut bool) -> bool {
        let row = self.row(label, help);
        self.switch(id(("toggle", label)), row.right_box(40.0, 20.0), value)
    }

    fn switch(&mut self, id: Id, r: Rect, value: &mut bool) -> bool {
        let (hovered, clicked) = self.clickable(id, r, 10.0);
        if clicked {
            *value = !*value;
        }
        let t = self.ease(id, if *value { 1.0 } else { 0.0 }, 24.0);
        let word = if *value { "On" } else { "Off" };
        let text = Rect::new(r.x - 48.0, r.y - 6.0, 38.0, 32.0);
        self.gfx.text(word, text, Font::Body, Align::Right, self.theme.text);
        if t < 1.0 {
            let back = if hovered { self.theme.control_hover } else { self.theme.control };
            self.gfx.fill(r, 10.0, back);
            self.gfx.stroke(r, 10.0, 1.0, self.theme.faint);
        }
        if t > 0.0 {
            let mut color = self.theme.accent;
            color.a = t;
            self.gfx.fill(r, 10.0, color);
        }
        let knob = if *value { self.theme.on_accent } else { self.theme.secondary };
        let radius = if hovered { 7.0 } else { 6.0 };
        self.gfx.circle((r.x + 10.0 + 20.0 * t, r.y + 10.0), radius, knob);
        clicked
    }

    /// A slider with its value next to it. `step` applies to the arrow keys and to rounding.
    pub fn slider(
        &mut self,
        label: &str,
        help: &str,
        value: &mut f32,
        range: std::ops::RangeInclusive<f32>,
        step: f32,
        format: impl Fn(f32) -> String,
    ) -> bool {
        let row = self.row(label, help);
        let (min, max) = (*range.start(), *range.end());
        let id = id(("slider", label));
        let track = row.right_box(240.0f32.min(row.w * 0.42), 24.0);
        let hovered = self.hovered(track);
        self.order.push((id, track));
        let before = *value;
        if hovered {
            self.hand = true;
            if self.input.pressed {
                self.active = Some(id);
                self.focus = Some(id);
            }
        }
        let knob = 8.0;
        let span = track.w - knob * 2.0;
        if self.active == Some(id) {
            let t = ((self.input.mouse.0 - track.x - knob) / span).clamp(0.0, 1.0);
            *value = ((min + (max - min) * t) / step).round() * step;
            self.hand = true;
        }
        if self.focus == Some(id) && self.popup.is_none() {
            if self.input.take(VK_LEFT) || self.input.take(VK_DOWN) {
                *value = ((*value / step).round() - 1.0) * step;
            }
            if self.input.take(VK_RIGHT) || self.input.take(VK_UP) {
                *value = ((*value / step).round() + 1.0) * step;
            }
            if self.focus_visible {
                self.gfx.stroke(track.inset(-3.0), 6.0, 2.0, self.theme.text);
            }
        }
        *value = value.clamp(min, max);
        let t = (*value - min) / (max - min);
        let (y, x) = (track.y + track.h / 2.0, track.x + knob + span * t);
        self.gfx.fill(Rect::new(track.x + knob, y - 2.0, span, 4.0), 2.0, self.theme.control_border);
        self.gfx.fill(Rect::new(track.x + knob, y - 2.0, span * t, 4.0), 2.0, self.theme.accent);
        let radius = self.ease(id, if hovered || self.active == Some(id) { 6.0 } else { 4.5 }, 28.0);
        self.gfx.circle((x, y), 9.0, self.theme.control);
        self.gfx.ring((x, y), 9.0, 1.0, self.theme.control_border);
        self.gfx.circle((x, y), radius, self.theme.accent);
        let text = Rect::new(track.x - 82.0, row.y, 72.0, row.h);
        self.gfx.text(&format(*value), text, Font::Body, Align::Right, self.theme.secondary);
        *value != before
    }

    pub fn percent(&mut self, label: &str, help: &str, value: &mut f32) -> bool {
        self.slider(label, help, value, 0.0..=1.0, 0.01, |v| format!("{:.0}%", v * 100.0))
    }

    /// Mutually exclusive choices next to each other.
    pub fn segmented(&mut self, label: &str, help: &str, options: &[&str], selected: &mut usize) -> bool {
        let row = self.row(label, help);
        let widths: Vec<_> =
            options.iter().map(|o| self.gfx.measure(o, Font::Body, 300.0).0 + 26.0).collect();
        let r = row.right_box(widths.iter().sum::<f32>() + 4.0, CONTROL);
        self.gfx.fill(r, RADIUS, self.theme.control);
        self.gfx.stroke(r, RADIUS, 1.0, self.theme.control_border);
        let offset = |i: usize| widths[..i].iter().sum::<f32>();
        let x = self.ease(id(("slide", label)), offset(*selected), 26.0);
        let w = self.ease(id(("width", label)), widths[*selected], 26.0);
        self.gfx.fill(Rect::new(r.x + 2.0 + x, r.y + 2.0, w, r.h - 4.0), RADIUS - 1.0, self.theme.accent);
        let mut changed = false;
        for (i, option) in options.iter().enumerate() {
            let part = Rect::new(r.x + 2.0 + offset(i), r.y + 2.0, widths[i], r.h - 4.0);
            let (_, clicked) = self.clickable(id(("segment", label, i)), part, RADIUS - 1.0);
            if clicked && *selected != i {
                *selected = i;
                changed = true;
            }
            let color = if *selected == i { self.theme.on_accent } else { self.theme.text };
            self.gfx.text(option, part, Font::Body, Align::Center, color);
        }
        changed
    }

    /// A button that opens a list. Returns the chosen index.
    pub fn dropdown(
        &mut self,
        key: Id,
        r: Rect,
        text: &str,
        items: &[String],
        selected: Option<usize>,
    ) -> Option<usize> {
        let (hovered, clicked) = self.clickable(key, r, RADIUS);
        self.gfx.fill(r, RADIUS, if hovered { self.theme.control_hover } else { self.theme.control });
        self.gfx.stroke(r, RADIUS, 1.0, self.theme.control_border);
        let label = Rect::new(r.x + 11.0, r.y, r.w - 38.0, r.h);
        self.gfx.text(text, label, Font::Body, Align::Left, self.theme.text);
        let chevron = Rect::new(r.right() - 26.0, r.y, 16.0, r.h);
        self.gfx.text(icon::CHEVRON, chevron, Font::SmallIcon, Align::Center, self.theme.secondary);
        if clicked {
            self.popup = Some(Popup::List {
                id: key,
                anchor: r,
                items: items.to_vec(),
                selected,
                highlight: selected.unwrap_or(0),
                scroll: selected.map_or(0.0, |s| (s as f32 - 4.0).max(0.0) * POPUP_ITEM),
            });
            self.popup_area = Rect::default();
            self.animate = true;
        }
        match self.chosen {
            Some((id, index)) if id == key => {
                self.chosen = None;
                Some(index)
            }
            _ => None,
        }
    }

    pub fn choice(&mut self, label: &str, help: &str, options: &[&str], selected: &mut usize) -> bool {
        let row = self.row(label, help);
        let items: Vec<_> = options.iter().map(|o| o.to_string()).collect();
        let r = row.right_box(200.0, CONTROL);
        match self.dropdown(id(("choice", label)), r, options[*selected], &items, Some(*selected)) {
            Some(i) if i != *selected => {
                *selected = i;
                true
            }
            _ => false,
        }
    }

    pub fn button(&mut self, key: Id, r: Rect, text: &str, primary: bool) -> bool {
        let (hovered, clicked) = self.clickable(key, r, RADIUS);
        let back = match (primary, hovered) {
            (true, _) => self.theme.accent,
            (false, true) => self.theme.control_hover,
            (false, false) => self.theme.control,
        };
        self.gfx.fill(r, RADIUS, back);
        if primary {
            if hovered {
                self.gfx.fill(r, RADIUS, rgba(0xFFFFFF, 0.12));
            }
        } else {
            self.gfx.stroke(r, RADIUS, 1.0, self.theme.control_border);
        }
        let color = if primary { self.theme.on_accent } else { self.theme.text };
        self.gfx.text(text, r.inset(4.0), Font::Body, Align::Center, color);
        clicked
    }

    /// Places buttons from right to left and returns the index of the one that was clicked.
    pub fn buttons(&mut self, key: &str, row: Rect, labels: &[&str]) -> Option<usize> {
        let mut x = row.right();
        let mut result = None;
        for (i, label) in labels.iter().enumerate().rev() {
            let w = (self.gfx.measure(label, Font::Body, 300.0).0 + 28.0).max(80.0);
            x -= w;
            let r = Rect::new(x, row.y + (row.h - CONTROL) / 2.0, w, CONTROL);
            if self.button(id(("button", key, i)), r, label, false) {
                result = Some(i);
            }
            x -= 8.0;
        }
        result
    }

    pub fn icon_button(&mut self, key: Id, r: Rect, glyph: &str) -> bool {
        let (hovered, clicked) = self.clickable(key, r, RADIUS);
        if hovered {
            self.gfx.fill(r, RADIUS, self.theme.hover);
        }
        let color = if hovered { self.theme.text } else { self.theme.secondary };
        self.gfx.text(glyph, r, Font::Icon, Align::Center, color);
        clicked
    }

    /// A surface that can be selected as a whole.
    pub fn tile(&mut self, key: Id, r: Rect, selected: bool) -> bool {
        let (hovered, clicked) = self.clickable(key, r, RADIUS);
        self.gfx.fill(r, RADIUS, self.theme.card);
        if hovered {
            self.gfx.fill(r, RADIUS, self.theme.hover);
        }
        if selected {
            self.gfx.stroke(r, RADIUS, 2.0, self.theme.accent);
        } else {
            self.gfx.stroke(r, RADIUS, 1.0, self.theme.border);
        }
        clicked
    }

    pub fn navigation(&mut self, r: Rect, glyph: &str, label: &str, selected: bool) -> bool {
        let (hovered, clicked) = self.clickable(id(("nav", label)), r, RADIUS);
        if selected || hovered {
            self.gfx.fill(r, RADIUS, self.theme.hover);
        }
        let t = self.ease(id(("nav bar", label)), if selected { 1.0 } else { 0.0 }, 24.0);
        if t > 0.0 {
            let h = 16.0 * t;
            self.gfx.fill(Rect::new(r.x, r.y + (r.h - h) / 2.0, 3.0, h), 1.5, self.theme.accent);
        }
        self.gfx.text(
            glyph,
            Rect::new(r.x + 12.0, r.y, 20.0, r.h),
            Font::Icon,
            Align::Center,
            self.theme.text,
        );
        let text = Rect::new(r.x + 44.0, r.y, r.w - 48.0, r.h);
        self.gfx.text(label, text, Font::Body, Align::Left, self.theme.text);
        clicked
    }

    /// A single line text field. Returns whether the text changed.
    pub fn text_field(&mut self, key: Id, r: Rect, value: &mut String, limit: usize) -> bool {
        self.order.push((key, r));
        if self.hovered(r) && self.input.pressed {
            self.focus = Some(key);
        }
        let focused = self.focus == Some(key) && self.popup.is_none();
        let mut changed = false;
        if focused {
            if self.input.take(VK_BACK) && value.pop().is_some() {
                changed = true;
            }
            let typed: String = self.input.text.chars().filter(|c| !c.is_control()).collect();
            for c in typed.chars() {
                if value.chars().count() < limit {
                    value.push(c);
                    changed = true;
                }
            }
            if self.input.take(VK_RETURN) || self.input.take(VK_ESCAPE) {
                self.focus = None;
            }
        }
        self.gfx.fill(r, RADIUS, self.theme.control);
        self.gfx.stroke(r, RADIUS, 1.0, self.theme.control_border);
        let inner = Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h);
        self.gfx.text(value, inner, Font::Body, Align::Left, self.theme.text);
        if focused {
            let line = Rect::new(r.x + 1.0, r.bottom() - 2.0, r.w - 2.0, 2.0);
            self.gfx.fill(line, 1.0, self.theme.accent);
            let x = inner.x + self.gfx.measure(value, Font::Body, 2000.0).0.min(inner.w);
            if self.last.fract() < 0.55 {
                self.gfx.fill(Rect::new(x + 0.5, r.y + 8.0, 1.0, r.h - 16.0), 0.0, self.theme.text);
            }
            self.animate = true;
        }
        changed
    }

    /// A field that records the next key press. Returns the key once there is one.
    pub fn key_field(&mut self, key: Id, r: Rect, text: &str) -> Option<VIRTUAL_KEY> {
        let recording = self.focus == Some(key) && self.active.is_none() && self.recording(key);
        let mut result = None;
        if recording {
            if let Some(k) = self.input.keys.pop() {
                let modifier = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].contains(&k);
                if !modifier {
                    self.eased.remove(&id(("recording", key)));
                    if k != VK_ESCAPE {
                        result = Some(k);
                    }
                }
            }
            self.input.keys.clear();
        }
        let (hovered, clicked) = self.clickable(key, r, RADIUS);
        if clicked && result.is_none() {
            self.eased.insert(id(("recording", key)), 1.0);
        } else if self.input.pressed && !hovered {
            self.eased.remove(&id(("recording", key)));
        }
        let recording = self.recording(key);
        self.gfx.fill(r, RADIUS, if hovered { self.theme.control_hover } else { self.theme.control });
        let border = if recording { self.theme.accent } else { self.theme.control_border };
        self.gfx.stroke(r, RADIUS, if recording { 2.0 } else { 1.0 }, border);
        let text = if recording { "Press a shortcut" } else { text };
        self.gfx.text(text, r.inset(4.0), Font::Body, Align::Center, self.theme.text);
        result
    }

    fn recording(&self, key: Id) -> bool {
        self.eased.contains_key(&id(("recording", key)))
    }

    /// Whether a key field waits for a combination, during which shortcuts must not be handled.
    pub fn is_recording(&self) -> bool {
        self.focus.is_some_and(|f| self.recording(f))
    }

    pub fn color(&mut self, key: Id, r: Rect, value: &mut Rgb) -> bool {
        let (hovered, clicked) = self.clickable(key, r, RADIUS);
        self.gfx.fill(r, RADIUS, from_rgb(*value));
        self.gfx.stroke(r, RADIUS, 1.0, if hovered { self.theme.text } else { self.theme.control_border });
        if clicked {
            self.popup = Some(Popup::Color { id: key, anchor: r, hsv: to_hsv(*value) });
            self.popup_area = Rect::default();
            self.animate = true;
        }
        match self.picked {
            Some((id, rgb)) if id == key => {
                self.picked = None;
                let changed = *value != rgb;
                *value = rgb;
                changed
            }
            _ => false,
        }
    }

    // Layers above the page

    fn draw_popup(&mut self) {
        let Some(mut popup) = self.popup.take() else {
            self.popup_area = Rect::default();
            return;
        };
        self.in_popup = true;
        let key = popup.id();
        let mut keep = !self.input.take(VK_ESCAPE);
        match &mut popup {
            Popup::List { anchor, items, selected, highlight, scroll, .. } => {
                let mut width = anchor.w;
                for item in items.iter() {
                    width = width.max(self.gfx.measure(item, Font::Body, 400.0).0 + 48.0);
                }
                let full = items.len() as f32 * POPUP_ITEM + 8.0;
                let area = self.place(*anchor, width, full.min(330.0));
                self.panel(area);
                let previous = *highlight;
                if self.input.take(VK_DOWN) && *highlight + 1 < items.len() {
                    *highlight += 1;
                }
                if self.input.take(VK_UP) && *highlight > 0 {
                    *highlight -= 1;
                }
                let inner = area.inset(4.0);
                if *highlight != previous {
                    let top = *highlight as f32 * POPUP_ITEM;
                    *scroll = scroll.clamp(top + POPUP_ITEM - inner.h, top);
                }
                *scroll = (*scroll - self.input.wheel * 60.0).clamp(0.0, (full - 8.0 - inner.h).max(0.0));
                if self.input.take(VK_RETURN) || self.input.take(VK_SPACE) {
                    self.chosen = Some((key, *highlight));
                    keep = false;
                }
                self.gfx.push_clip(inner);
                for (i, item) in items.iter().enumerate() {
                    let r = Rect::new(
                        inner.x,
                        inner.y + i as f32 * POPUP_ITEM - *scroll,
                        inner.w,
                        POPUP_ITEM - 2.0,
                    );
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    let hovered = r.contains(self.input.mouse) && inner.contains(self.input.mouse);
                    if hovered {
                        self.hand = true;
                        *highlight = i;
                        if self.input.released {
                            self.chosen = Some((key, i));
                            keep = false;
                        }
                    }
                    if *highlight == i {
                        self.gfx.fill(r, 4.0, self.theme.hover);
                    }
                    if *selected == Some(i) {
                        let bar = Rect::new(r.x, r.y + 8.0, 3.0, r.h - 16.0);
                        self.gfx.fill(bar, 1.5, self.theme.accent);
                    }
                    let text = Rect::new(r.x + 12.0, r.y, r.w - 16.0, r.h);
                    self.gfx.text(item, text, Font::Body, Align::Left, self.theme.text);
                }
                self.gfx.pop_clip();
            }
            Popup::Color { anchor, hsv, .. } => {
                let area = self.place(*anchor, 252.0, 214.0);
                self.panel(area);
                let field = Rect::new(area.x + 14.0, area.y + 14.0, 224.0, 146.0);
                let bar = Rect::new(field.x, field.bottom() + 16.0, field.w, 22.0);
                let before = *hsv;
                for (part, name) in [(field, "field"), (bar, "bar")] {
                    let id = id(("picker", name));
                    if part.contains(self.input.mouse) {
                        self.hand = true;
                        if self.input.pressed {
                            self.active = Some(id);
                        }
                    }
                    if self.active == Some(id) {
                        let x = ((self.input.mouse.0 - part.x) / part.w).clamp(0.0, 1.0);
                        let y = ((self.input.mouse.1 - part.y) / part.h).clamp(0.0, 1.0);
                        if name == "field" {
                            (hsv[1], hsv[2]) = (x, 1.0 - y);
                        } else {
                            hsv[0] = x * 0.999;
                        }
                    }
                }
                // Arrow keys change the hue, which makes the picker usable without a mouse.
                for (k, d) in [(VK_LEFT, -0.01), (VK_RIGHT, 0.01)] {
                    if self.input.take(k) {
                        hsv[0] = (hsv[0] + d).rem_euclid(1.0);
                    }
                }
                keep &= !self.input.take(VK_RETURN);
                if *hsv != before {
                    self.picked = Some((key, from_hsv(*hsv)));
                    self.animate = true;
                }
                let white = rgba(0xFFFFFF, 1.0);
                let _ = self.gfx.gradient(field, &[white, from_rgb(from_hsv([hsv[0], 1.0, 1.0]))], false);
                let _ = self.gfx.gradient(field, &[rgba(0, 0.0), rgba(0, 1.0)], true);
                let hues: Vec<_> = (0..=6).map(|i| from_rgb(from_hsv([i as f32 / 6.0, 1.0, 1.0]))).collect();
                let _ = self.gfx.gradient(bar, &hues, false);
                let at = (field.x + field.w * hsv[1], field.y + field.h * (1.0 - hsv[2]));
                for center in [at, (bar.x + bar.w * hsv[0], bar.y + bar.h / 2.0)] {
                    self.gfx.ring(center, 7.0, 3.0, rgba(0, 0.45));
                    self.gfx.ring(center, 7.0, 2.0, white);
                }
            }
        }
        self.in_popup = false;
        if self.chosen.is_some() {
            self.animate = true;
        }
        if keep {
            self.popup = Some(popup);
        } else {
            self.popup_area = Rect::default();
        }
    }

    /// Finds a place below the anchor, or above it where there is more room.
    fn place(&mut self, anchor: Rect, w: f32, h: f32) -> Rect {
        let below = anchor.bottom() + 4.0;
        let y = if below + h > self.size.1 - 8.0 { (anchor.y - 4.0 - h).max(8.0) } else { below };
        let x = (anchor.right() - w).clamp(8.0, (self.size.0 - w - 8.0).max(8.0));
        self.popup_area = Rect::new(x, y, w, h);
        self.popup_area
    }

    fn panel(&self, r: Rect) {
        for i in 1..=5 {
            let spread = i as f32 * 1.6;
            let shadow = Rect::new(r.x - spread, r.y - spread + 3.0, r.w + spread * 2.0, r.h + spread * 2.0);
            self.gfx.fill(shadow, 8.0 + spread, rgba(0, 0.022));
        }
        self.gfx.fill(r, 8.0, self.theme.popup);
        self.gfx.stroke(r, 8.0, 1.0, self.theme.control_border);
    }

    fn draw_tip(&mut self) {
        let Some(tip) = self.tip.take().filter(|_| self.popup.is_none()) else { return };
        let (w, h) = self.gfx.measure(&tip.text, Font::Small, 300.0);
        let (w, h) = (w + 22.0, h + 16.0);
        let center = tip.anchor.x + tip.anchor.w / 2.0;
        let x = (center - w / 2.0).clamp(8.0, (self.size.0 - w - 8.0).max(8.0));
        let above = tip.anchor.y - h - 8.0;
        let y = if above < 8.0 { tip.anchor.bottom() + 8.0 } else { above };
        let r = Rect::new(x, y, w, h);
        self.panel(r);
        self.gfx.paragraph(&tip.text, Rect::new(x + 11.0, y, w - 20.0, h), Font::Small, self.theme.text);
    }
}

fn to_hsv(rgb: Rgb) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let hue = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [hue / 6.0, if max == 0.0 { 0.0 } else { d / max }, max]
}

fn from_hsv([h, s, v]: [f32; 3]) -> Rgb {
    [5.0, 3.0, 1.0].map(|n| {
        let k = (n + h * 6.0) % 6.0;
        let c = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
        (c * 255.0 + 0.5) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_picker() {
        for rgb in [[0, 0, 0], [255, 255, 255], [96, 160, 255], [200, 30, 90], [10, 250, 120]] {
            let back = from_hsv(to_hsv(rgb));
            assert!(rgb.iter().zip(back).all(|(a, b)| a.abs_diff(b) <= 1), "{rgb:?} became {back:?}");
        }
    }
}
