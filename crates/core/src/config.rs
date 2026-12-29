//! User configuration. Every field has a default, so older and hand edited files keep loading, and
//! [`Config::sanitize`] bounds each value so the engine never has to defend itself against one.

use crate::role::CursorRole;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CONFIG_VERSION: u32 = 1;
pub const DEFAULT_PROFILE: &str = "Default";
pub const MAX_PROFILES: usize = 64;
/// Upper bound for a configuration or profile file. Larger input is rejected before parsing.
pub const MAX_CONFIG_BYTES: usize = 48 * 1024 * 1024;

pub type Rgb = [u8; 3];

/// The look of the motion blur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlurStyle {
    /// A continuous trail that gets softer and fainter with distance.
    #[default]
    Silk,
    /// A physically plausible smear of the sharp cursor, like a camera shutter.
    Shutter,
    /// A slim, glowing tail that ends in a point.
    Comet,
    /// Previous frames blended together, as known from game clients.
    FrameBlend,
    /// Separate copies at even distances.
    Echo,
    /// A pen stroke: broad where the pointer is slow, fine where it is fast.
    Ink,
    /// A soft cloud that spreads and dissolves.
    Mist,
}

impl BlurStyle {
    pub const ALL: [BlurStyle; 7] =
        [Self::Silk, Self::Shutter, Self::Comet, Self::Ink, Self::Mist, Self::FrameBlend, Self::Echo];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Interpolation {
    Linear,
    #[default]
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Antialiasing {
    Off,
    #[default]
    Standard,
    High,
}

/// Where an effect takes its color from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tint {
    /// The pixels of the cursor itself. Effects without a cursor image use the accent color.
    #[default]
    Cursor,
    Accent,
    Custom,
    /// From one custom color to another along the trail. Effects without a trail use the first.
    Gradient,
}

/// The animation of a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClickStyle {
    #[default]
    Ring,
    /// A soft wave with a fading center.
    Ripple,
    /// Small sparks that fly apart.
    Burst,
}

impl ClickStyle {
    pub const ALL: [ClickStyle; 3] = [Self::Ring, Self::Ripple, Self::Burst];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PowerSaving {
    Off,
    #[default]
    BatterySaver,
    OnBattery,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub enabled: bool,
    pub style: BlurStyle,
    /// How dense the blur is, from 0 to 1.
    pub intensity: f32,
    /// Longest trail in pixels at 100% scaling.
    pub length: f32,
    pub opacity: f32,
    /// How long a point of the trail stays visible.
    pub persistence_ms: f32,
    pub interpolation: Interpolation,
    pub antialiasing: Antialiasing,
    /// Narrows the tail with increasing distance, from 0 to 1.
    pub taper: f32,
    /// Compensates the display latency of the overlay by extending the head, from 0 to 1.
    pub prediction: f32,
    pub tint: Tint,
    pub color: Rgb,
    /// The end of a gradient.
    pub color_end: Rgb,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            enabled: true,
            style: BlurStyle::default(),
            intensity: 0.6,
            length: 420.0,
            opacity: 0.7,
            persistence_ms: 130.0,
            interpolation: Interpolation::Smooth,
            antialiasing: Antialiasing::Standard,
            taper: 0.5,
            prediction: 0.25,
            tint: Tint::Cursor,
            color: [96, 160, 255],
            color_end: [190, 90, 255],
        }
    }
}

/// Motion values that replace those of the profile for a single cursor type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionOverride {
    pub enabled: bool,
    pub intensity: f32,
    pub length: f32,
    pub opacity: f32,
    pub persistence_ms: f32,
}

impl Default for MotionOverride {
    fn default() -> Self {
        Self::from(&Motion::default())
    }
}

impl From<&Motion> for MotionOverride {
    fn from(m: &Motion) -> Self {
        Self {
            enabled: m.enabled,
            intensity: m.intensity,
            length: m.length,
            opacity: m.opacity,
            persistence_ms: m.persistence_ms,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleSettings {
    /// Cursor source for this role only. `None` follows the design of the profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion: Option<MotionOverride>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Caret {
    pub enabled: bool,
    /// How quickly the smear catches up with the caret, from 0 to 1.
    pub stiffness: f32,
    /// How far the tip lags behind, from 0 to 1.
    pub trail: f32,
    /// How much the smear swings when it stops or turns, from 0 to 1.
    pub elasticity: f32,
    pub opacity: f32,
    /// Softness of the edges, from 0 to 1.
    pub blur: f32,
    /// `Cursor` picks a light or dark color that stands out from the text field.
    pub tint: Tint,
    pub color: Rgb,
    /// Animate single character steps while typing, not only larger jumps.
    pub while_typing: bool,
    /// Ask applications without a classic caret through UI Automation.
    pub extended_support: bool,
}

impl Default for Caret {
    fn default() -> Self {
        Self {
            enabled: true,
            stiffness: 0.6,
            trail: 0.8,
            elasticity: 0.3,
            opacity: 0.6,
            blur: 0.35,
            tint: Tint::Cursor,
            color: [96, 160, 255],
            while_typing: true,
            extended_support: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub click: bool,
    pub click_style: ClickStyle,
    pub click_size: f32,
    pub click_tint: Tint,
    pub click_color: Rgb,
    pub shake: bool,
    pub shake_scale: f32,
    pub shake_sensitivity: f32,
    pub glow: bool,
    pub glow_size: f32,
    pub glow_strength: f32,
    pub glow_tint: Tint,
    pub glow_color: Rgb,
    /// Small lights that fall off a fast pointer.
    pub sparks: bool,
    pub sparks_amount: f32,
    pub sparks_tint: Tint,
    pub sparks_color: Rgb,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            click: false,
            click_style: ClickStyle::Ring,
            click_size: 22.0,
            click_tint: Tint::Accent,
            click_color: [96, 160, 255],
            shake: true,
            shake_scale: 3.5,
            shake_sensitivity: 0.5,
            glow: false,
            glow_size: 36.0,
            glow_strength: 0.35,
            glow_tint: Tint::Accent,
            glow_color: [96, 160, 255],
            sparks: false,
            sparks_amount: 0.5,
            sparks_tint: Tint::Accent,
            sparks_color: [255, 196, 92],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// Cursor source: `windows`, `builtin:<id>`, `scheme:<name>` or `pack:<id>`.
    pub design: String,
    /// Pointer size relative to the size chosen in Windows.
    pub size: f32,
    /// Multiplier for every animation.
    pub animation_speed: f32,
    pub motion: Motion,
    pub roles: BTreeMap<CursorRole, RoleSettings>,
    pub caret: Caret,
    pub effects: Effects,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: DEFAULT_PROFILE.into(),
            design: "builtin:glint".into(),
            size: 1.0,
            animation_speed: 1.0,
            motion: Motion::default(),
            roles: BTreeMap::new(),
            caret: Caret::default(),
            effects: Effects::default(),
        }
    }
}

impl Profile {
    /// The motion settings that apply to one cursor type. `None` stands for application cursors.
    pub fn motion_for(&self, role: Option<CursorRole>) -> Motion {
        let mut motion = self.motion.clone();
        if let Some(o) = role.and_then(|r| self.roles.get(&r)).and_then(|r| r.motion.as_ref()) {
            // The main switch stays authoritative, an override can only refine it.
            motion.enabled &= o.enabled;
            motion.intensity = o.intensity;
            motion.length = o.length;
            motion.opacity = o.opacity;
            motion.persistence_ms = o.persistence_ms;
        }
        motion
    }

    pub fn source_for(&self, role: CursorRole) -> &str {
        self.roles.get(&role).and_then(|r| r.source.as_deref()).unwrap_or(&self.design)
    }

    pub fn role_mut(&mut self, role: CursorRole) -> &mut RoleSettings {
        self.roles.entry(role).or_default()
    }

    /// Ids of all imported packs this profile depends on.
    pub fn pack_ids(&self) -> Vec<String> {
        let sources =
            std::iter::once(&self.design).chain(self.roles.values().filter_map(|r| r.source.as_ref()));
        let mut ids: Vec<_> = sources.filter_map(|s| s.strip_prefix("pack:")).map(str::to_owned).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn sanitize(&mut self) {
        self.name = clean_name(&self.name);
        clamp(&mut self.size, 0.5, 4.0);
        clamp(&mut self.animation_speed, 0.25, 3.0);
        let m = &mut self.motion;
        clamp(&mut m.intensity, 0.0, 1.0);
        clamp(&mut m.length, 20.0, 1200.0);
        clamp(&mut m.opacity, 0.0, 1.0);
        clamp(&mut m.persistence_ms, 20.0, 600.0);
        clamp(&mut m.taper, 0.0, 1.0);
        clamp(&mut m.prediction, 0.0, 1.0);
        self.roles.retain(|_, r| r.source.is_some() || r.motion.is_some());
        for o in self.roles.values_mut().filter_map(|r| r.motion.as_mut()) {
            clamp(&mut o.intensity, 0.0, 1.0);
            clamp(&mut o.length, 20.0, 1200.0);
            clamp(&mut o.opacity, 0.0, 1.0);
            clamp(&mut o.persistence_ms, 20.0, 600.0);
        }
        let c = &mut self.caret;
        for v in [&mut c.stiffness, &mut c.trail, &mut c.elasticity, &mut c.opacity, &mut c.blur] {
            clamp(v, 0.0, 1.0);
        }
        let e = &mut self.effects;
        clamp(&mut e.click_size, 8.0, 80.0);
        clamp(&mut e.shake_scale, 1.5, 6.0);
        clamp(&mut e.shake_sensitivity, 0.0, 1.0);
        clamp(&mut e.glow_size, 12.0, 120.0);
        clamp(&mut e.glow_strength, 0.0, 1.0);
        clamp(&mut e.sparks_amount, 0.0, 1.0);
    }
}

/// When games pause the effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GamePause {
    /// Games that hide the pointer use the mouse to look around. All others are played with it.
    #[default]
    PointerHidden,
    Always,
    Never,
}

/// What is known about the window in the foreground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub fullscreen: bool,
    pub game: bool,
    /// The game hides the pointer. Other applications do so as well, for example during typing.
    pub pointer_hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "action", content = "profile")]
pub enum AppAction {
    Pause,
    /// Neither games nor full screen pause the effects.
    Show,
    Profile(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppRule {
    /// Executable name such as `photoshop.exe`, compared without case.
    pub exe: String,
    #[serde(flatten)]
    pub action: AppAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    /// `MOD_*` flags as defined by `RegisterHotKey`.
    pub modifiers: u32,
    pub key: u32,
}

impl Hotkey {
    pub const ALT: u32 = 1;
    pub const CTRL: u32 = 2;
    pub const SHIFT: u32 = 4;
    pub const WIN: u32 = 8;
}

/// Keeps the computer awake and the user present while nobody is there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Awake {
    pub enabled: bool,
    /// Seconds without input before the first action.
    pub after_s: u32,
    /// Seconds between two actions.
    pub interval_s: u32,
    pub move_pointer: bool,
    /// Clicks on a window of Glint itself, never on anything else.
    pub click: bool,
}

impl Default for Awake {
    fn default() -> Self {
        Self { enabled: false, after_s: 120, interval_s: 60, move_pointer: true, click: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// Frame limit, 0 follows the display.
    pub max_fps: u32,
    /// Render slow movement at half rate.
    pub adaptive_fps: bool,
    pub games: GamePause,
    /// The switch before `games` existed. It is only read.
    #[serde(skip_serializing)]
    pub pause_in_games: Option<bool>,
    /// Pause in full screen applications that are not games.
    pub pause_in_fullscreen: bool,
    pub power_saving: PowerSaving,
    pub hotkey: Option<Hotkey>,
    /// Shows where the pointer is.
    pub find_hotkey: Option<Hotkey>,
    pub respect_reduced_motion: bool,
    pub hide_from_capture: bool,
    /// Install new releases from GitHub in the background.
    pub auto_update: bool,
    pub awake: Awake,
}

impl Default for General {
    fn default() -> Self {
        Self {
            max_fps: 0,
            adaptive_fps: true,
            games: GamePause::default(),
            pause_in_games: None,
            pause_in_fullscreen: false,
            power_saving: PowerSaving::default(),
            hotkey: Some(Hotkey { modifiers: Hotkey::CTRL | Hotkey::ALT | Hotkey::SHIFT, key: b'G' as u32 }),
            find_hotkey: None,
            respect_reduced_motion: true,
            hide_from_capture: false,
            auto_update: true,
            awake: Awake::default(),
        }
    }
}

impl General {
    pub fn pauses(&self, screen: Screen) -> bool {
        match (screen.game, self.games) {
            (true, GamePause::PointerHidden) => screen.pointer_hidden,
            (true, GamePause::Always) => true,
            (true, GamePause::Never) => false,
            (false, _) => self.pause_in_fullscreen && screen.fullscreen,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub active_profile: String,
    pub profiles: Vec<Profile>,
    pub app_rules: Vec<AppRule>,
    pub general: General,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            active_profile: DEFAULT_PROFILE.into(),
            profiles: vec![Profile::default()],
            app_rules: Vec::new(),
            general: General::default(),
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_CONFIG_BYTES {
            return Err("The configuration file is too large".into());
        }
        let mut config: Config =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        if config.version > CONFIG_VERSION {
            return Err(format!("Configuration version {} needs a newer release of Glint", config.version));
        }
        config.sanitize();
        Ok(config)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("configuration is always serializable")
    }

    pub fn sanitize(&mut self) {
        self.version = CONFIG_VERSION;
        self.profiles.truncate(MAX_PROFILES);
        if self.profiles.is_empty() {
            self.profiles.push(Profile::default());
        }
        for i in 0..self.profiles.len() {
            self.profiles[i].sanitize();
            let (before, rest) = self.profiles.split_at_mut(i);
            rest[0].name = unique_name(&rest[0].name, before.iter().map(|p| p.name.as_str()));
        }
        if self.profile(&self.active_profile).is_none() {
            self.active_profile = self.profiles[0].name.clone();
        }
        self.app_rules.retain(|r| !r.exe.trim().is_empty());
        self.app_rules.truncate(256);
        for rule in &mut self.app_rules {
            rule.exe = rule.exe.trim().to_lowercase();
        }
        if self.general.max_fps != 0 {
            self.general.max_fps = self.general.max_fps.clamp(24, 1000);
        }
        if self.general.pause_in_games.take() == Some(false) {
            self.general.games = GamePause::Never;
        }
        let awake = &mut self.general.awake;
        awake.after_s = awake.after_s.clamp(30, 1800);
        awake.interval_s = awake.interval_s.clamp(10, 600);
        // A hotkey without a modifier would swallow ordinary typing.
        for hotkey in [&mut self.general.hotkey, &mut self.general.find_hotkey] {
            if hotkey.is_some_and(|h| h.modifiers & 0xF == 0 || h.key == 0 || h.key > 0xFE) {
                *hotkey = None;
            }
        }
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    pub fn active(&self) -> &Profile {
        self.profile(&self.active_profile).unwrap_or(&self.profiles[0])
    }

    pub fn active_mut(&mut self) -> &mut Profile {
        let i = self.profiles.iter().position(|p| p.name == self.active_profile).unwrap_or(0);
        &mut self.profiles[i]
    }

    pub fn rule_for(&self, exe: &str) -> Option<&AppAction> {
        self.app_rules.iter().find(|r| r.exe.eq_ignore_ascii_case(exe)).map(|r| &r.action)
    }

    /// Adds a profile under a free name, makes it active and returns that name.
    pub fn add_profile(&mut self, mut profile: Profile) -> Option<String> {
        if self.profiles.len() >= MAX_PROFILES {
            return None;
        }
        profile.sanitize();
        profile.name = unique_name(&profile.name, self.profiles.iter().map(|p| p.name.as_str()));
        self.active_profile = profile.name.clone();
        self.profiles.push(profile);
        Some(self.active_profile.clone())
    }

    /// Renames the active profile and every rule that points to it.
    pub fn rename_active(&mut self, name: &str) {
        let old = self.active().name.clone();
        let others: Vec<_> = self.profiles.iter().filter(|p| p.name != old).map(|p| p.name.clone()).collect();
        let new = unique_name(&clean_name(name), others.iter().map(String::as_str));
        self.active_mut().name = new.clone();
        for rule in &mut self.app_rules {
            if rule.action == AppAction::Profile(old.clone()) {
                rule.action = AppAction::Profile(new.clone());
            }
        }
        self.active_profile = new;
    }

    /// Removes the active profile. The last one cannot be removed.
    pub fn delete_active(&mut self) {
        if self.profiles.len() < 2 {
            return;
        }
        let name = self.active().name.clone();
        self.profiles.retain(|p| p.name != name);
        self.app_rules.retain(|r| r.action != AppAction::Profile(name.clone()));
        self.active_profile = self.profiles[0].name.clone();
    }
}

fn clamp(value: &mut f32, min: f32, max: f32) {
    *value = if value.is_finite() { value.clamp(min, max) } else { min };
}

pub fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(48).collect();
    let name = name.trim();
    if name.is_empty() {
        "Profile".into()
    } else {
        name.into()
    }
}

fn unique_name<'a>(name: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let free = |n: &str| taken.clone().all(|t| t != n);
    if free(name) {
        return name.into();
    }
    (2..).map(|i| format!("{name} {i}")).find(|n| free(n)).expect("an unused number exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_missing_fields() {
        let mut config = Config::default();
        config.app_rules.push(AppRule { exe: "game.exe".into(), action: AppAction::Pause });
        config
            .app_rules
            .push(AppRule { exe: "cad.exe".into(), action: AppAction::Profile("Default".into()) });
        config.active_mut().role_mut(CursorRole::Text).motion = Some(MotionOverride::default());
        assert_eq!(Config::parse(&config.to_json()).unwrap(), config);

        let partial = Config::parse(r#"{"profiles":[{"name":"A","motion":{"length":50}}]}"#).unwrap();
        assert_eq!(partial.active_profile, "A");
        assert_eq!(partial.active().motion.length, 50.0);
        assert_eq!(partial.active().motion.opacity, Motion::default().opacity);
    }

    #[test]
    fn bounds_hostile_values() {
        let text = r#"{"active_profile":"x","profiles":[{"name":"","size":900,"motion":{"length":1e30}},{"name":"Profile"}],
            "general":{"max_fps":3,"awake":{"enabled":true,"after_s":0,"interval_s":0},"hotkey":{"modifiers":0,"key":65}}}"#;
        let config = Config::parse(text).unwrap();
        assert_eq!(config.active().size, 4.0);
        assert_eq!(config.active().motion.length, 1200.0);
        assert_eq!(config.profiles[1].name, "Profile 2");
        assert_eq!(config.general.max_fps, 24);
        assert_eq!(config.general.hotkey, None);
        assert_eq!((config.general.awake.after_s, config.general.awake.interval_s), (30, 10));
        assert!(Config::parse(r#"{"version":99}"#).is_err());
    }

    #[test]
    fn games_with_a_pointer_keep_their_effects() {
        let general = General { pause_in_fullscreen: true, ..Default::default() };
        let video = Screen { fullscreen: true, ..Default::default() };
        let strategy = Screen { game: true, ..video };
        let shooter = Screen { pointer_hidden: true, ..strategy };
        assert!(general.pauses(video) && general.pauses(shooter));
        assert!(!general.pauses(strategy) && !general.pauses(Screen::default()));
        let general = General { games: GamePause::Always, ..Default::default() };
        assert!(general.pauses(strategy) && !general.pauses(video));

        let old = |value| Config::parse(&format!(r#"{{"general":{{"pause_in_games":{value}}}}}"#)).unwrap();
        assert_eq!(old(false).general.games, GamePause::Never);
        assert_eq!(old(true).general.games, GamePause::PointerHidden);
        assert!(!old(false).to_json().contains("pause_in_games"));
    }

    #[test]
    fn overrides_refine_but_never_reenable() {
        let mut profile = Profile::default();
        profile.role_mut(CursorRole::Link).motion =
            Some(MotionOverride { length: 40.0, ..Default::default() });
        assert_eq!(profile.motion_for(Some(CursorRole::Link)).length, 40.0);
        assert_eq!(profile.motion_for(None).length, Motion::default().length);
        profile.motion.enabled = false;
        assert!(!profile.motion_for(Some(CursorRole::Link)).enabled);
    }

    #[test]
    fn renaming_and_deleting_keep_rules_consistent() {
        let mut config = Config::default();
        config.add_profile(Profile { name: "Work".into(), ..Default::default() });
        config.app_rules.push(AppRule { exe: "a.exe".into(), action: AppAction::Profile("Work".into()) });
        config.rename_active("Default");
        assert_eq!(config.active_profile, "Default 2");
        assert_eq!(config.rule_for("A.EXE"), Some(&AppAction::Profile("Default 2".into())));
        config.delete_active();
        assert!(config.app_rules.is_empty());
        config.delete_active();
        assert_eq!(config.profiles.len(), 1);
    }
}
