pub use gpui_ui_kit::Color;

/// Current version for shareable community theme bundles.
pub const COMMUNITY_THEME_SCHEMA_VERSION: u32 = 1;

/// Maximum accepted byte length for untrusted theme and community bundle JSON.
pub const MAX_THEME_JSON_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn normalize_theme_id(id: &str) -> String {
    id.chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c == '-' || c == '_' || c.is_ascii_whitespace() {
                Some('_')
            } else {
                None
            }
        })
        .collect()
}

pub fn slugify_theme_name(name: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;

    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_was_dash = false;
        } else if !last_was_dash && !slug.is_empty() {
            slug.push('-');
            last_was_dash = true;
        }
    }

    if slug.ends_with('-') {
        slug.pop();
    }

    if slug.is_empty() {
        "custom-theme".to_string()
    } else {
        slug
    }
}

/// Convert a display name into a conservative Rust function identifier.
pub(super) fn rust_identifier(name: &str) -> String {
    // Strict + reserved Rust keywords (2024) plus the path keywords
    // that are never valid bare identifiers. A theme named e.g.
    // "match" must not generate `pub fn match()`, which won't compile.
    const RUST_KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod",
        "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait",
        "true", "type", "union", "unsafe", "use", "where", "while", "abstract", "become", "box",
        "do", "final", "macro", "override", "priv", "typeof", "unsized", "virtual", "yield",
        "try",
    ];
    let mut identifier = slugify_theme_name(name).replace('-', "_");
    if identifier
        .chars()
        .next()
        .is_none_or(|character| !character.is_ascii_alphabetic() && character != '_')
    {
        identifier.insert_str(0, "theme_");
    }
    if RUST_KEYWORDS.contains(&identifier.as_str()) {
        identifier.push_str("_theme");
    }
    identifier
}

pub(super) fn shift_lightness(color: Color, delta: f32) -> Color {
    let (h, s, l) = color.to_hsl();
    Color::from_hsl(h, s, (l + delta).clamp(0.0, 1.0))
}

pub(super) fn readable_text_color(background: Color) -> Color {
    let black = Color::from_hex(0x000000);
    let white = Color::from_hex(0xffffff);

    if contrast_ratio(black, background) >= contrast_ratio(white, background) {
        black
    } else {
        white
    }
}

pub(super) fn contrast_ratio(foreground: Color, background: Color) -> f32 {
    let background_luminance = relative_luminance(background);
    let foreground_luminance = if foreground.a == 255 {
        relative_luminance(foreground)
    } else {
        let alpha = f32::from(foreground.a) / 255.0;
        let inv_alpha = 1.0 - alpha;
        let composite_srgb = |fg: u8, bg: u8| -> f32 {
            (f32::from(fg) / 255.0) * alpha + (f32::from(bg) / 255.0) * inv_alpha
        };
        relative_luminance_srgb(
            composite_srgb(foreground.r, background.r),
            composite_srgb(foreground.g, background.g),
            composite_srgb(foreground.b, background.b),
        )
    };
    let lighter = foreground_luminance.max(background_luminance);
    let darker = foreground_luminance.min(background_luminance);
    (lighter + 0.05) / (darker + 0.05)
}

fn srgb_channel_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// 256-entry static sRGB-to-linear lookup table for 8-bit color channels,
/// avoiding three `f32::powf(2.4)` calls per `relative_luminance()` evaluation.
fn srgb_u8_to_linear(channel: u8) -> f32 {
    use std::sync::OnceLock;
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    let lut = LUT.get_or_init(|| {
        let mut table = [0.0_f32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let byte = u8::try_from(i).expect("LUT index fits in u8");
            *slot = srgb_channel_to_linear(f32::from(byte) / 255.0);
        }
        table
    });
    lut[usize::from(channel)]
}

fn relative_luminance_srgb(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * srgb_channel_to_linear(r)
        + 0.7152 * srgb_channel_to_linear(g)
        + 0.0722 * srgb_channel_to_linear(b)
}

pub(super) fn relative_luminance(color: Color) -> f32 {
    0.2126 * srgb_u8_to_linear(color.r)
        + 0.7152 * srgb_u8_to_linear(color.g)
        + 0.0722 * srgb_u8_to_linear(color.b)
}
