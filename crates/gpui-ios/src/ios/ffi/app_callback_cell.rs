use gpui::App;

/// App-launch callback registered before `run_app`.
///
/// `Send` so the cell can live in a `static` behind a `Mutex`; the
/// callback itself is still only invoked on the main thread by `run_app`.
pub(super) type AppCallback = Box<dyn FnOnce(&mut App) + Send>;

pub(super) struct AppCallbackCell(pub(super) std::sync::Mutex<Option<AppCallback>>);
