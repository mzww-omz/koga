//! # koga-config
//!
//! TOML configuration with serde defaults, validation, and reload support.
//! All persistent user settings live here; there is no settings UI.
//!
//! Unknown keys are *rejected* (serde `deny_unknown_fields`) so typos are
//! reported by `--check-config` instead of being silently ignored.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Full koga configuration. Every field has a default; a minimal config
/// file (even an empty one) is valid.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub general: General,
    pub window: Window,
    pub font: Font,
    pub colors: Colors,
    pub appearance: Appearance,
    pub background: Background,
    pub cursor: Cursor,
    pub scrolling: Scrolling,
    pub keyboard: Keyboard,
    pub mouse: Mouse,
    pub terminal: Terminal,
    pub shell: Shell,
    pub tabs: Tabs,
    pub security: Security,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    /// Enable configuration hot reload (polled by the app layer).
    pub hot_reload: bool,
    /// Ambiguous-width characters: "narrow" or "wide".
    pub ambiguous_width: AmbiguousWidth,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AmbiguousWidth {
    Narrow,
    Wide,
}

impl Default for AmbiguousWidth {
    fn default() -> Self {
        AmbiguousWidth::Narrow
    }
}

impl Default for General {
    fn default() -> Self {
        General {
            hot_reload: true,
            ambiguous_width: AmbiguousWidth::Narrow,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Window {
    pub columns: u16,
    pub lines: u16,
    /// Window padding in points, [x, y].
    pub padding: [f32; 2],
    /// "none", "full", "transparent", "buttonless" (macOS).
    pub decorations: String,
    /// Initial opacity 0.0-1.0 (1.0 = opaque).
    pub opacity: f32,
    pub startup_mode: String,
}

impl Default for Window {
    fn default() -> Self {
        Window {
            columns: 80,
            lines: 24,
            padding: [4.0, 4.0],
            decorations: "full".to_string(),
            opacity: 1.0,
            startup_mode: "windowed".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Font {
    /// Primary font family name.
    pub family: String,
    pub size: f32,
    /// Extra spacing between lines, as a multiplier of the font height.
    pub line_height: f32,
    /// Extra spacing between cells, in points.
    pub letter_spacing: f32,
    /// Font families tried in order when the primary lacks a glyph.
    pub fallback: Vec<String>,
    /// Enable OpenType ligatures (cell grid is preserved regardless).
    pub ligatures: bool,
}

impl Default for Font {
    fn default() -> Self {
        Font {
            family: "monospace".to_string(),
            size: 12.0,
            line_height: 1.0,
            letter_spacing: 0.0,
            fallback: Vec::new(),
            ligatures: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub foreground: String,
    pub background: String,
    pub cursor: String,
    pub selection_background: String,
    pub selection_foreground: String,
    /// 16 ANSI colors as #rrggbb strings.
    pub palette: [String; 16],
    /// Follow the system light/dark appearance.
    pub follow_system_theme: bool,
}

impl Default for Colors {
    fn default() -> Self {
        let p = koga_core::color::DEFAULT_PALETTE;
        Colors {
            foreground: "#e5e5e5".to_string(),
            background: "#000000".to_string(),
            cursor: "#e5e5e5".to_string(),
            selection_background: "#404040".to_string(),
            selection_foreground: "#e5e5e5".to_string(),
            palette: p.map(|c| format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)),
            follow_system_theme: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    /// Draw bold text with bright colors (legacy behavior) or bold font.
    pub bold_uses_bright_colors: bool,
    pub dim_opacity: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            bold_uses_bright_colors: false,
            dim_opacity: 0.66,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Background {
    /// Path to a local image file. Empty = disabled (zero runtime cost).
    pub image: String,
    pub opacity: f32,
    /// "cover", "contain", "stretch", "tile", "center".
    pub scaling: String,
    /// "center", "top", "bottom", "left", "right", "top-left", ...
    pub position: String,
    /// Gaussian blur radius in points; 0 disables blur work entirely.
    pub blur_radius: f32,
}

impl Default for Background {
    fn default() -> Self {
        Background {
            image: String::new(),
            opacity: 1.0,
            scaling: "cover".to_string(),
            position: "center".to_string(),
            blur_radius: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Cursor {
    /// "block", "underline", "beam".
    pub style: String,
    pub blinking: bool,
    /// Blink interval in milliseconds.
    pub blink_interval_ms: u64,
    /// "always", "never", "when-focused".
    pub unfocused_hollow: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Cursor {
            style: "block".to_string(),
            blinking: true,
            blink_interval_ms: 550,
            unfocused_hollow: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Scrolling {
    /// Maximum scrollback lines.
    pub history: usize,
    /// Multiplier applied to mouse wheel scroll distance.
    pub multiplier: f32,
    /// Reflow wrapped lines when the window is resized.
    pub reflow_on_resize: bool,
}

impl Default for Scrolling {
    fn default() -> Self {
        Scrolling {
            history: 10_000,
            multiplier: 3.0,
            reflow_on_resize: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Keyboard {
    /// Additional key bindings as "key=action" strings, e.g.
    /// "Ctrl+Shift+C=copy".
    pub bindings: Vec<String>,
}

impl Default for Keyboard {
    fn default() -> Self {
        Keyboard {
            bindings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Mouse {
    /// Hide the mouse cursor while typing.
    pub hide_when_typing: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Mouse {
            hide_when_typing: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Terminal {
    /// TERM value exported to the child. Must match installed terminfo.
    pub term: String,
    /// Extra environment variables for the child.
    pub env: Vec<String>,
}

impl Default for Terminal {
    fn default() -> Self {
        Terminal {
            term: "koga".to_string(),
            env: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Shell {
    /// Shell program; empty = platform default ($SHELL / ComSpec).
    pub program: String,
    pub args: Vec<String>,
}

impl Default for Shell {
    fn default() -> Self {
        Shell {
            program: String::new(),
            args: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Tabs {
    /// Hide the tab bar when only one tab is open.
    pub hide_when_single: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs {
            hide_when_single: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Security {
    /// OSC 52 clipboard policy: "deny", "write", "read-write".
    /// Default "deny": the child can neither read nor write the clipboard.
    pub osc52: Osc52Policy,
    /// Allow hyperlinks to be opened (OSC 8). Opening still requires a
    /// user gesture in the app layer.
    pub allow_hyperlinks: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Osc52Policy {
    Deny,
    Write,
    ReadWrite,
}

impl Default for Osc52Policy {
    fn default() -> Self {
        Osc52Policy::Deny
    }
}

impl Default for Security {
    fn default() -> Self {
        Security {
            osc52: Osc52Policy::Deny,
            allow_hyperlinks: true,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            general: General::default(),
            window: Window::default(),
            font: Font::default(),
            colors: Colors::default(),
            appearance: Appearance::default(),
            background: Background::default(),
            cursor: Cursor::default(),
            scrolling: Scrolling::default(),
            keyboard: Keyboard::default(),
            mouse: Mouse::default(),
            terminal: Terminal::default(),
            shell: Shell::default(),
            tabs: Tabs::default(),
            security: Security::default(),
        }
    }
}

/// A configuration error with a human-readable message.
#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Parse a TOML string, then validate values.
    pub fn from_toml(text: &str) -> Result<Config, ConfigError> {
        let cfg: Config =
            toml::from_str(text).map_err(|e| ConfigError(format!("TOML parse error: {e}")))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Load from a file. Missing file is not an error for `load_or_default`.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ConfigError(format!("cannot read {}: {e}", path.display())))?;
        Config::from_toml(&text)
    }

    /// Default config file path: $XDG_CONFIG_HOME/koga/koga.toml or
    /// ~/.config/koga/koga.toml.
    pub fn default_path() -> PathBuf {
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(dir).join("koga").join("koga.toml");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("koga").join("koga.toml");
        }
        PathBuf::from("koga.toml")
    }

    /// Load the config from `path`, falling back to defaults when the file
    /// does not exist. Parse errors are returned.
    pub fn load_or_default(path: &Path) -> Result<Config, ConfigError> {
        if path.exists() {
            Config::load(path)
        } else {
            Ok(Config::default())
        }
    }

    /// Validate value ranges. Returns the first problem found.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.window.columns == 0 || self.window.lines == 0 {
            return Err(ConfigError(
                "window.columns and window.lines must be >= 1".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.window.opacity) {
            return Err(ConfigError("window.opacity must be in 0.0..=1.0".to_string()));
        }
        if self.font.size <= 0.0 || self.font.size > 512.0 {
            return Err(ConfigError("font.size must be in (0, 512]".to_string()));
        }
        if !(0.5..=4.0).contains(&self.font.line_height) {
            return Err(ConfigError("font.line_height must be in 0.5..=4.0".to_string()));
        }
        if !(0.0..=1.0).contains(&self.background.opacity) {
            return Err(ConfigError(
                "background.opacity must be in 0.0..=1.0".to_string(),
            ));
        }
        if self.background.blur_radius < 0.0 {
            return Err(ConfigError("background.blur_radius must be >= 0".to_string()));
        }
        if self.cursor.blink_interval_ms == 0 {
            return Err(ConfigError("cursor.blink_interval_ms must be >= 1".to_string()));
        }
        if self.scrolling.history > 10_000_000 {
            return Err(ConfigError(
                "scrolling.history above 10000000 is not allowed".to_string(),
            ));
        }
        for (i, c) in self.colors.palette.iter().enumerate() {
            parse_hex_color(c).ok_or_else(|| {
                ConfigError(format!("colors.palette[{i}] is not a #rrggbb color: {c:?}"))
            })?;
        }
        for (name, c) in [
            ("foreground", &self.colors.foreground),
            ("background", &self.colors.background),
            ("cursor", &self.colors.cursor),
        ] {
            parse_hex_color(c)
                .ok_or_else(|| ConfigError(format!("colors.{name} is not a #rrggbb color: {c:?}")))?;
        }
        Ok(())
    }

    /// The default configuration as a TOML document (for
    /// `--print-default-config`).
    pub fn to_toml_pretty(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Apply color configuration to a terminal's color state.
    pub fn apply_colors(&self, term: &mut koga_core::terminal::Terminal) {
        use koga_core::color::Rgb;
        let hex = |s: &str| parse_hex_color(s).unwrap_or(Rgb::new(0, 0, 0));
        term.colors.foreground = hex(&self.colors.foreground);
        term.colors.background = hex(&self.colors.background);
        term.colors.cursor = hex(&self.colors.cursor);
        for (i, c) in self.colors.palette.iter().enumerate() {
            term.colors.palette[i] = hex(c);
        }
    }
}

/// Parse a `#rrggbb` color string.
pub fn parse_hex_color(s: &str) -> Option<koga_core::color::Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    Some(koga_core::color::Rgb::new(
        u8::from_str_radix(&h[0..2], 16).ok()?,
        u8::from_str_radix(&h[2..4], 16).ok()?,
        u8::from_str_radix(&h[4..6], 16).ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_is_valid() {
        let cfg = Config::from_toml("").expect("empty config");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn partial_config_keeps_defaults() {
        let cfg = Config::from_toml("[font]\nsize = 14.0\n").expect("parse");
        assert_eq!(cfg.font.size, 14.0);
        assert_eq!(cfg.window.columns, 80, "other defaults preserved");
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let err = Config::from_toml("[font]\nszie = 14.0\n").unwrap_err();
        assert!(err.0.contains("unknown field"), "err: {}", err.0);
    }

    #[test]
    fn invalid_values_are_rejected() {
        assert!(Config::from_toml("[window]\nopacity = 2.0\n").is_err());
        assert!(Config::from_toml("[font]\nsize = -1.0\n").is_err());
        assert!(Config::from_toml("[colors]\nforeground = \"red\"\n").is_err());
        assert!(Config::from_toml("[scrolling]\nhistory = 99999999\n").is_err());
    }

    #[test]
    fn default_config_roundtrips() {
        let cfg = Config::default();
        let text = cfg.to_toml_pretty();
        let parsed = Config::from_toml(&text).expect("roundtrip");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn osc52_default_is_deny() {
        let cfg = Config::default();
        assert_eq!(cfg.security.osc52, Osc52Policy::Deny);
        let cfg = Config::from_toml("[security]\nosc52 = \"write\"\n").unwrap();
        assert_eq!(cfg.security.osc52, Osc52Policy::Write);
    }

    #[test]
    fn hex_color_parsing() {
        assert_eq!(
            parse_hex_color("#ff0080"),
            Some(koga_core::color::Rgb::new(0xff, 0x00, 0x80))
        );
        assert_eq!(parse_hex_color("ff0080"), None);
        assert_eq!(parse_hex_color("#ff00"), None);
    }
}
