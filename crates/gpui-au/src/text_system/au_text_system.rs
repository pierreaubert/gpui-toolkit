use super::au_text_system_state::{AuTextSystemState, next_text_system_instance_id};
use super::font::font_style_to_fontkit;
use super::font::font_weight_to_fontkit;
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
use parking_lot::{Mutex, RwLock};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::{borrow::Cow, char};

static SHARED_AU_TEXT_SYSTEM: Mutex<Weak<AuTextSystem>> = Mutex::new(Weak::new());

pub struct AuTextSystem(pub(super) RwLock<AuTextSystemState>);

impl AuTextSystem {
    pub fn new() -> Self {
        Self(RwLock::new(AuTextSystemState {
            instance_id: next_text_system_instance_id(),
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

    /// Process-wide shared text system held via `Weak`.
    ///
    /// Created on the first AU plugin instance, reused by all subsequent
    /// instances in the host process, and cleanly released once the last
    /// instance drops its `Arc`.
    pub fn shared() -> Arc<Self> {
        let mut slot = SHARED_AU_TEXT_SYSTEM.lock();
        if let Some(existing) = slot.upgrade() {
            return existing;
        }
        let created = Arc::new(Self::new());
        *slot = Arc::downgrade(&created);
        created
    }
}

impl Default for AuTextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformTextSystem for AuTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.0.write().add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let collection = core_text::font_collection::create_for_all_families();
        let Some(descriptors) = collection.get_descriptors() else {
            return names;
        };
        for descriptor in &descriptors {
            names.extend(lenient_font_attributes::family_name(&descriptor));
        }
        if let Ok(fonts_in_memory) = self.0.read().memory_source.all_families() {
            names.extend(fonts_in_memory);
        }
        names
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        if let Some(&font_id) = self.0.read().font_selections.get(descriptor) {
            return Ok(font_id);
        }
        let mut lock = self.0.write();
        if let Some(&font_id) = lock.font_selections.get(descriptor) {
            return Ok(font_id);
        }
        let font_key = Arc::new(FontKey {
            family: descriptor.family.clone(),
            features: descriptor.features.clone(),
            fallbacks: descriptor.fallbacks.clone(),
        });
        let candidates: &SmallVec<[FontId; 4]> =
            if let Some(font_ids) = lock.font_ids_by_font_key.get(&font_key) {
                font_ids
            } else {
                let font_ids = lock.load_family(
                    &descriptor.family,
                    &descriptor.features,
                    descriptor.fallbacks.as_ref(),
                )?;
                lock.font_ids_by_font_key
                    .insert(Arc::clone(&font_key), font_ids);
                lock.font_ids_by_font_key.get(&font_key).unwrap()
            };
        let candidate_properties: SmallVec<[font_kit::properties::Properties; 4]> = candidates
            .iter()
            .map(|font_id| lock.fonts[font_id.0].properties())
            .collect();
        let ix = font_kit::matching::find_best_match(
            &candidate_properties,
            &font_kit::properties::Properties {
                style: font_style_to_fontkit(descriptor.style),
                weight: font_weight_to_fontkit(descriptor.weight),
                stretch: Default::default(),
            },
        )?;
        let font_id = candidates[ix];
        lock.font_selections.insert(descriptor.clone(), font_id);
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
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.read().rasterize_glyph(params, raster_bounds)
    }

    fn rasterize_glyph_into(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
        output: &mut Vec<u8>,
    ) -> Result<Size<DevicePixels>> {
        self.0
            .read()
            .rasterize_glyph_into(params, raster_bounds, output)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> Arc<LineLayout> {
        // Read-lock fast path checks only the current generation so entries
        // living in `previous` fall through to the write lock and get promoted
        // back into `current` instead of being evicted on the next swap.
        if let Some(layout) = self.0.read().cached_layout_line_current(text, font_size, runs) {
            return layout;
        }
        self.0.write().layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(
        &self,
        _font_id: FontId,
        _font_size: Pixels,
    ) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Font, FontFeatures, FontStyle, FontWeight, px};

    fn test_font(family: &str) -> Font {
        Font {
            family: family.to_string().into(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        }
    }

    #[test]
    fn test_font_id_caches_selection() {
        let system = AuTextSystem::new();
        let font = test_font(".AppleSystemUIFont");
        let id1 = system.font_id(&font).unwrap();
        let id2 = system.font_id(&font).unwrap();
        assert_eq!(id1, id2);
        assert!(system.0.read().font_selections.contains_key(&font));
    }

    #[test]
    fn test_layout_line_promotes_previous_generation_entries() {
        let system = AuTextSystem::new();
        let font = test_font(".AppleSystemUIFont");
        let Ok(font_id) = system.font_id(&font) else {
            return;
        };

        let hot_text = "hot string across generations";
        let hot_runs = [FontRun {
            font_id,
            len: hot_text.len(),
        }];
        let initial = system.layout_line(hot_text, px(12.0), &hot_runs);

        // Fill the current generation to trigger rotation so `hot_text` moves
        // into `previous`.
        for i in 0..512 {
            let text = format!("gen0 filler {i}");
            let runs = [FontRun {
                font_id,
                len: text.len(),
            }];
            let _ = system.layout_line(&text, px(12.0), &runs);
        }

        // Accessing `hot_text` through `PlatformTextSystem::layout_line` must
        // promote it from `previous` into `current` without re-shaping.
        let promoted = system.layout_line(hot_text, px(12.0), &hot_runs);
        assert!(
            Arc::ptr_eq(&initial, &promoted),
            "previous-gen hit should reuse and promote the cached Arc<LineLayout>"
        );

        // Trigger another generation rotation; if promotion failed, `hot_text`
        // would be evicted here and a fresh Arc would be allocated.
        for i in 0..512 {
            let text = format!("gen1 filler {i}");
            let runs = [FontRun {
                font_id,
                len: text.len(),
            }];
            let _ = system.layout_line(&text, px(12.0), &runs);
        }

        let after_second_swap = system.layout_line(hot_text, px(12.0), &hot_runs);
        assert!(
            Arc::ptr_eq(&initial, &after_second_swap),
            "promoted hot string must survive the subsequent generation swap"
        );
    }

    #[test]
    fn shared_text_system_reuses_instance_across_callers() {
        let first = AuTextSystem::shared();
        let second = AuTextSystem::shared();
        assert!(
            Arc::ptr_eq(&first, &second),
            "AuTextSystem::shared() must return the same Arc while an instance is alive"
        );
    }
}
