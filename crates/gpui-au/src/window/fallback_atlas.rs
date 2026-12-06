use super::types::{FallbackAtlasEntry, FallbackAtlasState};
use gpui::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, PlatformAtlas,
    Size, TileId, point,
};
use parking_lot::Mutex;

pub(super) struct FallbackAtlas {
    pub(super) state: Mutex<FallbackAtlasState>,
}

impl FallbackAtlas {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(FallbackAtlasState::new()),
        }
    }
}

impl PlatformAtlas for FallbackAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> anyhow::Result<
            Option<(Size<DevicePixels>, std::borrow::Cow<'a, [u8]>)>,
        >,
    ) -> anyhow::Result<Option<AtlasTile>> {
        let mut state = self.state.lock();

        if let Some(&slot) = state.index.get(&key) {
            touch_slot(&mut state, slot);
            let tile = state.entries[slot as usize]
                .as_ref()
                .expect("indexed fallback tile exists")
                .tile;
            return Ok(Some(tile));
        }

        let data = build()?;
        if let Some((tile_size, _pixels)) = data {
            let id = state.next_id;
            state.next_id += 1;

            let tile = AtlasTile {
                texture_id: AtlasTextureId {
                    index: 0,
                    kind: AtlasTextureKind::Monochrome,
                },
                tile_id: TileId(id),
                padding: 0,
                bounds: Bounds {
                    origin: point(DevicePixels(0), DevicePixels(0)),
                    size: tile_size,
                },
            };

            evict_oldest(&mut state);
            let slot = alloc_slot(
                &mut state,
                FallbackAtlasEntry {
                    key: key.clone(),
                    tile,
                    prev: FallbackAtlasState::NONE,
                    next: FallbackAtlasState::NONE,
                },
            );
            link_tail(&mut state, slot);
            state.index.insert(key, slot);
            Ok(Some(tile))
        } else {
            Ok(None)
        }
    }

    fn remove(&self, key: &AtlasKey) {
        let mut state = self.state.lock();
        if let Some(slot) = state.index.remove(key) {
            unlink_slot(&mut state, slot);
            state.entries[slot as usize] = None;
            state.free.push(slot);
        }
    }
}

fn alloc_slot(state: &mut FallbackAtlasState, entry: FallbackAtlasEntry) -> u32 {
    if let Some(slot) = state.free.pop() {
        state.entries[slot as usize] = Some(entry);
        slot
    } else {
        let slot = state.entries.len() as u32;
        state.entries.push(Some(entry));
        slot
    }
}

fn unlink_slot(state: &mut FallbackAtlasState, slot: u32) {
    let (prev, next) = {
        let entry = state.entries[slot as usize]
            .as_ref()
            .expect("unlinked slot must be occupied");
        (entry.prev, entry.next)
    };
    if prev == FallbackAtlasState::NONE {
        state.head = next;
    } else {
        state.entries[prev as usize]
            .as_mut()
            .expect("prev slot must be occupied")
            .next = next;
    }
    if next == FallbackAtlasState::NONE {
        state.tail = prev;
    } else {
        state.entries[next as usize]
            .as_mut()
            .expect("next slot must be occupied")
            .prev = prev;
    }
    let entry = state.entries[slot as usize]
        .as_mut()
        .expect("unlinked slot must be occupied");
    entry.prev = FallbackAtlasState::NONE;
    entry.next = FallbackAtlasState::NONE;
}

fn link_tail(state: &mut FallbackAtlasState, slot: u32) {
    let old_tail = state.tail;
    let entry = state.entries[slot as usize]
        .as_mut()
        .expect("linked slot must be occupied");
    entry.prev = old_tail;
    entry.next = FallbackAtlasState::NONE;
    if old_tail == FallbackAtlasState::NONE {
        state.head = slot;
    } else {
        state.entries[old_tail as usize]
            .as_mut()
            .expect("tail slot must be occupied")
            .next = slot;
    }
    state.tail = slot;
}

fn touch_slot(state: &mut FallbackAtlasState, slot: u32) {
    if state.tail != slot {
        unlink_slot(state, slot);
        link_tail(state, slot);
    }
}

fn evict_oldest(state: &mut FallbackAtlasState) {
    while state.index.len() >= FallbackAtlasState::MAX_TILES {
        let slot = state.head;
        if slot == FallbackAtlasState::NONE {
            break;
        }
        unlink_slot(state, slot);
        if let Some(removed) = state.entries[slot as usize].take() {
            state.index.remove(&removed.key);
        }
        state.free.push(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{DevicePixels, FontId, GlyphId, Point, RenderGlyphParams, Size, px};

    fn glyph_key(glyph_id: u32) -> AtlasKey {
        AtlasKey::Glyph(RenderGlyphParams {
            font_id: FontId(0),
            glyph_id: GlyphId(glyph_id),
            font_size: px(16.0),
            subpixel_variant: Point { x: 0, y: 0 },
            scale_factor: 1.0,
            is_emoji: false,
            subpixel_rendering: false,
            dilation: 0,
        })
    }

    #[test]
    fn fallback_atlas_is_bounded_and_evicts_lru_in_o1() {
        let atlas = FallbackAtlas::new();
        let mut build = || {
            Ok(Some((
                Size {
                    width: DevicePixels(8),
                    height: DevicePixels(8),
                },
                std::borrow::Cow::Borrowed(&[][..]),
            )))
        };
        for id in 0..FallbackAtlasState::MAX_TILES as u32 {
            atlas.get_or_insert_with(glyph_key(id), &mut build).unwrap();
        }
        // Touch 0 so 1 is oldest.
        atlas.get_or_insert_with(glyph_key(0), &mut build).unwrap();
        atlas
            .get_or_insert_with(glyph_key(FallbackAtlasState::MAX_TILES as u32), &mut build)
            .unwrap();
        let state = atlas.state.lock();
        assert_eq!(state.index.len(), FallbackAtlasState::MAX_TILES);
        assert!(state.index.contains_key(&glyph_key(0)));
        assert!(!state.index.contains_key(&glyph_key(1)));
    }
}
