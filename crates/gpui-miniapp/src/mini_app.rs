use super::mini_app_config::MiniAppConfig;
use super::mini_app_shell::MiniAppShell;
use super::mini_app_state::{MiniAppState, load_miniapp_state, save_miniapp_state};
use super::misc::current_platform;
use crate::{
    Quit, SetLanguageEnglish, SetLanguageFrench, SetLanguageGerman, SetLanguageJapanese,
    SetLanguageSpanish, ToggleTheme,
};
use gpui::*;
use gpui_design::{DesignLanguage, DesignSystem, DesignSystemState};
use gpui_ui_kit::accessibility::{AccessibilityExt, AccessibilityTree};
use gpui_ui_kit::i18n::{I18nState, Language};
use gpui_ui_kit::theme::{ThemeState, ThemeVariant};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
struct SetThemeVariant {
    variant: ThemeVariant,
}

impl Action for SetThemeVariant {
    fn boxed_clone(&self) -> Box<dyn Action> {
        Box::new(*self)
    }

    fn partial_eq(&self, action: &dyn Action) -> bool {
        action.as_any().downcast_ref::<Self>() == Some(self)
    }

    fn name(&self) -> &'static str {
        Self::name_for_type()
    }

    fn name_for_type() -> &'static str
    where
        Self: Sized,
    {
        "miniapp::SetThemeVariant"
    }

    fn build(
        _value: gpui::private::serde_json::Value,
    ) -> gpui::private::anyhow::Result<Box<dyn Action>>
    where
        Self: Sized,
    {
        gpui::private::anyhow::bail!("SetThemeVariant is only constructed by MiniApp menus")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SetDesignLanguage {
    language: DesignLanguage,
}

impl Action for SetDesignLanguage {
    fn boxed_clone(&self) -> Box<dyn Action> {
        Box::new(*self)
    }

    fn partial_eq(&self, action: &dyn Action) -> bool {
        action.as_any().downcast_ref::<Self>() == Some(self)
    }

    fn name(&self) -> &'static str {
        Self::name_for_type()
    }

    fn name_for_type() -> &'static str
    where
        Self: Sized,
    {
        "miniapp::SetDesignLanguage"
    }

    fn build(
        _value: gpui::private::serde_json::Value,
    ) -> gpui::private::anyhow::Result<Box<dyn Action>>
    where
        Self: Sized,
    {
        gpui::private::anyhow::bail!("SetDesignLanguage is only constructed by MiniApp menus")
    }
}

/// `MiniApp` provides a minimal application shell for GPUI examples and showcases
///
/// It handles:
/// - Application lifecycle
/// - Standard menu bar with Quit option
/// - Theme variant switching with menu and Cmd+T
/// - Language switching menu
/// - Window creation with configurable size
/// - Keyboard shortcut binding (Cmd+Q to quit)
pub struct MiniApp;

pub(super) const QUIT_KEYSTROKE: &str = "secondary-q";
pub(super) const TOGGLE_THEME_KEYSTROKE: &str = "secondary-t";

/// Tracked live bounds sizes keyed by `WindowId` so `save_window_state`
/// persists the user's actual resized dimensions after the window closes.
#[derive(Default)]
pub(super) struct TrackedWindowSizes {
    sizes: std::collections::HashMap<WindowId, (f32, f32)>,
}

impl Global for TrackedWindowSizes {}

impl TrackedWindowSizes {
    pub(super) fn record(&mut self, window_id: WindowId, size: Size<Pixels>) {
        let width: f32 = size.width.into();
        let height: f32 = size.height.into();
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            self.sizes.insert(window_id, (width, height));
        }
    }

    pub(super) fn take_or_fallback(
        &mut self,
        window_id: WindowId,
        config: &MiniAppConfig,
    ) -> (f32, f32) {
        let (raw_width, raw_height) = self
            .sizes
            .remove(&window_id)
            .unwrap_or((config.width, config.height));
        clamp_persisted_window_size(raw_width, raw_height)
    }
}

pub(super) fn clamp_persisted_window_size(width: f32, height: f32) -> (f32, f32) {
    let clamp_axis = |value: f32| {
        if value.is_finite() {
            value.max(1.0)
        } else {
            1.0
        }
    };
    (clamp_axis(width), clamp_axis(height))
}

fn record_window_size(cx: &mut App, window_id: WindowId, size: Size<Pixels>) {
    if cx.try_global::<TrackedWindowSizes>().is_none() {
        cx.set_global(TrackedWindowSizes::default());
    }
    cx.update_global::<TrackedWindowSizes, _>(|tracked, _| {
        tracked.record(window_id, size);
    });
}

/// Checked-state signature of the last applied menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AppliedMenuSignature {
    pub(super) theme: ThemeVariant,
    pub(super) design: DesignLanguage,
    pub(super) language: Language,
}

impl Global for AppliedMenuSignature {}

/// Whether the menu bar needs a rebuild: first application always does,
/// later calls only when the checked states changed.
pub(super) fn should_refresh_menus(
    applied: Option<AppliedMenuSignature>,
    current: AppliedMenuSignature,
) -> bool {
    applied.is_none_or(|signature| signature != current)
}

impl MiniApp {
    /// Run a `MiniApp` with the given configuration and view builder
    ///
    /// The `build_view` closure receives a `&mut Context<V>` and should return
    /// a `V` instance that implements `Render`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use gpui::*;
    /// use gpui_miniapp::MiniApp;
    ///
    /// struct MyView;
    /// impl Render for MyView {
    ///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    ///         div().child("Hello!")
    ///     }
    /// }
    ///
    /// MiniApp::run(MiniAppConfig::new("Demo"), |cx| cx.new(MyView::new));
    /// ```
    pub fn run<V, F>(config: MiniAppConfig, build_view: F)
    where
        V: Render + 'static,
        F: FnOnce(&mut App) -> Entity<V> + 'static,
    {
        Self::run_with_close_handler(config, |_, _| {}, build_view);
    }

    /// Run a `MiniApp`, invoking `on_close` every time a window closes.
    ///
    /// When [`MiniAppConfig::state_file`] is set, the current session state is
    /// saved first and `on_close` runs afterwards, so the handler observes the
    /// same theme/language values that were just snapshotted to disk.
    pub fn run_with_close_handler<V, F, H>(config: MiniAppConfig, on_close: H, build_view: F)
    where
        V: Render + 'static,
        F: FnOnce(&mut App) -> Entity<V> + 'static,
        H: FnMut(&mut App, WindowId) + 'static,
    {
        let config = match Self::config_with_cli_window_min_size(config) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("MiniApp argument error: {error}");
                #[cfg(not(target_family = "wasm"))]
                std::process::exit(2);
                #[cfg(target_family = "wasm")]
                return;
            }
        };
        let config = Self::config_with_persisted_state(config);
        let config_rc = Rc::new(config);

        let platform = match current_platform() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("MiniApp platform error: {e}");
                return;
            }
        };

        let launch = move |cx: &mut App| {
            Self::register_close_handler(cx, &config_rc, on_close);

            // Initialize theme state if enabled
            if config_rc.with_theme {
                let theme_state = Self::initial_theme_state(&config_rc, cx);
                cx.set_global(theme_state);
            }

            // Always set design system global (platform-appropriate defaults)
            cx.set_global(Self::initial_design_state(&config_rc));

            // Initialize accessibility tree
            cx.set_global(AccessibilityTree::new());

            // Initialize i18n state if enabled
            if config_rc.with_i18n {
                let mut i18n = I18nState::new();
                i18n.set_language(config_rc.initial_language);
                cx.set_global(i18n);
            }

            // Register actions (shared with `run_multi`: they mutate globals
            // only, so one registration serves every window).
            Self::register_actions(cx, &config_rc);

            // Build menu bar.
            Self::refresh_menus(cx, &config_rc);

            // Bind keyboard shortcuts
            cx.bind_keys([KeyBinding::new(QUIT_KEYSTROKE, Quit, None)]);

            if config_rc.with_theme {
                cx.bind_keys([KeyBinding::new(TOGGLE_THEME_KEYSTROKE, ToggleTheme, None)]);
            }

            // Create window (shared with `run_multi`).
            if Self::open_window(cx, &config_rc, build_view).is_none() {
                #[cfg(not(target_family = "wasm"))]
                cx.quit();
                return;
            }

            cx.activate(true);

            #[cfg(target_family = "wasm")]
            crate::web_mark_ready();
        };

        let app = gpui::Application::with_platform(platform)
            .with_assets(crate::browser_fonts::BrowserFonts);
        #[cfg(target_family = "wasm")]
        {
            // `WebPlatform::run` returns immediately after scheduling the
            // launch callback, so keep the app alive explicitly for the
            // page's lifetime via the leaked `ApplicationHandle`.
            std::mem::forget(app.run_embedded(launch));
        }
        #[cfg(not(target_family = "wasm"))]
        app.run(launch);
    }

    /// Run a `MiniApp` opening one window per configuration. Actions and the
    /// menu bar come from the first configuration; `build_view` receives the
    /// window index so each window can render distinct content.
    pub fn run_multi<V, F>(configs: Vec<MiniAppConfig>, build_view: F)
    where
        V: Render + 'static,
        F: FnMut(&mut App, usize) -> Entity<V> + 'static,
    {
        if configs.is_empty() {
            eprintln!("MiniApp run_multi needs at least one configuration");
            return;
        }
        let mut normalized = Vec::with_capacity(configs.len());
        for config in configs {
            let config = match Self::config_with_cli_window_min_size(config) {
                Ok(config) => config,
                Err(error) => {
                    eprintln!("MiniApp argument error: {error}");
                    #[cfg(not(target_family = "wasm"))]
                    std::process::exit(2);
                    #[cfg(target_family = "wasm")]
                    return;
                }
            };
            normalized.push(Rc::new(Self::config_with_persisted_state(config)));
        }

        let platform = match current_platform() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("MiniApp platform error: {e}");
                return;
            }
        };

        let configs = Rc::new(normalized);
        let build_view = Rc::new(std::cell::RefCell::new(build_view));
        let launch = move |cx: &mut App| {
            let window_configs: Rc<
                std::cell::RefCell<std::collections::HashMap<WindowId, Rc<MiniAppConfig>>>,
            > = Rc::new(std::cell::RefCell::new(std::collections::HashMap::new()));
            Self::register_multi_close_handler(cx, Rc::clone(&window_configs));

            // Initialize theme state if enabled
            if configs[0].with_theme {
                let theme_state = Self::initial_theme_state(&configs[0], cx);
                cx.set_global(theme_state);
            }

            // Always set design system global (platform-appropriate defaults)
            cx.set_global(Self::initial_design_state(&configs[0]));

            // Initialize accessibility tree
            cx.set_global(AccessibilityTree::new());

            // Initialize i18n state if enabled
            if configs[0].with_i18n {
                let mut i18n = I18nState::new();
                i18n.set_language(configs[0].initial_language);
                cx.set_global(i18n);
            }

            // Build menu bar.
            Self::refresh_menus(cx, &configs[0]);

            // Bind keyboard shortcuts
            cx.bind_keys([KeyBinding::new(QUIT_KEYSTROKE, Quit, None)]);

            if configs[0].with_theme {
                cx.bind_keys([KeyBinding::new(TOGGLE_THEME_KEYSTROKE, ToggleTheme, None)]);
            }

            // Actions mutate globals only, so one registration serves every
            // window; menus refresh against live state via `refresh_menus`.
            Self::register_actions(cx, &configs[0]);

            let mut failed = false;
            for (index, config) in configs.iter().enumerate() {
                let factory = Rc::clone(&build_view);
                if let Some(window_id) =
                    Self::open_window(cx, config, move |cx| factory.borrow_mut()(cx, index))
                {
                    window_configs
                        .borrow_mut()
                        .insert(window_id, Rc::clone(config));
                } else {
                    failed = true;
                }
            }
            if failed {
                #[cfg(not(target_family = "wasm"))]
                cx.quit();
                return;
            }

            cx.activate(true);

            #[cfg(target_family = "wasm")]
            crate::web_mark_ready();
        };

        let app = gpui::Application::with_platform(platform)
            .with_assets(crate::browser_fonts::BrowserFonts);
        #[cfg(target_family = "wasm")]
        {
            std::mem::forget(app.run_embedded(launch));
        }
        #[cfg(not(target_family = "wasm"))]
        app.run(launch);
    }

    /// Register quit/theme/design/language actions. The closures are all
    /// `'static`, so each one holds its own cheap `Rc` clone pointing at the
    /// single shared config allocation. Actions mutate globals only, so one
    /// registration serves every window opened by `run_multi`.
    fn register_actions(cx: &mut App, config: &Rc<MiniAppConfig>) {
        // Register quit action
        cx.on_action::<Quit>(|_action, cx| {
            cx.quit();
        });

        // Register theme actions if enabled
        if config.with_theme {
            let theme_config = Rc::clone(config);
            let config = Rc::clone(&theme_config);
            cx.on_action::<ToggleTheme>(move |_action, cx| {
                cx.update_global::<ThemeState, _>(|state, _cx| {
                    state.toggle();
                    state.set_follow_system(false);
                });
                Self::refresh_menus(cx, &config);
                cx.refresh_windows();
            });

            let config = Rc::clone(&theme_config);
            cx.on_action::<SetThemeVariant>(move |action, cx| {
                Self::set_theme_variant(cx, action.variant);
                Self::refresh_menus(cx, &config);
            });
        }

        // Register design system actions
        let design_config = Rc::clone(config);
        cx.on_action::<SetDesignLanguage>(move |action, cx| {
            Self::set_design_language(cx, action.language);
            Self::refresh_menus(cx, &design_config);
        });

        // Register language actions if enabled
        if config.with_i18n {
            let language_config = Rc::clone(config);
            let config = Rc::clone(&language_config);
            cx.on_action::<SetLanguageEnglish>(move |_action, cx| {
                Self::set_language(cx, &config, Language::English);
            });

            let config = Rc::clone(&language_config);
            cx.on_action::<SetLanguageFrench>(move |_action, cx| {
                Self::set_language(cx, &config, Language::French);
            });

            let config = Rc::clone(&language_config);
            cx.on_action::<SetLanguageGerman>(move |_action, cx| {
                Self::set_language(cx, &config, Language::German);
            });

            let config = Rc::clone(&language_config);
            cx.on_action::<SetLanguageSpanish>(move |_action, cx| {
                Self::set_language(cx, &config, Language::Spanish);
            });

            let config = Rc::clone(&language_config);
            cx.on_action::<SetLanguageJapanese>(move |_action, cx| {
                Self::set_language(cx, &config, Language::Japanese);
            });
        }
    }

    /// Open one native window for `config`, rendering `build_view` inside a
    /// `MiniAppShell`. Returns `None` (after logging) when the window fails.
    fn open_window<V, F>(cx: &mut App, config: &MiniAppConfig, build_view: F) -> Option<WindowId>
    where
        V: Render + 'static,
        F: FnOnce(&mut App) -> Entity<V> + 'static,
    {
        let display_size = cx
            .primary_display()
            .map(|display| display.visible_bounds().size);
        let window_min_size = clamp_window_min_size(config.min_size, display_size);
        let initial_size = size(px(config.width), px(config.height));
        let initial_size = window_min_size
            .as_ref()
            .map_or(initial_size, |min_size| initial_size.max(min_size));
        let initial_size = display_size
            .as_ref()
            .map_or(initial_size, |display_size| initial_size.min(display_size));
        let bounds = Bounds::centered(None, initial_size, cx);

        let scrollable = config.scrollable;
        let follow_system_theme = config.with_theme && config.follow_system_theme;
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size,
                titlebar: Some(TitlebarOptions {
                    title: Some(config.title.clone()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                if follow_system_theme {
                    // Intentionally leaked like the close-handler
                    // subscription: the observer dies with the window and
                    // no-ops once a manual choice opts out of tracking.
                    std::mem::forget(window.observe_window_appearance(
                        |window: &mut Window, cx: &mut App| {
                            let system_dark = matches!(
                                window.appearance(),
                                WindowAppearance::Dark | WindowAppearance::VibrantDark
                            );
                            if cx.try_global::<ThemeState>().is_some() {
                                cx.update_global::<ThemeState, _>(|state, _| {
                                    state.apply_system_appearance(system_dark);
                                });
                                cx.refresh_windows();
                            }
                        },
                    ));
                }
                let inner_view = build_view(cx);
                let inner_id = inner_view.entity_id();
                cx.observe_release(&inner_view, move |_, cx| {
                    cx.clear_accessible_entity(inner_id);
                })
                .detach();
                cx.new(|cx| {
                    let shell_id = cx.entity_id();
                    cx.on_release(move |_, cx| {
                        cx.clear_accessible_entity(shell_id);
                    })
                    .detach();
                    let window_id = window.window_handle().window_id();
                    record_window_size(cx, window_id, window.bounds().size);
                    cx.observe_window_bounds(window, move |_, window, cx| {
                        record_window_size(cx, window_id, window.bounds().size);
                    })
                    .detach();
                    MiniAppShell {
                        inner: inner_view.into(),
                        scrollable,
                    }
                })
            },
        ) {
            Ok(handle) => Some((*handle).window_id()),
            Err(e) => {
                eprintln!("MiniApp window error: {e:?}");
                None
            }
        }
    }

    /// Apply the shared native-window CLI overrides to a configuration.
    ///
    /// `--window-min-size WIDTHxHEIGHT` takes precedence over the builder
    /// value, for example `--window-min-size 400x400`.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn config_with_cli_window_min_size(
        config: MiniAppConfig,
    ) -> Result<MiniAppConfig, String> {
        match parse_window_min_size(std::env::args().skip(1))? {
            Some((width, height)) => Ok(config.min_size(width, height)),
            None => Ok(config),
        }
    }

    #[cfg(target_family = "wasm")]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "matches the fallible native CLI parser signature"
    )]
    pub(super) fn config_with_cli_window_min_size(
        config: MiniAppConfig,
    ) -> Result<MiniAppConfig, String> {
        Ok(config)
    }

    /// Overlay persisted session values (window size, theme, language) onto a
    /// configuration. A missing or unreadable state file leaves the config
    /// untouched; a partially valid file applies only its valid lines.
    pub(super) fn config_with_persisted_state(mut config: MiniAppConfig) -> MiniAppConfig {
        let Some(path) = config.state_file.clone() else {
            return config;
        };
        let Some(state) = load_miniapp_state(&path) else {
            return config;
        };
        if let Some(width) = state.width {
            config.width = width;
        }
        if let Some(height) = state.height {
            config.height = height;
        }
        if let Some(theme) = state.theme {
            config.initial_theme = theme;
            config.follow_system_theme = false;
        }
        if let Some(follow) = state.follow_system_theme {
            config.follow_system_theme = follow;
        }
        if let Some(language) = state.language {
            config.initial_language = language;
        }
        config
    }

    /// Persist session state for `config` if `config.state_file` is set.
    fn save_window_state(cx: &mut App, window_id: WindowId, config: &MiniAppConfig) {
        let (width, height) = if cx.try_global::<TrackedWindowSizes>().is_some() {
            cx.update_global::<TrackedWindowSizes, _>(|tracked, _| {
                tracked.take_or_fallback(window_id, config)
            })
        } else {
            clamp_persisted_window_size(config.width, config.height)
        };
        let Some(path) = config.state_file.as_deref() else {
            return;
        };
        let theme = cx
            .try_global::<ThemeState>()
            .map_or(config.initial_theme, |state| state.theme.variant);
        let follow = cx
            .try_global::<ThemeState>()
            .map_or(config.follow_system_theme, |state| state.follow_system);
        let language = cx
            .try_global::<I18nState>()
            .map_or(config.initial_language, |state| state.language);
        let snapshot = MiniAppState::snapshot(width, height, theme, follow, language);
        if let Err(error) = save_miniapp_state(path, &snapshot) {
            eprintln!("MiniApp state save error: {error}");
        }
    }

    /// Register the window-close observer: snapshot session state to
    /// [`MiniAppConfig::state_file`] (when set), then invoke `on_close`.
    ///
    /// `on_window_closed` unregisters when its [`Subscription`] drops. The
    /// shell lives for the lifetime of the app, so the subscription is
    /// intentionally leaked — the same pattern as the wasm `run_embedded`
    /// handle kept alive below.
    fn register_close_handler<H>(cx: &mut App, config: &Rc<MiniAppConfig>, on_close: H)
    where
        H: FnMut(&mut App, WindowId) + 'static,
    {
        let config = Rc::clone(config);
        let mut on_close = on_close;
        std::mem::forget(cx.on_window_closed(move |cx: &mut App, window_id| {
            Self::save_window_state(cx, window_id, &config);
            on_close(cx, window_id);
        }));
    }

    /// Register a multi-window close observer that saves each closed window's
    /// own [`MiniAppConfig`] state instead of overwriting `configs[0]`.
    fn register_multi_close_handler(
        cx: &mut App,
        window_configs: Rc<
            std::cell::RefCell<std::collections::HashMap<WindowId, Rc<MiniAppConfig>>>,
        >,
    ) {
        std::mem::forget(cx.on_window_closed(move |cx: &mut App, window_id| {
            let config = window_configs.borrow_mut().remove(&window_id);
            if let Some(config) = config {
                Self::save_window_state(cx, window_id, &config);
            }
        }));
    }

    /// Build the menu bar based on configuration and current language
    #[cfg(test)]
    pub(super) fn build_menus_with_language(
        config: &MiniAppConfig,
        current_language: Language,
    ) -> Vec<Menu> {
        Self::build_menus(
            config,
            config.initial_theme,
            DesignSystem::platform_default().language,
            current_language,
        )
    }

    pub(super) fn build_menus(
        config: &MiniAppConfig,
        current_theme: ThemeVariant,
        current_design: DesignLanguage,
        current_language: Language,
    ) -> Vec<Menu> {
        let mut menus = Vec::new();

        // App menu with Quit
        let quit_label: SharedString = format!("Quit {}", config.app_name).into();
        menus.push(Menu {
            name: config.app_name.clone(),
            items: vec![MenuItem::action(quit_label, Quit)],
            disabled: false,
        });

        // View menu with Theme and Design submenus
        {
            let mut view_items = Vec::new();

            if config.with_theme {
                let mut theme_items = ThemeVariant::all()
                    .iter()
                    .copied()
                    .map(|variant| Self::theme_menu_item(variant, current_theme))
                    .collect::<Vec<_>>();
                theme_items.push(MenuItem::separator());
                theme_items.push(MenuItem::action(
                    if cfg!(target_os = "macos") {
                        "Toggle Theme  Cmd+T"
                    } else {
                        "Toggle Theme"
                    },
                    ToggleTheme,
                ));

                view_items.push(MenuItem::submenu(Menu {
                    name: "Theme".into(),
                    disabled: false,
                    items: theme_items,
                }));
            }

            view_items.push(MenuItem::submenu(Menu {
                name: "Design System".into(),
                disabled: false,
                items: DesignLanguage::all()
                    .iter()
                    .copied()
                    .map(|language| Self::design_menu_item(language, current_design))
                    .collect(),
            }));

            menus.push(Menu {
                name: "View".into(),
                disabled: false,
                items: view_items,
            });
        };

        // Language menu if i18n enabled
        if config.with_i18n {
            // Localize menu title based on current language
            let menu_title = match current_language {
                Language::English => "Language",
                Language::French => "Langue",
                Language::German => "Sprache",
                Language::Spanish => "Idioma",
                Language::Japanese => "言語",
            };

            menus.push(Menu {
                name: menu_title.into(),
                disabled: false,
                items: vec![
                    MenuItem::action("English", SetLanguageEnglish)
                        .checked(current_language == Language::English),
                    MenuItem::action("Français", SetLanguageFrench)
                        .checked(current_language == Language::French),
                    MenuItem::action("Deutsch", SetLanguageGerman)
                        .checked(current_language == Language::German),
                    MenuItem::action("Español", SetLanguageSpanish)
                        .checked(current_language == Language::Spanish),
                    MenuItem::action("日本語", SetLanguageJapanese)
                        .checked(current_language == Language::Japanese),
                ],
            });
        }

        menus
    }

    fn theme_menu_item(variant: ThemeVariant, current_theme: ThemeVariant) -> MenuItem {
        MenuItem::action(variant.name(), SetThemeVariant { variant })
            .checked(variant == current_theme)
    }

    fn design_menu_item(language: DesignLanguage, current_design: DesignLanguage) -> MenuItem {
        MenuItem::action(language.label(), SetDesignLanguage { language })
            .checked(language == current_design)
    }

    fn refresh_menus(cx: &mut App, config: &MiniAppConfig) {
        let current_theme = cx
            .try_global::<ThemeState>()
            .map_or(config.initial_theme, |state| state.theme.variant);
        let current_design = cx.try_global::<DesignSystemState>().map_or_else(
            || DesignSystem::platform_default().language,
            |state| state.system.language,
        );
        let current_language = cx
            .try_global::<I18nState>()
            .map_or(config.initial_language, |state| state.language);
        let signature = AppliedMenuSignature {
            theme: current_theme,
            design: current_design,
            language: current_language,
        };
        // Rebuilds are the toggle-cost hotspot: skip them when the
        // checked-state signature is unchanged (e.g. repeated toggles).
        if !should_refresh_menus(cx.try_global::<AppliedMenuSignature>().copied(), signature) {
            return;
        }
        cx.set_menus(Self::build_menus(
            config,
            current_theme,
            current_design,
            current_language,
        ));
        cx.set_global(signature);
    }

    fn set_language(cx: &mut App, config: &MiniAppConfig, language: Language) {
        if cx
            .try_global::<I18nState>()
            .is_some_and(|state| state.language == language)
        {
            return;
        }
        cx.update_global::<I18nState, _>(|state, _cx| {
            state.set_language(language);
        });
        Self::refresh_menus(cx, config);
        cx.refresh_windows();
    }

    /// Resolve the starting theme from the live OS appearance when the
    /// config follows the system, otherwise use the explicit variant.
    fn initial_theme_state(config: &MiniAppConfig, cx: &mut App) -> ThemeState {
        if config.follow_system_theme {
            let mut state = ThemeState::with_variant(ThemeVariant::for_window_appearance(
                cx.window_appearance(),
            ));
            state.set_follow_system(true);
            state
        } else {
            ThemeState::with_variant(config.initial_theme)
        }
    }

    /// Resolve the starting design system, honoring an explicit config
    /// override and falling back to the platform default.
    fn initial_design_state(config: &MiniAppConfig) -> DesignSystemState {
        match config.initial_design {
            Some(language) => DesignSystemState::with_system(DesignSystem::for_language(language)),
            None => DesignSystemState::new(),
        }
    }

    fn set_theme_variant(cx: &mut App, variant: ThemeVariant) {
        if cx
            .try_global::<ThemeState>()
            .is_some_and(|state| state.theme.variant == variant)
        {
            return;
        }
        cx.update_global::<ThemeState, _>(|state, _cx| {
            // An explicit menu choice wins over system tracking.
            state.set_variant(variant);
            state.set_follow_system(false);
        });
        cx.refresh_windows();
    }

    fn set_design_language(cx: &mut App, language: DesignLanguage) {
        if cx
            .try_global::<DesignSystemState>()
            .is_some_and(|state| state.system.language == language)
        {
            return;
        }
        cx.set_global(DesignSystemState::with_system(DesignSystem::for_language(
            language,
        )));
        cx.refresh_windows();
    }

    /// Run a `MiniApp` with default configuration
    ///
    /// Uses "`MiniApp`" as the default title and 900x700 window size.
    pub fn run_default<V, F>(build_view: F)
    where
        V: Render + 'static,
        F: FnOnce(&mut App) -> Entity<V> + 'static,
    {
        Self::run(MiniAppConfig::default(), build_view);
    }
}

/// Clamp a requested minimum window size to the usable dimensions of the
/// display that will host the new window. If no display is known, preserve the
/// requested value and let the platform select the appropriate display.
pub(super) fn clamp_window_min_size(
    min_size: Option<Size<Pixels>>,
    display_size: Option<Size<Pixels>>,
) -> Option<Size<Pixels>> {
    match (min_size, display_size) {
        (Some(min_size), Some(display_size)) => Some(min_size.min(&display_size)),
        (min_size, _) => min_size,
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn parse_window_min_size<I>(args: I) -> Result<Option<(f32, f32)>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let mut min_size = None;
    while let Some(argument) = args.next() {
        if argument != "--window-min-size" {
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| "--window-min-size requires WIDTHxHEIGHT".to_string())?;
        let (width, height) = value
            .split_once('x')
            .or_else(|| value.split_once('X'))
            .ok_or_else(|| {
                format!(
                    "invalid --window-min-size '{value}'; expected WIDTHxHEIGHT (for example 400x400)"
                )
            })?;
        let width = width.parse::<f32>().ok();
        let height = height.parse::<f32>().ok();
        match (width, height) {
            (Some(width), Some(height))
                if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 =>
            {
                min_size = Some((width, height));
            }
            _ => {
                return Err(format!(
                    "invalid --window-min-size '{value}'; expected positive WIDTHxHEIGHT (for example 400x400)"
                ));
            }
        }
    }
    Ok(min_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    #[::core::prelude::v1::test]
    fn tracked_window_sizes_prefers_live_resized_bounds_and_clamps_invalid_values() {
        let mut tracked = TrackedWindowSizes::default();
        let config = MiniAppConfig::new("Resize Test").size(900.0, 700.0);
        let id1 = WindowId::from(1);
        let id2 = WindowId::from(2);

        // Initial size followed by a user resize.
        tracked.record(id1, size(px(900.0), px(700.0)));
        tracked.record(id1, size(px(1440.0), px(920.0)));
        // Non-positive or non-finite transient bounds must not clobber the valid resize.
        tracked.record(id1, size(px(0.0), px(0.0)));
        tracked.record(id1, size(px(-10.0), px(500.0)));
        tracked.record(id1, size(px(f32::NAN), px(500.0)));

        assert_eq!(tracked.take_or_fallback(id1, &config), (1440.0, 920.0));
        // Entry is removed once consumed on close; fallback uses config size.
        assert_eq!(tracked.take_or_fallback(id1, &config), (900.0, 700.0));

        // Invalid config fallback is clamped to positive finite bounds.
        let invalid_config = MiniAppConfig::new("Bad").size(-5.0, f32::NAN);
        assert_eq!(
            tracked.take_or_fallback(id2, &invalid_config),
            (1.0, 1.0)
        );
    }

    #[::core::prelude::v1::test]
    fn persisted_state_round_trips_live_resized_dimensions() {
        let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "miniapp-live-resize-{}-{seq}.txt",
            std::process::id()
        ));
        let config = MiniAppConfig::new("Persist Resize")
            .size(900.0, 700.0)
            .state_file(&path);
        let mut tracked = TrackedWindowSizes::default();
        let window_id = WindowId::from(42);
        tracked.record(window_id, size(px(1280.0), px(840.0)));

        let (width, height) = tracked.take_or_fallback(window_id, &config);
        let snapshot = MiniAppState::snapshot(
            width,
            height,
            config.initial_theme,
            config.follow_system_theme,
            config.initial_language,
        );
        save_miniapp_state(&path, &snapshot).expect("save resized state");

        let restored = MiniApp::config_with_persisted_state(config);
        assert_eq!(restored.width, 1280.0);
        assert_eq!(restored.height, 840.0);
        let _ = std::fs::remove_file(&path);
    }
}
