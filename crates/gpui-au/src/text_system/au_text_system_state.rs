use super::misc::apply_features_and_fallbacks;
use super::misc::kCGImageAlphaOnly;
use super::misc::recti_to_bounds_device_pixels;
use super::string_index_converter::StringIndexConverter;
use super::types::FontKey;
use anyhow::anyhow;
use core_foundation::{
    attributed_string::CFMutableAttributedString,
    base::{CFRange, TCFType},
    number::CFNumber,
    string::CFString,
};
use core_graphics::{
    base::{CGFloat, CGGlyph, kCGImageAlphaPremultipliedLast},
    color_space::CGColorSpace,
    context::{CGContext, CGTextDrawingMode},
    geometry::CGPoint,
};
use core_text::{
    font::CTFont,
    font_descriptor::{
        kCTFontSlantTrait, kCTFontSymbolicTrait, kCTFontWeightTrait, kCTFontWidthTrait,
    },
    line::CTLine,
    string_attributes::kCTFontAttributeName,
};
use font_kit::{
    font::Font as FontKitFont, handle::Handle, hinting::HintingOptions, source::SystemSource,
    sources::mem::MemSource,
};
use gpui::{
    Bounds, DevicePixels, Font, FontFallbacks, FontFeatures, FontId, FontRun, GlyphId, LineLayout,
    Pixels, RenderGlyphParams, Result, SUBPIXEL_VARIANTS_X, ShapedGlyph, ShapedRun, Size, point,
    px,
};
use pathfinder_geometry::transform2d::Transform2F;
use smallvec::SmallVec;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{borrow::Borrow, borrow::Cow, char, sync::Arc};

struct TwoGenCache<K, V> {
    current: HashMap<K, V>,
    previous: HashMap<K, V>,
}

impl<K, V> TwoGenCache<K, V> {
    fn new() -> Self {
        Self {
            current: HashMap::new(),
            previous: HashMap::new(),
        }
    }

    fn rotate(&mut self) {
        self.previous.clear();
        std::mem::swap(&mut self.current, &mut self.previous);
    }
}

#[derive(Default)]
pub(super) struct LayoutCache {
    current: HashMap<LayoutCacheKey, Arc<LineLayout>>,
    previous: HashMap<LayoutCacheKey, Arc<LineLayout>>,
}

impl LayoutCache {
    const GENERATION_CAPACITY: usize = 512;

    pub(super) fn get(&self, key: &dyn AsLayoutCacheKeyRef) -> Option<&Arc<LineLayout>> {
        self.current.get(key).or_else(|| self.previous.get(key))
    }

    pub(super) fn get_current(&self, key: &dyn AsLayoutCacheKeyRef) -> Option<&Arc<LineLayout>> {
        self.current.get(key)
    }

    pub(super) fn get_and_promote(
        &mut self,
        key_ref: &dyn AsLayoutCacheKeyRef,
    ) -> Option<Arc<LineLayout>> {
        if let Some(found) = self.current.get(key_ref) {
            return Some(Arc::clone(found));
        }
        if let Some((key, value)) = self.previous.remove_entry(key_ref) {
            let cloned = Arc::clone(&value);
            self.insert(key, value);
            return Some(cloned);
        }
        None
    }

    pub(super) fn insert(&mut self, key: LayoutCacheKey, value: Arc<LineLayout>) {
        if self.current.len() >= Self::GENERATION_CAPACITY {
            self.previous.clear();
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        self.current.insert(key, value);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.current.len() + self.previous.len()
    }
}

static NEXT_TEXT_SYSTEM_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_text_system_instance_id() -> u64 {
    NEXT_TEXT_SYSTEM_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
}

thread_local! {
    /// Reusable CTFonts for glyph rendering at a given `(instance_id, font_id, font_size)`
    /// (2-gen bounded). Keying by `instance_id` prevents cross-instance `FontId` collisions
    /// when multiple or recreated `AuTextSystem` instances share a thread.
    static GLYPH_FONT_CACHE: RefCell<TwoGenCache<(u64, usize, u32), CTFont>> =
        RefCell::new(TwoGenCache::new());
    /// Reusable Core Graphics color spaces for glyph rasterization.
    static GLYPH_COLOR_SPACES: RefCell<Option<(CGColorSpace, CGColorSpace)>> = const { RefCell::new(None) };
}

#[derive(Clone, Debug)]
pub(super) struct LayoutCacheKey {
    text: Arc<str>,
    font_size: Pixels,
    runs: SmallVec<[FontRun; 2]>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub(super) struct LayoutCacheKeyRef<'a> {
    text: &'a str,
    font_size: Pixels,
    runs: &'a [FontRun],
}

pub(super) trait AsLayoutCacheKeyRef {
    fn as_layout_cache_key_ref(&self) -> LayoutCacheKeyRef<'_>;
}

impl AsLayoutCacheKeyRef for LayoutCacheKey {
    fn as_layout_cache_key_ref(&self) -> LayoutCacheKeyRef<'_> {
        LayoutCacheKeyRef {
            text: &self.text,
            font_size: self.font_size,
            runs: &self.runs,
        }
    }
}

impl AsLayoutCacheKeyRef for LayoutCacheKeyRef<'_> {
    fn as_layout_cache_key_ref(&self) -> LayoutCacheKeyRef<'_> {
        *self
    }
}

impl PartialEq for dyn AsLayoutCacheKeyRef + '_ {
    fn eq(&self, other: &dyn AsLayoutCacheKeyRef) -> bool {
        self.as_layout_cache_key_ref() == other.as_layout_cache_key_ref()
    }
}

impl Eq for dyn AsLayoutCacheKeyRef + '_ {}

impl Hash for dyn AsLayoutCacheKeyRef + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_layout_cache_key_ref().hash(state);
    }
}

impl PartialEq for LayoutCacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_layout_cache_key_ref() == other.as_layout_cache_key_ref()
    }
}

impl Eq for LayoutCacheKey {}

impl Hash for LayoutCacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_layout_cache_key_ref().hash(state);
    }
}

impl<'a> Borrow<dyn AsLayoutCacheKeyRef + 'a> for LayoutCacheKey {
    fn borrow(&self) -> &(dyn AsLayoutCacheKeyRef + 'a) {
        self as &dyn AsLayoutCacheKeyRef
    }
}

pub(super) struct AuTextSystemState {
    pub(super) instance_id: u64,
    pub(super) memory_source: MemSource,
    pub(super) system_source: SystemSource,
    pub(super) fonts: Vec<FontKitFont>,
    pub(super) font_selections: HashMap<Font, FontId>,
    pub(super) font_ids_by_postscript_name: HashMap<String, FontId>,
    pub(super) font_ids_by_font_key: HashMap<Arc<FontKey>, SmallVec<[FontId; 4]>>,
    pub(super) postscript_names_by_font_id: HashMap<FontId, String>,
    pub(super) is_emoji: Vec<bool>,
    pub(super) layout_cache: LayoutCache,
}

impl Drop for AuTextSystemState {
    fn drop(&mut self) {
        let id = self.instance_id;
        let _ = GLYPH_FONT_CACHE.try_with(|cache| {
            let mut cache = cache.borrow_mut();
            cache.current.retain(|&(inst, _, _), _| inst != id);
            cache.previous.retain(|&(inst, _, _), _| inst != id);
        });
    }
}

impl AuTextSystemState {
    pub(super) fn glyph_font(&self, font_id: FontId, font_size: Pixels) -> CTFont {
        let key = (self.instance_id, font_id.0, f32::from(font_size).to_bits());
        GLYPH_FONT_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(found) = cache.current.get(&key) {
                return found.clone();
            }
            if let Some(found) = cache.previous.remove(&key) {
                if cache.current.len() >= 256 {
                    cache.rotate();
                }
                cache.current.insert(key, found.clone());
                return found;
            }
            let created = self.fonts[font_id.0]
                .native_font()
                .clone_with_font_size(f32::from(font_size) as CGFloat);
            if cache.current.len() >= 256 {
                cache.rotate();
            }
            cache.current.insert(key, created.clone());
            created
        })
    }

    pub(super) fn add_fonts(&mut self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        let fonts = fonts
            .into_iter()
            .map(|bytes| match bytes {
                Cow::Borrowed(embedded_font) => {
                    // SAFETY: `embedded_font` is `&'static`, so the data
                    // provider's borrow can never outlive the bytes.
                    let data_provider = unsafe {
                        core_graphics::data_provider::CGDataProvider::from_slice(embedded_font)
                    };
                    let font = core_graphics::font::CGFont::from_data_provider(data_provider)
                        .map_err(|()| anyhow!("Could not load an embedded font."))?;
                    let font = font_kit::loaders::core_text::Font::from_core_graphics_font(font);
                    Ok(Handle::from_native(&font))
                }
                Cow::Owned(bytes) => Ok(Handle::from_memory(Arc::new(bytes), 0)),
            })
            .collect::<Result<Vec<_>>>()?;
        self.memory_source.add_fonts(fonts.into_iter())?;
        Ok(())
    }

    pub(super) fn load_family(
        &mut self,
        name: &str,
        features: &FontFeatures,
        fallbacks: Option<&FontFallbacks>,
    ) -> Result<SmallVec<[FontId; 4]>> {
        let mut font_ids = SmallVec::new();
        // Map virtual font names to iOS equivalents.
        // gpui uses ".SystemUIFont", gpui-ui-kit theme uses ".SystemUI" — both
        // must resolve to the iOS system font (.AppleSystemUIFont = San Francisco).
        let name = gpui::font_name_with_fallbacks(name, ".AppleSystemUIFont");
        let name = match name {
            ".SystemUI" => ".AppleSystemUIFont",
            _ => name,
        };
        let family = self
            .memory_source
            .select_family_by_name(name)
            .or_else(|_| self.system_source.select_family_by_name(name))?;
        for font in family.fonts() {
            let mut font = font.load()?;
            apply_features_and_fallbacks(&mut font, features, fallbacks);
            {
                let has_m_glyph = font.glyph_for_char('m').is_some();
                let is_segoe_fluent_icons = font.full_name() == "Segoe Fluent Icons";
                if !has_m_glyph && !is_segoe_fluent_icons {
                    log::warn!(
                        "font '{}' has no 'm' character and was not loaded",
                        font.full_name()
                    );
                    continue;
                }
            }
            let traits = font.native_font().all_traits();
            // SAFETY: `traits` is a live traits dictionary; `get` borrows
            // from it and each `downcast` validates the value type.
            if unsafe {
                !(traits
                    .get(kCTFontSymbolicTrait)
                    .downcast::<CFNumber>()
                    .is_some()
                    && traits
                        .get(kCTFontWidthTrait)
                        .downcast::<CFNumber>()
                        .is_some()
                    && traits
                        .get(kCTFontWeightTrait)
                        .downcast::<CFNumber>()
                        .is_some()
                    && traits
                        .get(kCTFontSlantTrait)
                        .downcast::<CFNumber>()
                        .is_some())
            } {
                log::error!(
                    "Failed to read traits for font {}",
                    font.postscript_name().as_deref().unwrap_or("<unknown>")
                );
                continue;
            }
            let font_id = FontId(self.fonts.len());
            font_ids.push(font_id);
            let postscript_name = font.postscript_name();
            let is_emoji = postscript_name.as_deref() == Some("AppleColorEmoji")
                || postscript_name.as_deref() == Some(".AppleColorEmojiUI");
            if let Some(postscript_name) = postscript_name {
                self.font_ids_by_postscript_name
                    .insert(postscript_name.clone(), font_id);
                self.postscript_names_by_font_id
                    .insert(font_id, postscript_name);
            } else {
                log::warn!(
                    "Font '{}' has no PostScript name; skipping name-based lookups",
                    font.full_name()
                );
            }
            self.is_emoji.push(is_emoji);
            self.fonts.push(font);
        }
        Ok(font_ids)
    }

    pub(super) fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.fonts[font_id.0].glyph_for_char(ch).map(GlyphId)
    }

    pub(super) fn id_for_native_font(&mut self, requested_font: CTFont) -> FontId {
        let postscript_name = requested_font.postscript_name();
        if let Some(font_id) = self.font_ids_by_postscript_name.get(&postscript_name) {
            *font_id
        } else {
            let font_id = FontId(self.fonts.len());
            let is_emoji =
                postscript_name == "AppleColorEmoji" || postscript_name == ".AppleColorEmojiUI";
            self.font_ids_by_postscript_name
                .insert(postscript_name.clone(), font_id);
            self.postscript_names_by_font_id
                .insert(font_id, postscript_name);
            self.is_emoji.push(is_emoji);
            self.fonts
                .push(font_kit::font::Font::from_core_graphics_font(
                    requested_font.copy_to_CGFont(),
                ));
            font_id
        }
    }

    pub(super) fn is_emoji(&self, font_id: FontId) -> bool {
        self.is_emoji.get(font_id.0).copied().unwrap_or(false)
    }

    pub(super) fn raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let font = &self.fonts[params.font_id.0];
        let scale = Transform2F::from_scale(params.scale_factor);
        Ok(recti_to_bounds_device_pixels(font.raster_bounds(
            params.glyph_id.0,
            params.font_size.into(),
            scale,
            HintingOptions::None,
            font_kit::canvas::RasterizationOptions::GrayscaleAa,
        )?))
    }

    pub(super) fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        glyph_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        let mut bitmap = Vec::new();
        let size = self.rasterize_glyph_into(params, glyph_bounds, &mut bitmap)?;
        Ok((size, bitmap))
    }

    pub(super) fn rasterize_glyph_into(
        &self,
        params: &RenderGlyphParams,
        glyph_bounds: Bounds<DevicePixels>,
        bitmap: &mut Vec<u8>,
    ) -> Result<Size<DevicePixels>> {
        if glyph_bounds.size.width.0 == 0 || glyph_bounds.size.height.0 == 0 {
            anyhow::bail!("glyph bounds are empty");
        }
        let mut bitmap_size = glyph_bounds.size;
        if params.subpixel_variant.x > 0 {
            bitmap_size.width += DevicePixels(1);
        }
        if params.subpixel_variant.y > 0 {
            bitmap_size.height += DevicePixels(1);
        }
        let bitmap_size = bitmap_size;
        let needed = if params.is_emoji {
            bitmap_size.width.0 as usize * 4 * bitmap_size.height.0 as usize
        } else {
            bitmap_size.width.0 as usize * bitmap_size.height.0 as usize
        };
        bitmap.resize(needed, 0);

        let req_width = bitmap_size.width.0 as usize;
        let req_height = bitmap_size.height.0 as usize;
        let is_emoji = params.is_emoji;

        // Draw directly into the caller-retained atlas upload buffer. The
        // CGContext is dropped before the Vec can move or resize, so Core
        // Graphics never retains a pointer into reusable Rust storage.
        bitmap.fill(0);
        let color_space = GLYPH_COLOR_SPACES.with(|spaces| {
            let mut spaces = spaces.borrow_mut();
            let (rgb, gray) = spaces.get_or_insert_with(|| {
                (
                    CGColorSpace::create_device_rgb(),
                    CGColorSpace::create_device_gray(),
                )
            });
            if is_emoji { rgb.clone() } else { gray.clone() }
        });
        let (alpha_info, bytes_per_row) = if is_emoji {
            (kCGImageAlphaPremultipliedLast, req_width * 4)
        } else {
            (kCGImageAlphaOnly, req_width)
        };
        let cx = CGContext::create_bitmap_context(
            Some(bitmap.as_mut_ptr().cast()),
            req_width,
            req_height,
            8,
            bytes_per_row,
            &color_space,
            alpha_info,
        );
        cx.save();
        cx.translate(
            -glyph_bounds.origin.x.0 as CGFloat,
            (glyph_bounds.origin.y.0 + glyph_bounds.size.height.0) as CGFloat,
        );
        cx.scale(
            params.scale_factor as CGFloat,
            params.scale_factor as CGFloat,
        );
        let subpixel_shift = params
            .subpixel_variant
            .map(|v| f32::from(v) / f32::from(SUBPIXEL_VARIANTS_X));
        cx.set_text_drawing_mode(CGTextDrawingMode::CGTextFill);
        cx.set_gray_fill_color(0.0, 1.0);
        cx.set_allows_antialiasing(true);
        cx.set_should_antialias(true);
        cx.set_allows_font_subpixel_positioning(true);
        cx.set_should_subpixel_position_fonts(true);
        cx.set_allows_font_subpixel_quantization(false);
        cx.set_should_subpixel_quantize_fonts(false);
        self.glyph_font(params.font_id, params.font_size)
            .draw_glyphs(
                &[params.glyph_id.0 as CGGlyph],
                &[CGPoint::new(
                    (subpixel_shift.x / params.scale_factor) as CGFloat,
                    (subpixel_shift.y / params.scale_factor) as CGFloat,
                )],
                cx.clone(),
            );
        cx.restore();
        drop(cx);
        if is_emoji {
            for pixel in bitmap.as_chunks_mut::<4>().0 {
                gpui::swap_rgba_pa_to_bgra(pixel);
            }
        }
        Ok(bitmap_size)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn cached_layout_line(
        &self,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
    ) -> Option<Arc<LineLayout>> {
        let key_ref = LayoutCacheKeyRef {
            text,
            font_size,
            runs: font_runs,
        };
        self.layout_cache
            .get(&key_ref as &dyn AsLayoutCacheKeyRef)
            .cloned()
    }

    /// Fast read-only lookup restricted to the current generation so hits in
    /// `previous` fall through to `layout_line` and get promoted into `current`.
    pub(super) fn cached_layout_line_current(
        &self,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
    ) -> Option<Arc<LineLayout>> {
        let key_ref = LayoutCacheKeyRef {
            text,
            font_size,
            runs: font_runs,
        };
        self.layout_cache
            .get_current(&key_ref as &dyn AsLayoutCacheKeyRef)
            .cloned()
    }

    pub(super) fn layout_line(
        &mut self,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
    ) -> Arc<LineLayout> {
        let key_ref = LayoutCacheKeyRef {
            text,
            font_size,
            runs: font_runs,
        };
        if let Some(cached) = self
            .layout_cache
            .get_and_promote(&key_ref as &dyn AsLayoutCacheKeyRef)
        {
            return cached;
        }

        let key = LayoutCacheKey {
            text: text.into(),
            font_size,
            runs: font_runs.iter().copied().collect(),
        };
        let result = Arc::new(self.layout_line_uncached(text, font_size, font_runs));
        self.layout_cache.insert(key, Arc::clone(&result));
        result
    }

    fn layout_line_uncached(
        &mut self,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
    ) -> LineLayout {
        let mut string = CFMutableAttributedString::new();
        let mut max_ascent = 0.0f32;
        let mut max_descent = 0.0f32;
        {
            let mut text = text;
            let mut break_ligature = true;
            for run in font_runs {
                let text_run;
                (text_run, text) = text.split_at(run.len);
                let utf16_start = string.char_len();
                string.replace_str(&CFString::new(text_run), CFRange::init(utf16_start, 0));
                let utf16_end = string.char_len();
                let length = utf16_end - utf16_start;
                let cf_range = CFRange::init(utf16_start, length);
                let font = &self.fonts[run.font_id.0];
                let font_metrics = font.metrics();
                let font_scale = font_size.as_f32() / font_metrics.units_per_em as f32;
                max_ascent = max_ascent.max(font_metrics.ascent * font_scale);
                max_descent = max_descent.max(-font_metrics.descent * font_scale);
                let run_font_size = if break_ligature {
                    px(font_size.as_f32().next_up())
                } else {
                    font_size
                };
                // SAFETY: `cf_range` addresses the live mutable string and
                // the font outlives the `set_attribute` call.
                unsafe {
                    string.set_attribute(
                        cf_range,
                        kCTFontAttributeName,
                        &self.glyph_font(run.font_id, run_font_size),
                    );
                };
                break_ligature = !break_ligature;
            }
        }
        let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
        let glyph_runs = line.glyph_runs();
        let mut runs = <Vec<ShapedRun>>::with_capacity(glyph_runs.len() as usize);
        let mut ix_converter = StringIndexConverter::new(text);
        for run in &glyph_runs {
            let attributes = run.attributes().unwrap();
            // SAFETY: the font attribute was set on every run above; `get`
            // borrows the live dictionary and `downcast` validates the type.
            let font = unsafe {
                attributes
                    .get(kCTFontAttributeName)
                    .downcast::<CTFont>()
                    .unwrap()
            };
            let font_id = self.id_for_native_font(font);
            let is_emoji = self.is_emoji(font_id);
            let glyphs = match runs.last_mut() {
                Some(run) if run.font_id == font_id => &mut run.glyphs,
                _ => {
                    runs.push(ShapedRun {
                        font_id,
                        glyphs: Vec::with_capacity(run.glyph_count().try_into().unwrap_or(0)),
                    });
                    &mut runs.last_mut().unwrap().glyphs
                }
            };
            for ((&glyph_id, position), &glyph_utf16_ix) in run
                .glyphs()
                .iter()
                .zip(run.positions().iter())
                .zip(run.string_indices().iter())
            {
                let glyph_utf16_ix = usize::try_from(glyph_utf16_ix).unwrap();
                ix_converter.rewind_to_utf16_ix(glyph_utf16_ix);
                glyphs.push(ShapedGlyph {
                    id: GlyphId(u32::from(glyph_id)),
                    position: point(position.x as f32, position.y as f32).map(px),
                    index: ix_converter.utf8_ix,
                    is_emoji,
                });
            }
        }
        let typographic_bounds = line.get_typographic_bounds();
        LineLayout {
            runs,
            font_size,
            width: typographic_bounds.width.into(),
            ascent: max_ascent.into(),
            descent: max_descent.into(),
            len: text.len(),
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
