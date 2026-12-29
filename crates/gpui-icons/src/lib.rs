//! Lucide-backed SVG icon catalog and GPUI element for `gpui-toolkit`.
//!
//! All SVGs are embedded at compile time with `stroke="currentColor"`, `24x24`
//! `viewBox`, and cached runtime templating for platform-adaptive stroke width,
//! line cap/join, filled active variants, duotone semantic halos, and RTL
//! mirroring. Enable the `gpui` feature for the [`Icon`] element.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

/// Stroke endpoint and corner join geometry for vector icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IconLineCap {
    /// Rounded caps and joins (Lucide, macOS, iOS, Material, Adwaita).
    #[default]
    Round,
    /// Square caps and miter joins (Carbon).
    Square,
}

impl IconLineCap {
    const fn cap_attr(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Square => "square",
        }
    }

    const fn join_attr(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Square => "miter",
        }
    }
}

/// Canonical catalog of Lucide SVG icons bundled in `gpui-icons`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconName {
    Close,
    Check,
    Info,
    Warning,
    Error,
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    Search,
    Plus,
    Minus,
    ArrowUp,
    ArrowDown,
    ArrowUpDown,
    Filter,
    Folder,
    File,
    Copy,
    Trash,
    Eye,
    EyeOff,
    ExternalLink,
    Menu,
    Help,
    Settings,
    Home,
    Music,
    SlidersHorizontal,
    Plug,
    Disc,
    Play,
    Pause,
    Speaker,
    Volume2,
    AudioWaveform,
    Lock,
    Shield,
    Terminal,
    Link,
    GitBranch,
}

type SvgCacheKey = (IconName, u16, IconLineCap, bool);
static SVG_TEMPLATE_CACHE: OnceLock<RwLock<HashMap<SvgCacheKey, Arc<[u8]>>>> = OnceLock::new();

fn svg_cache() -> &'static RwLock<HashMap<SvgCacheKey, Arc<[u8]>>> {
    SVG_TEMPLATE_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn extract_svg_body(raw_svg: &str) -> &str {
    let after_open = raw_svg.find('>').map_or(raw_svg, |idx| &raw_svg[idx + 1..]);
    after_open
        .rfind("</svg>")
        .map_or(after_open, |idx| &after_open[..idx])
}

fn format_stroke_width(stroke_width: f32) -> f32 {
    if stroke_width.is_finite() && stroke_width > 0.0 {
        stroke_width.clamp(0.5, 4.0)
    } else {
        2.0
    }
}

impl IconName {
    /// Every icon variant in catalog order.
    pub const fn all() -> &'static [Self] {
        &[
            Self::Close,
            Self::Check,
            Self::Info,
            Self::Warning,
            Self::Error,
            Self::ChevronDown,
            Self::ChevronUp,
            Self::ChevronLeft,
            Self::ChevronRight,
            Self::Search,
            Self::Plus,
            Self::Minus,
            Self::ArrowUp,
            Self::ArrowDown,
            Self::ArrowUpDown,
            Self::Filter,
            Self::Folder,
            Self::File,
            Self::Copy,
            Self::Trash,
            Self::Eye,
            Self::EyeOff,
            Self::ExternalLink,
            Self::Menu,
            Self::Help,
            Self::Settings,
            Self::Home,
            Self::Music,
            Self::SlidersHorizontal,
            Self::Plug,
            Self::Disc,
            Self::Play,
            Self::Pause,
            Self::Speaker,
            Self::Volume2,
            Self::AudioWaveform,
            Self::Lock,
            Self::Shield,
            Self::Terminal,
            Self::Link,
            Self::GitBranch,
        ]
    }

    /// Lucide kebab-case identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Close => "x",
            Self::Check => "check",
            Self::Info => "info",
            Self::Warning => "triangle-alert",
            Self::Error => "circle-x",
            Self::ChevronDown => "chevron-down",
            Self::ChevronUp => "chevron-up",
            Self::ChevronLeft => "chevron-left",
            Self::ChevronRight => "chevron-right",
            Self::Search => "search",
            Self::Plus => "plus",
            Self::Minus => "minus",
            Self::ArrowUp => "arrow-up",
            Self::ArrowDown => "arrow-down",
            Self::ArrowUpDown => "arrow-up-down",
            Self::Filter => "filter",
            Self::Folder => "folder",
            Self::File => "file",
            Self::Copy => "copy",
            Self::Trash => "trash-2",
            Self::Eye => "eye",
            Self::EyeOff => "eye-off",
            Self::ExternalLink => "external-link",
            Self::Menu => "menu",
            Self::Help => "circle-help",
            Self::Settings => "settings",
            Self::Home => "home",
            Self::Music => "music",
            Self::SlidersHorizontal => "sliders-horizontal",
            Self::Plug => "plug",
            Self::Disc => "disc",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Speaker => "speaker",
            Self::Volume2 => "volume-2",
            Self::AudioWaveform => "audio-waveform",
            Self::Lock => "lock",
            Self::Shield => "shield",
            Self::Terminal => "terminal",
            Self::Link => "link",
            Self::GitBranch => "git-branch",
        }
    }

    /// Whether this icon carries horizontal direction and should mirror in RTL layouts.
    pub const fn is_directional(self) -> bool {
        matches!(
            self,
            Self::ChevronLeft | Self::ChevronRight | Self::ExternalLink
        )
    }

    /// Resolve a kebab-case Lucide identifier or common alias.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "x" | "close" => Some(Self::Close),
            "check" => Some(Self::Check),
            "info" => Some(Self::Info),
            "triangle-alert" | "warning" => Some(Self::Warning),
            "circle-x" | "error" => Some(Self::Error),
            "chevron-down" => Some(Self::ChevronDown),
            "chevron-up" => Some(Self::ChevronUp),
            "chevron-left" => Some(Self::ChevronLeft),
            "chevron-right" => Some(Self::ChevronRight),
            "search" => Some(Self::Search),
            "plus" => Some(Self::Plus),
            "minus" => Some(Self::Minus),
            "arrow-up" => Some(Self::ArrowUp),
            "arrow-down" => Some(Self::ArrowDown),
            "arrow-up-down" => Some(Self::ArrowUpDown),
            "filter" => Some(Self::Filter),
            "folder" => Some(Self::Folder),
            "file" => Some(Self::File),
            "copy" => Some(Self::Copy),
            "trash-2" | "trash" => Some(Self::Trash),
            "eye" => Some(Self::Eye),
            "eye-off" => Some(Self::EyeOff),
            "external-link" => Some(Self::ExternalLink),
            "menu" => Some(Self::Menu),
            "circle-help" | "help" => Some(Self::Help),
            "settings" => Some(Self::Settings),
            "home" => Some(Self::Home),
            "music" => Some(Self::Music),
            "sliders-horizontal" => Some(Self::SlidersHorizontal),
            "plug" => Some(Self::Plug),
            "disc" => Some(Self::Disc),
            "play" => Some(Self::Play),
            "pause" => Some(Self::Pause),
            "speaker" => Some(Self::Speaker),
            "volume-2" => Some(Self::Volume2),
            "audio-waveform" => Some(Self::AudioWaveform),
            "lock" | "read-only" => Some(Self::Lock),
            "shield" | "privacy" => Some(Self::Shield),
            "terminal" | "pty" => Some(Self::Terminal),
            "link" => Some(Self::Link),
            "git-branch" | "branch" => Some(Self::GitBranch),
            _ => None,
        }
    }

    /// Optional filled-shape SVG body used for active/selected icons on filled platforms.
    pub const fn filled_body(self) -> Option<&'static str> {
        match self {
            Self::Play => Some(r#"<polygon points="6 3 20 12 6 21 6 3" />"#),
            Self::Pause => Some(
                r#"<rect x="14" y="4" width="4" height="16" rx="1" /><rect x="6" y="4" width="4" height="16" rx="1" />"#,
            ),
            Self::Home => Some(
                r#"<path d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8" /><path d="M3 10a2 2 0 0 1 .709-1.528l7-5.999a2 2 0 0 1 2.582 0l7 5.999A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />"#,
            ),
            Self::Disc => Some(
                r#"<circle cx="12" cy="12" r="10" /><circle cx="12" cy="12" r="2" fill="none" />"#,
            ),
            Self::Info | Self::Error | Self::Help => Some(r#"<circle cx="12" cy="12" r="10" />"#),
            Self::Warning => Some(
                r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3" />"#,
            ),
            _ => None,
        }
    }

    /// Optional monochrome backing halo SVG bytes for duotone semantic icons.
    pub const fn halo_svg_bytes(self) -> Option<&'static [u8]> {
        match self {
            Self::Info | Self::Error | Self::Help | Self::Check | Self::Disc => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="none"><circle cx="12" cy="12" r="11" /></svg>"#,
            ),
            Self::Warning => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="none"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3" /></svg>"#,
            ),
            _ => None,
        }
    }

    /// Raw UTF-8 SVG bytes embedded at compile time (default Lucide `2.0` round stroke).
    pub const fn svg_bytes(self) -> &'static [u8] {
        match self {
            Self::Close => include_bytes!("../assets/x.svg"),
            Self::Check => include_bytes!("../assets/check.svg"),
            Self::Info => include_bytes!("../assets/info.svg"),
            Self::Warning => include_bytes!("../assets/triangle-alert.svg"),
            Self::Error => include_bytes!("../assets/circle-x.svg"),
            Self::ChevronDown => include_bytes!("../assets/chevron-down.svg"),
            Self::ChevronUp => include_bytes!("../assets/chevron-up.svg"),
            Self::ChevronLeft => include_bytes!("../assets/chevron-left.svg"),
            Self::ChevronRight => include_bytes!("../assets/chevron-right.svg"),
            Self::Search => include_bytes!("../assets/search.svg"),
            Self::Plus => include_bytes!("../assets/plus.svg"),
            Self::Minus => include_bytes!("../assets/minus.svg"),
            Self::ArrowUp => include_bytes!("../assets/arrow-up.svg"),
            Self::ArrowDown => include_bytes!("../assets/arrow-down.svg"),
            Self::ArrowUpDown => include_bytes!("../assets/arrow-up-down.svg"),
            Self::Filter => include_bytes!("../assets/filter.svg"),
            Self::Folder => include_bytes!("../assets/folder.svg"),
            Self::File => include_bytes!("../assets/file.svg"),
            Self::Copy => include_bytes!("../assets/copy.svg"),
            Self::Trash => include_bytes!("../assets/trash-2.svg"),
            Self::Eye => include_bytes!("../assets/eye.svg"),
            Self::EyeOff => include_bytes!("../assets/eye-off.svg"),
            Self::ExternalLink => include_bytes!("../assets/external-link.svg"),
            Self::Menu => include_bytes!("../assets/menu.svg"),
            Self::Help => include_bytes!("../assets/circle-help.svg"),
            Self::Settings => include_bytes!("../assets/settings.svg"),
            Self::Home => include_bytes!("../assets/home.svg"),
            Self::Music => include_bytes!("../assets/music.svg"),
            Self::SlidersHorizontal => include_bytes!("../assets/sliders-horizontal.svg"),
            Self::Plug => include_bytes!("../assets/plug.svg"),
            Self::Disc => include_bytes!("../assets/disc.svg"),
            Self::Play => include_bytes!("../assets/play.svg"),
            Self::Pause => include_bytes!("../assets/pause.svg"),
            Self::Speaker => include_bytes!("../assets/speaker.svg"),
            Self::Volume2 => include_bytes!("../assets/volume-2.svg"),
            Self::AudioWaveform => include_bytes!("../assets/audio-waveform.svg"),
            Self::Lock => include_bytes!("../assets/lock.svg"),
            Self::Shield => include_bytes!("../assets/shield.svg"),
            Self::Terminal => include_bytes!("../assets/terminal.svg"),
            Self::Link => include_bytes!("../assets/link.svg"),
            Self::GitBranch => include_bytes!("../assets/git-branch.svg"),
        }
    }

    /// Render a cached SVG byte slice tuned to `stroke_width`, `line_cap`, and `filled` variant.
    pub fn render_svg_bytes(
        self,
        stroke_width: f32,
        line_cap: IconLineCap,
        filled: bool,
    ) -> Arc<[u8]> {
        let clamped = format_stroke_width(stroke_width);
        let stroke_q = (clamped * 100.0).round() as u16;
        let use_filled = filled && self.filled_body().is_some();
        let key = (self, stroke_q, line_cap, use_filled);

        if let Ok(cache) = svg_cache().read()
            && let Some(bytes) = cache.get(&key)
        {
            return Arc::clone(bytes);
        }

        let built = if use_filled {
            let body = self.filled_body().expect("checked above");
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="{clamped:.2}" stroke-linecap="{}" stroke-linejoin="{}">{body}</svg>"#,
                line_cap.cap_attr(),
                line_cap.join_attr()
            )
        } else {
            let raw = std::str::from_utf8(self.svg_bytes()).expect("embedded svg must be UTF-8");
            let body = extract_svg_body(raw);
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{clamped:.2}" stroke-linecap="{}" stroke-linejoin="{}">{body}</svg>"#,
                line_cap.cap_attr(),
                line_cap.join_attr()
            )
        };
        let arc: Arc<[u8]> = built.into_bytes().into();
        if let Ok(mut cache) = svg_cache().write() {
            cache.insert(key, Arc::clone(&arc));
        }
        arc
    }
}

#[cfg(feature = "gpui")]
mod element {
    use super::{IconLineCap, IconName};
    use gpui::prelude::{IntoElement, RenderOnce, Styled};
    use gpui::{App, Pixels, Rgba, Transformation, Window, px, size, svg};

    /// Vector icon rendered directly from bundled Lucide SVG bytes via `gpui::svg()`.
    #[derive(IntoElement)]
    pub struct Icon {
        name: IconName,
        size: Pixels,
        color: Option<Rgba>,
        stroke_width: f32,
        line_cap: IconLineCap,
        filled: bool,
        rtl: bool,
    }

    impl Icon {
        /// Create an icon sized at `16 px` with default Lucide `2.0` round stroke.
        pub fn new(name: IconName) -> Self {
            Self {
                name,
                size: px(16.0),
                color: None,
                stroke_width: 2.0,
                line_cap: IconLineCap::Round,
                filled: false,
                rtl: false,
            }
        }

        /// Set square icon dimensions.
        pub fn size(mut self, size: Pixels) -> Self {
            self.size = size;
            self
        }

        /// Set explicit tint color. When unset, inherits `text_color` from its parent.
        pub fn color(mut self, color: Rgba) -> Self {
            self.color = Some(color);
            self
        }

        /// Override SVG stroke width in `24x24` viewBox units.
        pub fn stroke_width(mut self, width: f32) -> Self {
            self.stroke_width = width;
            self
        }

        /// Override stroke cap and join geometry.
        pub fn line_cap(mut self, line_cap: IconLineCap) -> Self {
            self.line_cap = line_cap;
            self
        }

        /// Use the filled glyph variant when available.
        pub fn filled(mut self, filled: bool) -> Self {
            self.filled = filled;
            self
        }

        /// Mirror directional icons horizontally when `true`.
        pub fn rtl(mut self, rtl: bool) -> Self {
            self.rtl = rtl;
            self
        }
    }

    impl RenderOnce for Icon {
        fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
            let mut el = if (self.stroke_width - 2.0).abs() < 0.01
                && self.line_cap == IconLineCap::Round
                && !self.filled
            {
                svg().data(self.name.svg_bytes())
            } else {
                let bytes =
                    self.name
                        .render_svg_bytes(self.stroke_width, self.line_cap, self.filled);
                svg().data(&bytes)
            }
            .w(self.size)
            .h(self.size)
            .flex_shrink_0();

            if self.rtl && self.name.is_directional() {
                el = el.with_transformation(Transformation::scale(size(-1.0, 1.0)));
            }
            if let Some(color) = self.color {
                el = el.text_color(color);
            }
            el
        }
    }
}

#[cfg(feature = "gpui")]
pub use element::Icon;

#[cfg(test)]
mod tests {
    use super::{IconLineCap, IconName};

    #[test]
    fn all_icons_have_valid_svg_and_round_trip_ids() {
        assert!(IconName::all().len() >= 30);
        for &icon in IconName::all() {
            let id = icon.as_str();
            assert_eq!(
                IconName::from_id(id),
                Some(icon),
                "round-trip failed for {id}"
            );
            let bytes = icon.svg_bytes();
            let text = std::str::from_utf8(bytes).expect("svg must be UTF-8");
            assert!(text.contains("<svg"), "{id} missing <svg");
            assert!(
                text.contains("viewBox=\"0 0 24 24\""),
                "{id} missing 24x24 viewBox"
            );
            assert!(
                text.contains("stroke=\"currentColor\""),
                "{id} missing currentColor stroke"
            );
            assert!(text.contains("</svg>"), "{id} missing </svg>");
        }
    }

    #[test]
    fn templated_svg_applies_stroke_width_cap_filled_and_caches() {
        let a = IconName::Settings.render_svg_bytes(1.5, IconLineCap::Square, false);
        let b = IconName::Settings.render_svg_bytes(1.5, IconLineCap::Square, false);
        assert!(std::sync::Arc::ptr_eq(&a, &b));
        let txt = std::str::from_utf8(&a).unwrap();
        assert!(txt.contains("stroke-width=\"1.50\""));
        assert!(txt.contains("stroke-linecap=\"square\""));
        assert!(txt.contains("stroke-linejoin=\"miter\""));

        let filled = IconName::Play.render_svg_bytes(1.75, IconLineCap::Round, true);
        let filled_txt = std::str::from_utf8(&filled).unwrap();
        assert!(filled_txt.contains("fill=\"currentColor\""));
    }

    #[test]
    fn directional_icons_and_halos_are_classified() {
        assert!(IconName::ChevronLeft.is_directional());
        assert!(IconName::ChevronRight.is_directional());
        assert!(IconName::ExternalLink.is_directional());
        assert!(!IconName::Settings.is_directional());
        assert!(IconName::Info.halo_svg_bytes().is_some());
        assert!(IconName::Warning.halo_svg_bytes().is_some());
        assert!(IconName::Close.halo_svg_bytes().is_none());
    }
}
