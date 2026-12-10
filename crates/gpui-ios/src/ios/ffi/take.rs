use super::app_callback_cell::AppCallback;
use super::boxed_asset_source::BoxedAssetSource;
use super::consts::APP_CALLBACK;
use super::consts::ASSET_SOURCE;

pub(super) fn take_app_callback() -> Option<AppCallback> {
    APP_CALLBACK.get().and_then(|cell| {
        cell.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    })
}

pub(super) fn take_asset_source() -> Option<BoxedAssetSource> {
    ASSET_SOURCE
        .get()
        .and_then(|cell| {
            cell.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
        })
        .map(BoxedAssetSource)
}
