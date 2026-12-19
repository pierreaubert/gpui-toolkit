use gpui_keybinding::{
    DocumentedKeybinding, KeybindingCategory, KeybindingProvider, KeybindingRegistry, KeymapPreset,
    command_palette_entries, keybinding_hints_cached, keybinding_hints_cached_rc,
    keybinding_hints_cached_with_revision, search_command_palette_cached,
};
use gpui_profiler::{AllocProbe, AllocationBudget};
use std::hint::black_box;
use std::rc::Rc;

#[test]
fn normalized_command_palette_cache_hits_are_allocation_free() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        return; // Coverage instrumentation allocates inside measured operations.
    }
    // Let `libtest`'s coordinator thread finish post-spawn registration and
    // park before taking process-wide zero-allocation baselines.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let bindings = [DocumentedKeybinding::new(
        "Ctrl+S",
        "Save file",
        KeybindingCategory::FileOps,
    )];
    let entries: Rc<_> = command_palette_entries(&bindings).into();

    // Warm the exact normalized-query cache entry before measuring.
    black_box(search_command_palette_cached(Rc::clone(&entries), "save"));

    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        black_box(search_command_palette_cached(Rc::clone(&entries), "save"));
    }

    AllocationBudget::zero("command-palette-cache-hit-1000x")
        .assert_contains(probe.sample("command-palette-cache-hit-1000x"));
    assert_hint_cache_hits_are_allocation_free();
    assert_o1_hint_cache_hits_are_allocation_free();
}

fn assert_hint_cache_hits_are_allocation_free() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        return;
    }
    let bindings =
        [
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps)
                .with_raw_key_spec("ctrl-k ctrl-s"),
        ];
    black_box(keybinding_hints_cached(&bindings, "ctrl-k"));

    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        black_box(keybinding_hints_cached(&bindings, "ctrl-k"));
    }
    AllocationBudget::zero("keybinding-hint-cache-hit-1000x")
        .assert_contains(probe.sample("keybinding-hint-cache-hit-1000x"));
}

fn assert_o1_hint_cache_hits_are_allocation_free() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        return;
    }
    let bindings: Rc<[DocumentedKeybinding]> = vec![
        DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps)
            .with_raw_key_spec("ctrl-k ctrl-s"),
    ]
    .into();

    black_box(keybinding_hints_cached_rc(Rc::clone(&bindings), "ctrl-k"));
    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        black_box(keybinding_hints_cached_rc(Rc::clone(&bindings), "ctrl-k"));
    }
    AllocationBudget::zero("keybinding-hint-rc-cache-hit-1000x")
        .assert_contains(probe.sample("keybinding-hint-rc-cache-hit-1000x"));

    black_box(keybinding_hints_cached_with_revision(
        &bindings, 7, "ctrl-k",
    ));
    probe.reset();
    for _ in 0..1_000 {
        black_box(keybinding_hints_cached_with_revision(
            &bindings, 7, "ctrl-k",
        ));
    }
    AllocationBudget::zero("keybinding-hint-revision-cache-hit-1000x")
        .assert_contains(probe.sample("keybinding-hint-revision-cache-hit-1000x"));

    struct StaticProvider;
    impl KeybindingProvider for StaticProvider {
        fn bindings(&self, _preset: KeymapPreset) -> Vec<gpui::KeyBinding> {
            Vec::new()
        }
        fn documented_bindings(&self, _preset: KeymapPreset) -> Vec<DocumentedKeybinding> {
            vec![
                DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps)
                    .with_raw_key_spec("ctrl-k ctrl-s"),
            ]
        }
    }

    let mut registry = KeybindingRegistry::new();
    registry.register(StaticProvider);
    black_box(registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k"));
    probe.reset();
    for _ in 0..1_000 {
        black_box(registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k"));
    }
    AllocationBudget::zero("registry-keybinding-hint-cache-hit-1000x")
        .assert_contains(probe.sample("registry-keybinding-hint-cache-hit-1000x"));
}
