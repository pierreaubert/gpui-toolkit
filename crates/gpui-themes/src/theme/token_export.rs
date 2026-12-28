use super::built_in_theme_preset::BuiltInThemePreset;
use super::editor_theme::EditorTheme;
use super::misc::{Color, slugify_theme_name};
use serde::{Deserialize, Serialize, Serializer};
use std::borrow::Cow;
use std::fmt::{self, Write as _};

/// A single design token in Style Dictionary shape.
///
/// Mirrors `gpui_design::DesignToken` (`name`, dotted `path`, hex `value`,
/// `token_type`) so theme exports round-trip with `gpui-design` tooling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDesignToken {
    pub name: String,
    pub path: Vec<String>,
    pub value: String,
    pub token_type: String,
}

const TOKEN_ALIASES: &[(&str, &str)] = &[
    ("palette.primary.main", "accent"),
    ("palette.primary.hover", "accent-hover"),
    ("palette.primary.muted", "accent-muted"),
    ("palette.background.default", "background"),
    ("palette.background.paper", "surface"),
    ("palette.background.sunken", "background-secondary"),
    ("palette.text.primary", "text-primary"),
    ("palette.text.secondary", "text-secondary"),
    ("palette.text.disabled", "text-disabled"),
    ("palette.divider", "border"),
    ("palette.action.focus", "border-focused"),
    ("palette.success.main", "success"),
    ("palette.warning.main", "warning"),
    ("palette.error.main", "error"),
    ("palette.info.main", "info"),
];

/// Stack-formatted `#rrggbb` / `#rrggbbaa` color without heap allocation.
#[derive(Clone, Copy)]
struct HexColor(Color);

impl fmt::Display for HexColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let c = self.0;
        if c.a == 255 {
            write!(f, "#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
        } else {
            write!(f, "#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
        }
    }
}

impl Serialize for HexColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let c = self.0;
        let mut buf = [0_u8; 9];
        buf[0] = b'#';
        buf[1] = HEX[usize::from(c.r >> 4)];
        buf[2] = HEX[usize::from(c.r & 0x0f)];
        buf[3] = HEX[usize::from(c.g >> 4)];
        buf[4] = HEX[usize::from(c.g & 0x0f)];
        buf[5] = HEX[usize::from(c.b >> 4)];
        buf[6] = HEX[usize::from(c.b & 0x0f)];
        let len = if c.a == 255 {
            7
        } else {
            buf[7] = HEX[usize::from(c.a >> 4)];
            buf[8] = HEX[usize::from(c.a & 0x0f)];
            9
        };
        let s = std::str::from_utf8(&buf[..len]).expect("hex digits are valid ASCII");
        serializer.serialize_str(s)
    }
}

/// Zero-alloc `"color.<key>"` serializer for Style Dictionary JSON export.
struct ColorTokenName(&'static str);

impl Serialize for ColorTokenName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("color.{}", self.0))
    }
}

#[derive(Serialize)]
struct StyleDictionaryJsonEntry {
    name: ColorTokenName,
    path: [&'static str; 2],
    value: HexColor,
    token_type: &'static str,
}

#[derive(Serialize)]
struct StyleDictionaryJsonPreset {
    preset_id: Cow<'static, str>,
    tokens: [StyleDictionaryJsonEntry; 20],
}

#[derive(Serialize)]
struct StyleDictionaryJsonDoc {
    presets: [StyleDictionaryJsonPreset; 1],
}

/// MUI-style token alias (`alias` -> theme field key).
///
/// Aliases give tiered access (`palette.primary.main`) over the flat
/// `EditorTheme` fields.
pub fn token_aliases() -> &'static [(&'static str, &'static str)] {
    TOKEN_ALIASES
}

impl EditorTheme {
    /// Look up a core color field by its token key (e.g. `"accent"`).
    /// Returns `None` for unknown keys.
    pub fn named_color(&self, key: &str) -> Option<Color> {
        Some(match key {
            "background" => self.background,
            "background-secondary" => self.background_secondary,
            "background-tertiary" => self.background_tertiary,
            "surface" => self.surface,
            "surface-hover" => self.surface_hover,
            "surface-selected" => self.surface_selected,
            "text-primary" => self.text_primary,
            "text-secondary" => self.text_secondary,
            "text-muted" => self.text_muted,
            "text-disabled" => self.text_disabled,
            "border" => self.border,
            "border-focused" => self.border_focused,
            "accent" => self.accent,
            "accent-hover" => self.accent_hover,
            "accent-muted" => self.accent_muted,
            "text-on-accent" => self.text_on_accent,
            "success" => self.success,
            "warning" => self.warning,
            "error" => self.error,
            "info" => self.info,
            _ => return None,
        })
    }

    /// Resolve an MUI-style alias such as `"palette.primary.main"`.
    /// Returns `None` for unknown aliases.
    pub fn resolve_token_alias(&self, alias: &str) -> Option<Color> {
        let key = token_aliases()
            .iter()
            .find(|(name, _)| *name == alias)
            .map(|(_, key)| *key)?;
        self.named_color(key)
    }

    fn core_token_pairs(&self) -> [(&'static str, Color); 20] {
        [
            ("background", self.background),
            ("background-secondary", self.background_secondary),
            ("background-tertiary", self.background_tertiary),
            ("surface", self.surface),
            ("surface-hover", self.surface_hover),
            ("surface-selected", self.surface_selected),
            ("text-primary", self.text_primary),
            ("text-secondary", self.text_secondary),
            ("text-muted", self.text_muted),
            ("text-disabled", self.text_disabled),
            ("border", self.border),
            ("border-focused", self.border_focused),
            ("accent", self.accent),
            ("accent-hover", self.accent_hover),
            ("accent-muted", self.accent_muted),
            ("text-on-accent", self.text_on_accent),
            ("success", self.success),
            ("warning", self.warning),
            ("error", self.error),
            ("info", self.info),
        ]
    }

    fn sorted_core_token_pairs(&self) -> [(&'static str, Color); 20] {
        let mut pairs = self.core_token_pairs();
        pairs.sort_unstable_by(|a, b| a.0.cmp(b.0));
        pairs
    }

    /// Export core tokens in Style Dictionary shape (sorted by name).
    pub fn style_dictionary_tokens(&self) -> Vec<ThemeDesignToken> {
        self.sorted_core_token_pairs()
            .into_iter()
            .map(|(key, color)| {
                let mut name = String::with_capacity("color.".len() + key.len());
                name.push_str("color.");
                name.push_str(key);
                ThemeDesignToken {
                    path: vec!["color".to_string(), key.to_string()],
                    name,
                    value: color.to_hex_string(),
                    token_type: "color".to_string(),
                }
            })
            .collect()
    }

    /// Serialize core tokens as Style Dictionary JSON without intermediate
    /// `serde_json::Value` trees or per-token heap allocations.
    pub fn to_style_dictionary_json(&self) -> Result<String, serde_json::Error> {
        let preset_id = BuiltInThemePreset::from_id(&self.name)
            .map(BuiltInThemePreset::id)
            .map_or_else(
                || Cow::Owned(slugify_theme_name(&self.name)),
                Cow::Borrowed,
            );
        let pairs = self.sorted_core_token_pairs();
        let entries = pairs.map(|(key, color)| StyleDictionaryJsonEntry {
            name: ColorTokenName(key),
            path: ["color", key],
            value: HexColor(color),
            token_type: "color",
        });
        serde_json::to_string_pretty(&StyleDictionaryJsonDoc {
            presets: [StyleDictionaryJsonPreset {
                preset_id,
                tokens: entries,
            }],
        })
    }

    /// Export core colors as CSS custom properties under `:root`.
    pub fn to_css_variables(&self) -> String {
        let mut out = String::with_capacity(1400);
        out.push_str(":root {\n");
        for (key, color) in self.core_token_pairs() {
            let _ = writeln!(out, "  --color-{key}: {};", HexColor(color));
        }
        for &(alias, key) in token_aliases() {
            if let Some(color) = self.named_color(key) {
                out.push_str("  --");
                for ch in alias.chars() {
                    out.push(if ch == '.' { '-' } else { ch });
                }
                let _ = writeln!(out, ": {};", HexColor(color));
            }
        }
        out.push_str("}\n");
        out
    }
}
