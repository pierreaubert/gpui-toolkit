use gpui::*;
use std::borrow::Cow;
use std::rc::Rc;

/// Construct the GPUI [`Platform`] backend for the current OS.
///
/// Centralizing this here keeps the per-platform `gpui_macos` / `gpui_linux` /
/// `gpui_windows` deps confined to this single (`publish = false`) crate so
/// publishable consumers don't have to declare them. Examples and demos that
/// need a custom `Application::with_platform(...)` should call this helper
/// instead of inlining the cfg-cascade themselves.
///
/// # Errors
/// Returns an error if the backend cannot initialize or bundled fonts cannot register.
pub fn current_platform() -> Result<Rc<dyn gpui::Platform>, String> {
    let platform = current_platform_backend()?;
    // Make symbol coverage explicit on native, browser, and embedded hosts.
    let fonts = bundled_ui_fonts();
    if !fonts.is_empty() {
        platform
            .text_system()
            .add_fonts(fonts)
            .map_err(|error| format!("failed to register demo fonts: {error}"))?;
    }
    Ok(platform)
}

// The Windows backend constructor can fail, so the `Result` is only
// vacuous on the other targets.
#[allow(clippy::unnecessary_wraps)]
fn current_platform_backend() -> Result<Rc<dyn gpui::Platform>, String> {
    #[cfg(target_os = "macos")]
    {
        Ok(Rc::new(gpui_macos::MacPlatform::new(false)))
    }
    #[cfg(target_os = "linux")]
    {
        Ok(gpui_linux::current_platform(false))
    }
    #[cfg(target_os = "windows")]
    {
        gpui_windows::WindowsPlatform::new(false)
            .map(|p| Rc::new(p) as Rc<dyn gpui::Platform>)
            .map_err(|e| format!("failed to create Windows platform: {e:?}"))
    }
    #[cfg(any(target_os = "ios", target_os = "tvos"))]
    {
        Ok(gpui_ios::current_platform(false))
    }
    #[cfg(target_os = "android")]
    {
        Ok(gpui_android::current_platform(false))
    }
    #[cfg(target_family = "wasm")]
    {
        Ok(Rc::new(gpui_web::WebPlatform::new(true)))
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "ios",
        target_os = "tvos",
        target_os = "android",
        target_family = "wasm"
    )))]
    {
        compile_error!("unsupported platform for gpui-miniapp")
    }
}

/// Cached `window.location.search` string captured once at WASM startup.
#[cfg(target_family = "wasm")]
fn cached_location_search() -> &'static str {
    static SEARCH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SEARCH
        .get_or_init(|| {
            web_sys::window()
                .and_then(|window| window.location().search().ok())
                .unwrap_or_default()
        })
        .as_str()
}

/// Initialize browser-side logging, panic hooks, and cached query string.
/// Call once from the `#[wasm_bindgen(start)]` entry point before constructing
/// the platform.
#[cfg(target_family = "wasm")]
pub fn web_init() {
    console_error_panic_hook::set_once();
    gpui_web::init_logging();
    let _ = cached_location_search();
}

/// Parse and percent-decode a query-string parameter from a raw `location.search` string.
///
/// Demo pages use this to select a deterministic initial story without
/// synthesizing pointer events against GPUI's single canvas. Values used by
/// the showcase catalog are ASCII slugs, so a small parser is preferable to
/// pulling a URL parser into every wasm demo.
#[cfg(any(test, target_family = "wasm"))]
pub(super) fn parse_query_param_cow<'a>(search: &'a str, name: &str) -> Option<Cow<'a, str>> {
    let raw = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))?;
    if raw.as_bytes().iter().any(|&b| b == b'%' || b == b'+') {
        decode_query_component(raw).map(Cow::Owned)
    } else {
        Some(Cow::Borrowed(raw))
    }
}

/// Read and percent-decode a query-string parameter from the hosting page.
///
/// Reads from the `location.search` string cached once at WASM startup rather
/// than crossing the DOM boundary on every lookup.
#[cfg(target_family = "wasm")]
pub fn web_query_param(name: &str) -> Option<String> {
    parse_query_param_cow(cached_location_search(), name).map(Cow::into_owned)
}

#[cfg(any(test, target_family = "wasm"))]
pub(super) fn decode_query_component(value: &str) -> Option<String> {
    fn hex(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let bytes = value.as_bytes();
    if !bytes.iter().any(|&b| b == b'%' || b == b'+') {
        return Some(value.to_owned());
    }
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            b'%' => {
                let high = *bytes.get(index + 1)?;
                let low = *bytes.get(index + 2)?;
                decoded.push(hex(high)? << 4 | hex(low)?);
                index += 3;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

/// Map a raw `style=` query value to a design language.
///
/// Returns `None` for missing or unknown values so callers keep the
/// platform default. Pure over strings so unit tests cover it on every
/// platform; the wasm entry points feed it `web_query_param("style")`.
pub fn design_language_from_param(value: Option<&str>) -> Option<gpui_design::DesignLanguage> {
    use gpui_design::DesignLanguage;
    let value = value?;
    if value.is_empty() {
        return None;
    }
    if let Some(language) = DesignLanguage::all()
        .iter()
        .copied()
        .find(|language| language.as_str().eq_ignore_ascii_case(value))
    {
        return Some(language);
    }
    if value.eq_ignore_ascii_case("apple") || value.eq_ignore_ascii_case("apple_hig_macos") {
        Some(DesignLanguage::Macos)
    } else if value.eq_ignore_ascii_case("gtk") || value.eq_ignore_ascii_case("gnome") {
        Some(DesignLanguage::Adwaita)
    } else if value.eq_ignore_ascii_case("kde") {
        Some(DesignLanguage::Breeze)
    } else {
        None
    }
}

/// Resolve the optional `style=` query parameter used by generated demo URLs.
#[cfg(target_family = "wasm")]
pub fn web_initial_design_style() -> Option<gpui_design::DesignLanguage> {
    design_language_from_param(parse_query_param_cow(cached_location_search(), "style").as_deref())
}

/// Map a raw `theme=` query value to a [`ThemeVariant`](gpui_ui_kit::theme::ThemeVariant).
#[cfg(any(test, target_family = "wasm"))]
pub(super) fn theme_variant_from_param(value: Option<&str>) -> gpui_ui_kit::theme::ThemeVariant {
    use gpui_ui_kit::theme::ThemeVariant;
    let Some(value) = value else {
        return ThemeVariant::Dark;
    };
    if value.eq_ignore_ascii_case("light") {
        ThemeVariant::Light
    } else if value.eq_ignore_ascii_case("midnight") {
        ThemeVariant::Midnight
    } else if value.eq_ignore_ascii_case("forest") {
        ThemeVariant::Forest
    } else if value.eq_ignore_ascii_case("black-and-white")
        || value.eq_ignore_ascii_case("black_and_white")
    {
        ThemeVariant::BlackAndWhite
    } else if value.eq_ignore_ascii_case("onyx") {
        ThemeVariant::Onyx
    } else if value.eq_ignore_ascii_case("carbon-white")
        || value.eq_ignore_ascii_case("carbon_white")
    {
        ThemeVariant::CarbonWhite
    } else if value.eq_ignore_ascii_case("carbon-gray-10")
        || value.eq_ignore_ascii_case("carbon_gray_10")
    {
        ThemeVariant::CarbonGray10
    } else if value.eq_ignore_ascii_case("carbon-gray-90")
        || value.eq_ignore_ascii_case("carbon_gray_90")
    {
        ThemeVariant::CarbonGray90
    } else if value.eq_ignore_ascii_case("carbon-gray-100")
        || value.eq_ignore_ascii_case("carbon_gray_100")
    {
        ThemeVariant::CarbonGray100
    } else {
        ThemeVariant::Dark
    }
}

/// Resolve the optional `theme=` query parameter used by generated demo URLs.
#[cfg(target_family = "wasm")]
pub fn web_initial_theme() -> gpui_ui_kit::theme::ThemeVariant {
    theme_variant_from_param(parse_query_param_cow(cached_location_search(), "theme").as_deref())
}

/// Mark the GPUI page ready for browser automation after its window has been
/// opened. The capture harness still waits for a canvas and an additional
/// settle period, but this removes the fragile fixed boot-only sleep.
#[cfg(target_family = "wasm")]
pub fn web_mark_ready() {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if let Some(root) = document.document_element() {
        let _ = root.set_attribute("data-gpui-ready", "true");
    }
}

#[cfg(any(feature = "bundled-fonts", feature = "minimal-font"))]
pub(crate) const IBM_PLEX_SANS_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");

#[cfg(feature = "bundled-fonts")]
pub(crate) const LILEX_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/lilex/Lilex-Regular.ttf");

/// Bundled UI font data shared by every `MiniApp` shell.
///
/// - With the default `bundled-fonts` feature: returns all 9 embedded IBM Plex
///   Sans, Lilex, and `DejaVu` Sans faces (~2.3 MB) so native and browser
///   harnesses resolve identical families instead of falling back to system
///   fonts.
/// - With `minimal-font` (and `bundled-fonts` disabled): returns only
///   IBM Plex Sans Regular (~196 KB) to shrink minimal WASM bundles by >2 MB.
/// - With neither feature enabled: returns an empty vector.
///
/// # Examples
///
/// Feed the bytes to any [`PlatformTextSystem`](gpui::PlatformTextSystem):
///
/// ```ignore
/// let text_system = gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans");
/// text_system.add_fonts(gpui_miniapp::bundled_ui_fonts()).unwrap();
/// ```
pub fn bundled_ui_fonts() -> Vec<Cow<'static, [u8]>> {
    #[cfg(feature = "bundled-fonts")]
    {
        vec![
            Cow::Borrowed(include_bytes!("../../assets/fonts/dejavu/DejaVuSans.ttf").as_slice()),
            Cow::Borrowed(IBM_PLEX_SANS_REGULAR),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(LILEX_REGULAR),
            Cow::Borrowed(include_bytes!("../../assets/fonts/lilex/Lilex-Bold.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../../assets/fonts/lilex/Lilex-Italic.ttf").as_slice()),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/lilex/Lilex-BoldItalic.ttf").as_slice(),
            ),
        ]
    }
    #[cfg(all(not(feature = "bundled-fonts"), feature = "minimal-font"))]
    {
        vec![Cow::Borrowed(IBM_PLEX_SANS_REGULAR)]
    }
    #[cfg(not(any(feature = "bundled-fonts", feature = "minimal-font")))]
    {
        Vec::new()
    }
}
