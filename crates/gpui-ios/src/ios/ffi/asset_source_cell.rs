pub(super) struct AssetSourceCell(
    pub(super) std::sync::Mutex<Option<Box<dyn gpui::AssetSource>>>,
);
