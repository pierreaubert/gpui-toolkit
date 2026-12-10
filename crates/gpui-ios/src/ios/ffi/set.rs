use super::app_callback_cell::AppCallbackCell;
use super::asset_source_cell::AssetSourceCell;
use super::consts::APP_CALLBACK;
use super::consts::ASSET_SOURCE;

pub(crate) fn set_finish_launching_callback(callback: Box<dyn FnOnce()>) {
    super::ios_app_state::store_finish_launching_callback(callback);
}

pub fn set_app_callback(cb: Box<dyn FnOnce(&mut gpui::App) + Send>) {
    let cell = APP_CALLBACK.get_or_init(|| AppCallbackCell(std::sync::Mutex::new(None)));
    *cell
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(cb);
}

/// Register an asset source (SVG icons, fonts, images) before calling `run_app()`.
/// Without this, `svg()` elements will fail to load their paths.
pub fn set_asset_source(source: impl gpui::AssetSource + 'static) {
    let cell = ASSET_SOURCE.get_or_init(|| AssetSourceCell(std::sync::Mutex::new(None)));
    *cell
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(source));
}
