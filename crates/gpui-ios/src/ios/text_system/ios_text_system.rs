use super::font::font_style_to_fontkit;
use super::font::font_weight_to_fontkit;
use super::ios_text_system_state::{IosTextSystemState, next_ios_text_system_id};
use super::misc::lenient_font_attributes;
use super::misc::metrics_to_font_metrics;
use super::misc::rectf_to_bounds_f32;
use super::misc::vec2f_to_size_f32;
use super::types::FontKey;
use font_kit::{source::SystemSource, sources::mem::MemSource};
use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, Pixels,
    PlatformTextSystem, RenderGlyphParams, Result, Size, TextRenderingMode,
};
use parking_lot::RwLock;
use smallvec::SmallVec;
use std::collections::HashMap;
use std::sync::Arc;
use std::{borrow::Cow, char};

pub struct IosTextSystem(pub(super) RwLock<IosTextSystemState>);

impl IosTextSystem {
    pub fn new() -> Self {
        Self(RwLock::new(IosTextSystemState {
            instance_id: next_ios_text_system_id(),
            memory_source: MemSource::empty(),
            system_source: SystemSource::new(),
            fonts: Vec::new(),
            font_selections: HashMap::default(),
            font_ids_by_postscript_name: HashMap::default(),
            font_ids_by_font_key: HashMap::default(),
            postscript_names_by_font_id: HashMap::default(),
            is_emoji: Vec::new(),
            layout_cache: Default::default(),
        }))
    }
}

impl Default for IosTextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformTextSystem for IosTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.0.write().add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let collection = core_text::font_collection::create_for_all_families();
        let Some(descriptors) = collection.get_descriptors() else {
            return names;
        };
        for descriptor in descriptors.into_iter() {
            names.extend(lenient_font_attributes::family_name(&descriptor));
        }
        if let Ok(fonts_in_memory) = self.0.read().memory_source.all_families() {
            names.extend(fonts_in_memory);
        }
        names
    }

    fn font_id(&self, font: &Font) -> Result<FontId> {
        if let Some(&font_id) = self.0.read().font_selections.get(font) {
            return Ok(font_id);
        }
        let mut lock = self.0.write();
        if let Some(&font_id) = lock.font_selections.get(font) {
            return Ok(font_id);
        }
        let font_key = FontKey {
            font_family: font.family.clone(),
            font_features: font.features.clone(),
            font_fallbacks: font.fallbacks.clone(),
        };
        let candidates: Arc<[FontId]> =
            if let Some(font_ids) = lock.font_ids_by_font_key.get(&font_key) {
                Arc::clone(font_ids)
            } else {
                let font_ids =
                    lock.load_family(&font.family, &font.features, font.fallbacks.as_ref())?;
                lock.font_ids_by_font_key
                    .insert(font_key.clone(), Arc::clone(&font_ids));
                font_ids
            };
        let candidate_properties: SmallVec<[font_kit::properties::Properties; 4]> = candidates
            .iter()
            .map(|font_id| lock.fonts[font_id.0].properties())
            .collect();
        let ix = font_kit::matching::find_best_match(
            &candidate_properties,
            &font_kit::properties::Properties {
                style: font_style_to_fontkit(font.style),
                weight: font_weight_to_fontkit(font.weight),
                stretch: Default::default(),
            },
        )?;
        let font_id = candidates[ix];
        lock.font_selections.insert(font.clone(), font_id);
        Ok(font_id)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        metrics_to_font_metrics(self.0.read().fonts[font_id.0].metrics())
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        Ok(rectf_to_bounds_f32(
            self.0.read().fonts[font_id.0].typographic_bounds(glyph_id.0)?,
        ))
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        let lock = self.0.read();
        let advance = lock.fonts[font_id.0].advance(glyph_id.0)?;
        Ok(vec2f_to_size_f32(advance))
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.read().glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.0.read().raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        glyph_id: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.read().rasterize_glyph(glyph_id, raster_bounds)
    }

    fn rasterize_glyph_into(
        &self,
        glyph_id: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
        output: &mut Vec<u8>,
    ) -> Result<Size<DevicePixels>> {
        self.0
            .read()
            .rasterize_glyph_into(glyph_id, raster_bounds, output)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, font_runs: &[FontRun]) -> Arc<LineLayout> {
        // Read-lock fast path checks only the current generation so entries
        // living in `previous` fall through to the write lock and get promoted
        // back into `current` instead of being evicted on the next swap.
        if let Some(layout) = self
            .0
            .read()
            .cached_layout_line_current(text, font_size, font_runs)
        {
            return layout;
        }
        self.0.write().layout_line(text, font_size, font_runs)
    }

    fn recommended_rendering_mode(
        &self,
        _font_id: FontId,
        _font_size: Pixels,
    ) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}
