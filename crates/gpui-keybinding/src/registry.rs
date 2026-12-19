use gpui::KeyBinding;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::discovery::FifoMap;
use crate::{
    CommandPaletteEntry, DocumentedKeybinding, KeyConflict, KeybindingHint, KeybindingProvider,
    KeymapPreset, command_palette_entries, detect_conflicts,
};

type SearchCache = HashMap<KeymapPreset, FifoMap<Rc<str>, Rc<[CommandPaletteEntry]>>>;
type HintsCache = HashMap<KeymapPreset, FifoMap<Rc<str>, Rc<[KeybindingHint]>>>;

const PROVIDER_REVISION_MIX: u64 = 0x517c_c1b7_2722_0a95;

/// Collects keybindings from multiple providers and aggregates them.
///
/// Register providers for different parts of your application, then
/// retrieve the combined bindings for any preset.
///
/// # Example
///
/// ```ignore
/// let mut registry = KeybindingRegistry::new();
/// registry.register(MyAppBindings);
/// registry.register(PluginBindings);
///
/// let bindings = registry.get_bindings(KeymapPreset::Vim);
/// cx.bind_keys(bindings);
/// ```
pub struct KeybindingRegistry {
    providers: Vec<Box<dyn KeybindingProvider>>,
    revision: Cell<u64>,
    last_provider_revision: Cell<u64>,
    binding_cache: RefCell<HashMap<KeymapPreset, Rc<[KeyBinding]>>>,
    documented_cache: RefCell<HashMap<KeymapPreset, Rc<[DocumentedKeybinding]>>>,
    palette_cache: RefCell<HashMap<KeymapPreset, Rc<[CommandPaletteEntry]>>>,
    pub(crate) search_cache: RefCell<SearchCache>,
    pub(crate) hints_cache: RefCell<HintsCache>,
}

impl KeybindingRegistry {
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
            revision: Cell::new(0),
            last_provider_revision: Cell::new(0),
            binding_cache: RefCell::new(HashMap::new()),
            documented_cache: RefCell::new(HashMap::new()),
            palette_cache: RefCell::new(HashMap::new()),
            search_cache: RefCell::new(HashMap::new()),
            hints_cache: RefCell::new(HashMap::new()),
        }
    }

    /// Monotonic revision counter that advances whenever providers are
    /// registered, caches are invalidated, or a dynamic provider's
    /// [`KeybindingProvider::revision`] changes.
    ///
    /// Callers can pass this value to [`crate::keybinding_hints_cached_with_revision`]
    /// for O(1) cache lookups without hashing binding contents.
    pub fn revision(&self) -> u64 {
        self.sync_provider_revision();
        self.revision.get()
    }

    /// Explicitly clear all cached bindings and discovery results and advance
    /// [`Self::revision`].
    pub fn invalidate(&mut self) {
        self.clear_caches();
        self.last_provider_revision
            .set(self.providers_revision_fingerprint());
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    /// Register a keybinding provider.
    ///
    /// Providers are collected in registration order. Later bindings have the
    /// higher precedence when the returned list is passed to GPUI.
    pub fn register(&mut self, provider: impl KeybindingProvider + 'static) {
        self.providers.push(Box::new(provider));
        self.clear_caches();
        self.last_provider_revision
            .set(self.providers_revision_fingerprint());
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    /// Get all GPUI `KeyBinding`s for a preset, collected from all providers.
    pub fn get_bindings(&self, preset: KeymapPreset) -> Rc<[KeyBinding]> {
        self.sync_provider_revision();
        if let Some(bindings) = self.binding_cache.borrow().get(&preset) {
            return Rc::clone(bindings);
        }

        let mut bindings = Vec::new();
        for provider in &self.providers {
            bindings.extend(provider.bindings(preset));
        }
        let bindings: Rc<[KeyBinding]> = bindings.into();
        self.binding_cache
            .borrow_mut()
            .insert(preset, Rc::clone(&bindings));
        bindings
    }

    /// Get all documented keybindings for help/settings UI.
    pub fn get_documented(&self, preset: KeymapPreset) -> Rc<[DocumentedKeybinding]> {
        self.sync_provider_revision();
        if let Some(docs) = self.documented_cache.borrow().get(&preset) {
            return Rc::clone(docs);
        }

        let mut docs = Vec::new();
        for provider in &self.providers {
            docs.extend(provider.documented_bindings(preset));
        }
        let docs: Rc<[DocumentedKeybinding]> = docs.into();
        self.documented_cache
            .borrow_mut()
            .insert(preset, Rc::clone(&docs));
        docs
    }

    /// Detect conflicting keybindings (same display key) within a preset.
    pub fn detect_conflicts(&self, preset: KeymapPreset) -> Vec<KeyConflict> {
        let docs = self.get_documented(preset);
        detect_conflicts(&docs)
    }

    pub(crate) fn get_palette_entries(&self, preset: KeymapPreset) -> Rc<[CommandPaletteEntry]> {
        self.sync_provider_revision();
        if let Some(entries) = self.palette_cache.borrow().get(&preset) {
            return Rc::clone(entries);
        }

        let entries = command_palette_entries(&self.get_documented(preset));
        let entries: Rc<[CommandPaletteEntry]> = entries.into();
        self.palette_cache
            .borrow_mut()
            .insert(preset, Rc::clone(&entries));
        entries
    }

    pub(crate) fn sync_provider_revision(&self) {
        let current = self.providers_revision_fingerprint();
        if current != self.last_provider_revision.get() {
            self.binding_cache.borrow_mut().clear();
            self.documented_cache.borrow_mut().clear();
            self.palette_cache.borrow_mut().clear();
            self.search_cache.borrow_mut().clear();
            self.hints_cache.borrow_mut().clear();
            self.last_provider_revision.set(current);
            self.revision.set(self.revision.get().wrapping_add(1));
        }
    }

    fn providers_revision_fingerprint(&self) -> u64 {
        let mut acc = 0u64;
        for provider in &self.providers {
            acc = acc
                .rotate_left(7)
                .wrapping_add(provider.revision())
                .wrapping_mul(PROVIDER_REVISION_MIX);
        }
        acc
    }

    fn clear_caches(&mut self) {
        self.binding_cache.get_mut().clear();
        self.documented_cache.get_mut().clear();
        self.palette_cache.get_mut().clear();
        self.search_cache.get_mut().clear();
        self.hints_cache.get_mut().clear();
    }
}

impl Default for KeybindingRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DocumentedKeybinding, KeybindingCategory, KeybindingProvider, KeymapPreset};

    struct StaticProvider;

    impl KeybindingProvider for StaticProvider {
        fn bindings(&self, _preset: KeymapPreset) -> Vec<gpui::KeyBinding> {
            Vec::new()
        }

        fn documented_bindings(&self, _preset: KeymapPreset) -> Vec<DocumentedKeybinding> {
            vec![DocumentedKeybinding::new(
                "Ctrl+P",
                "Open command palette",
                KeybindingCategory::View,
            )]
        }
    }

    #[test]
    fn caches_return_shared_rc_slices() {
        let mut registry = KeybindingRegistry::new();
        registry.register(StaticProvider);

        let bindings_a = registry.get_bindings(KeymapPreset::Default);
        let bindings_b = registry.get_bindings(KeymapPreset::Default);
        assert_eq!(bindings_a.len(), bindings_b.len());
        assert!(std::rc::Rc::ptr_eq(&bindings_a, &bindings_b));

        let docs_a = registry.get_documented(KeymapPreset::Default);
        let docs_b = registry.get_documented(KeymapPreset::Default);
        assert!(std::rc::Rc::ptr_eq(&docs_a, &docs_b));

        let palette_a = registry.get_palette_entries(KeymapPreset::Default);
        let palette_b = registry.get_palette_entries(KeymapPreset::Default);
        assert!(std::rc::Rc::ptr_eq(&palette_a, &palette_b));
    }

    #[test]
    fn default_registry_is_empty() {
        let registry: KeybindingRegistry = Default::default();
        assert!(registry.get_bindings(KeymapPreset::Default).is_empty());
        assert!(registry.get_documented(KeymapPreset::Default).is_empty());
    }

    #[test]
    fn detects_conflicts_through_registry() {
        let mut registry = KeybindingRegistry::new();
        registry.register(StaticProvider);
        registry.register(StaticProvider);
        let conflicts = registry.detect_conflicts(KeymapPreset::Default);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].count, 2);
    }

    #[test]
    fn get_bindings_returns_provider_bindings() {
        struct BindingProvider;
        impl KeybindingProvider for BindingProvider {
            fn bindings(&self, _preset: KeymapPreset) -> Vec<gpui::KeyBinding> {
                Vec::new()
            }
            fn documented_bindings(&self, _preset: KeymapPreset) -> Vec<DocumentedKeybinding> {
                Vec::new()
            }
        }
        let mut registry = KeybindingRegistry::new();
        registry.register(BindingProvider);
        assert!(registry.get_bindings(KeymapPreset::Default).is_empty());
        assert!(registry.get_documented(KeymapPreset::Default).is_empty());
    }

    #[test]
    fn revision_advances_on_register_invalidate_and_dynamic_provider_change() {
        struct DynamicProvider {
            rev: Rc<Cell<u64>>,
            label: Rc<RefCell<String>>,
        }

        impl KeybindingProvider for DynamicProvider {
            fn bindings(&self, _preset: KeymapPreset) -> Vec<gpui::KeyBinding> {
                Vec::new()
            }

            fn documented_bindings(&self, _preset: KeymapPreset) -> Vec<DocumentedKeybinding> {
                vec![
                    DocumentedKeybinding::new(
                        "Ctrl+K Ctrl+S",
                        self.label.borrow().clone(),
                        KeybindingCategory::FileOps,
                    )
                    .with_raw_key_spec("ctrl-k ctrl-s"),
                ]
            }

            fn revision(&self) -> u64 {
                self.rev.get()
            }
        }

        let rev = Rc::new(Cell::new(1));
        let label = Rc::new(RefCell::new("Save v1".to_string()));
        let mut registry = KeybindingRegistry::new();
        assert_eq!(registry.revision(), 0);

        registry.register(DynamicProvider {
            rev: Rc::clone(&rev),
            label: Rc::clone(&label),
        });
        let r1 = registry.revision();
        assert!(r1 > 0);

        let hints1 = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");
        assert_eq!(hints1[0].description.as_deref(), Some("Save v1"));

        // Steady-state hit keeps revision and Rc identical.
        let hints1_again = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");
        assert!(Rc::ptr_eq(&hints1, &hints1_again));
        assert_eq!(registry.revision(), r1);

        // Bumping the provider revision invalidates caches automatically.
        *label.borrow_mut() = "Save v2".to_string();
        rev.set(2);
        let hints2 = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");
        assert_eq!(hints2[0].description.as_deref(), Some("Save v2"));
        assert!(!Rc::ptr_eq(&hints1, &hints2));
        let r2 = registry.revision();
        assert!(r2 > r1);

        // Explicit invalidate bumps revision and clears caches.
        registry.invalidate();
        let r3 = registry.revision();
        assert!(r3 > r2);
        let hints3 = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");
        assert!(!Rc::ptr_eq(&hints2, &hints3));
    }
}
