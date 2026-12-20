//! X11 foreign-parent binding: GPUI editors in host windows (VST3, CLAP-x11).
//!
//! Attach hands the host XID, logical size, and backing scale to
//! [`linux_x11_create_with`]; the fork backend creates one undecorated
//! child at parent origin (0, 0) and selects input on it, so pointer,
//! keyboard (via XIM), and `ConfigureNotify` arrive over the guest's own
//! X connection without host forwarding. The `mouse_*`/`scroll`/`key`
//! entries exist for hosts that prefer forwarding raw events instead.
//!
//! [`linux_x11_create_with`]: crate::x11::linux_x11_create_with

// Rust guideline compliant 2026-02-21

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::lifecycle::{AttachGuard, SharedContextSlot};
use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke,
    MouseDownEvent, MouseMoveEvent, PlatformInput, QuitMode, Render, ScrollDelta, ScrollWheelEvent,
    Styled as _, Window, WindowOptions, div, point, px,
};
use gpui_foreign_parent::{FrameDecision, FrameScheduler, TransitionCell, ffi_boundary};
use gpui_linux::foreign_parent::{
    ForeignParentPlatform, X11ForeignParent, clear_pending_x11_foreign_parent,
    stash_pending_x11_foreign_parent,
};

use crate::editor::{
    ForeignBackend, LinuxForeignContext, LinuxForeignEditor, PendingAttach, SharedLinuxContext,
    claim_ui_thread, dispatch_input, forward_input, permits_create, register_editor,
    unregister_editor, with_editor,
};
use crate::geometry::ForeignBounds;
use crate::input::{
    next_click_count, resolve_key_name, x11_button_to_gpui, x11_state_to_modifiers,
};

/// Neutral placeholder root for the C entry point.
///
/// The C ABI cannot carry a Rust factory, so `gpui_linux_x11_create`
/// renders an empty root. Hosts that need real editor content inject it
/// through [`linux_x11_create_with`].
struct PlaceholderRootView;

impl Render for PlaceholderRootView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

thread_local! {
    /// Process-wide (UI-thread) `Weak`-held shared X11 platform, GPU context,
    /// text system, and `AppCell` reused across concurrent X11 foreign editors.
    static SHARED_X11_CONTEXT: SharedContextSlot<SharedLinuxContext> =
        const { SharedContextSlot::new() };
}

fn shared_x11_context() -> Option<Rc<SharedLinuxContext>> {
    let Ok(result) = SHARED_X11_CONTEXT.try_with(|slot| {
        slot.get_or_try_init(|| {
            ForeignParentPlatform::new_x11().map(|platform| {
                let platform = Rc::new(platform);
                let app = gpui::Application::with_platform(platform.clone())
                    .with_quit_mode(QuitMode::Explicit);
                // The foreign `run()` invokes the launch callback synchronously,
                // syncing displays once without starting an event loop.
                let app_cell = app.clone_app_cell();
                app.run(|_| {});
                SharedLinuxContext { app_cell, platform }
            })
        })
    }) else {
        return None;
    };
    result.ok()
}

/// Create a GPUI context embedded in a host X11 window, with content.
///
/// Rust-native constructor behind `gpui_linux_x11_create`: plugin crates
/// call this with their own root-view factory instead of going through the
/// C ABI. Returns null when the host record is invalid, no X display is
/// reachable, or the window fails to open. All calls must happen on the
/// host UI thread.
pub fn linux_x11_create_with<V: Render + 'static>(
    parent: u32,
    width: u32,
    height: u32,
    scale: f32,
    label: &str,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> *mut LinuxForeignContext {
    ffi_boundary(std::ptr::null_mut(), || {
        if !permits_create() {
            return std::ptr::null_mut();
        }
        let (Some(host), Some(bounds)) = (
            X11ForeignParent::new(parent, width, height, scale),
            ForeignBounds::new(width, height, scale),
        ) else {
            return std::ptr::null_mut();
        };
        let Some(_attach) = AttachGuard::enter() else {
            return std::ptr::null_mut();
        };
        let mut pending = PendingAttach::new();
        let Some(shared) = shared_x11_context() else {
            return std::ptr::null_mut();
        };

        // Claim the UI thread only now that this create's own
        // validation (host, bounds, platform) has passed, so a failed
        // first call cannot claim it for the wrong thread.
        if !claim_ui_thread() {
            return std::ptr::null_mut();
        }

        // Stash the host record so `open_window` takes it one-shot.
        stash_pending_x11_foreign_parent(host);
        pending.pin = Some(Rc::clone(&shared));

        let guest_dirty = Rc::new(Cell::new(true));
        let guest_dirty_capture = Rc::clone(&guest_dirty);
        let opened_window = {
            let mut cx = shared.app_cell.borrow_mut();
            match cx.open_window(
                WindowOptions {
                    window_bounds: None,
                    ..Default::default()
                },
                move |window, cx| {
                    let root = build_root_view(window, cx);
                    let dirty = Rc::clone(&guest_dirty_capture);
                    cx.observe(&root, move |_, _| {
                        dirty.set(true);
                    })
                    .detach();
                    let dirty_appearance = Rc::clone(&guest_dirty_capture);
                    window
                        .observe_window_appearance(move |_, _| {
                            dirty_appearance.set(true);
                        })
                        .detach();
                    root
                },
            ) {
                // `WindowHandle` derefs to its `AnyWindowHandle`.
                Ok(handle) => Some(*handle),
                Err(err) => {
                    eprintln!("gpui-linux-foreign: X11 open_window failed for {label}: {err:#}");
                    None
                }
            }
        };

        let Some(window) = opened_window else {
            clear_pending_x11_foreign_parent();
            return std::ptr::null_mut();
        };

        let platform = Rc::clone(&shared.platform);
        let active = TransitionCell::new(false);
        let hovered = TransitionCell::new(false);
        let platform_capture = Rc::clone(&platform);
        let dirty_active = Rc::clone(&guest_dirty);
        active.on_change(move |value| {
            dirty_active.set(true);
            platform_capture.set_foreign_active(window, value);
        });
        let platform_capture = Rc::clone(&platform);
        let dirty_hovered = Rc::clone(&guest_dirty);
        hovered.on_change(move |value| {
            dirty_hovered.set(true);
            platform_capture.set_foreign_hovered(window, value);
        });

        let editor = LinuxForeignEditor {
            platform,
            app_cell: Rc::downgrade(&shared.app_cell),
            window,
            bounds: Cell::new(bounds),
            scheduler: FrameScheduler::new(),
            guest_dirty,
            dropped_frames: AtomicUsize::new(0),
            active,
            hovered,
            pressed_button: Cell::new(None),
            last_click_ms: Cell::new(0),
            last_click_button: Cell::new(None),
            last_click_at: Cell::new((0.0, 0.0)),
            click_count: Cell::new(0),
        };
        register_editor(ForeignBackend::X11, editor, shared)
    })
}

/// Closes an X11 token, deferring resources and the app pin through active callbacks.
///
/// Unknown, stale, wrong-backend and wrong-thread ids do nothing. The host
/// parent must outlive callbacks already in progress when close is requested.
pub fn linux_x11_destroy(editor_id: u64) {
    unregister_editor(editor_id, ForeignBackend::X11);
}

/// Request one frame. Call from the host frame timer (VST3 `IRunLoop` or
/// equivalent): pumps native events, converges any debounced resize, then
/// forwards one throttled frame request — overdrive is coalesced, and
/// pumps while windowless are dropped and counted.
pub fn linux_x11_request_frame(editor_id: u64) {
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        editor.platform.pump_events();
        if editor.is_closed() {
            return;
        }
        if !editor.platform.has_window(editor.window) {
            editor.dropped_frames.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if editor.guest_dirty.replace(false) {
            editor.scheduler.invalidate();
        }
        editor.scheduler.poll_resize(|(width, height, scale)| {
            editor
                .platform
                .resize_foreign(editor.window, width, height, scale);
            true
        });
        if editor.scheduler.next_frame() != FrameDecision::RenderNow {
            return;
        }
        editor.platform.request_frame(editor.window);
    });
}

/// Host-driven resize. Invalid geometry is ignored, and unchanged
/// `(width, height, scale)` notifications short-circuit without re-running
/// surface reconfiguration or invalidation. Otherwise bounds track the
/// newest host size immediately while the surface reconfigure is debounced.
pub fn linux_x11_resize(editor_id: u64, width: u32, height: u32, scale: f32) {
    let Some(bounds) = ForeignBounds::new(width, height, scale) else {
        return;
    };
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        if !editor.bounds.get().differs_from(bounds) {
            return;
        }
        editor.bounds.set(bounds);
        editor
            .scheduler
            .resize((width, height, scale), |(width, height, scale)| {
                // The fork's resize_foreign returns () and only logs
                // failures, so success cannot be verified from here
                // (unlike the Windows readback). Until the fork
                // returns a Result, a failed resize is recorded as
                // applied; see contract section 15, item 6.
                editor
                    .platform
                    .resize_foreign(editor.window, width, height, scale);
                true
            });
    });
}

/// Report host focus changes; transitions only reach GPUI.
pub fn linux_x11_set_active(editor_id: u64, active: bool) {
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        editor.active.update(active);
    });
}

/// Report host pointer enter/leave; transitions only reach GPUI.
pub fn linux_x11_set_hovered(editor_id: u64, hovered: bool) {
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        editor.hovered.update(hovered);
    });
}

/// Forwarded pointer motion in logical pixels plus the X11 state mask.
pub fn linux_x11_mouse_move(editor_id: u64, x: f32, y: f32, state_mask: u16) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        let pressed_button = editor.pressed_button.get();
        dispatch_input(
            editor,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button,
                modifiers: x11_state_to_modifiers(state_mask),
            }),
        );
    });
}

/// Forwarded button press/release: X11 detail, logical position, state
/// mask, and a millisecond clock for click counts.
pub fn linux_x11_mouse_button(
    editor_id: u64,
    detail: u32,
    pressed: bool,
    x: f32,
    y: f32,
    state_mask: u16,
    now_ms: u64,
) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        let button = x11_button_to_gpui(detail);
        let modifiers = x11_state_to_modifiers(state_mask);
        let position = point(px(x), px(y));
        if pressed {
            let (last_x, last_y) = editor.last_click_at.get();
            let distance = ((x - last_x).powi(2) + (y - last_y).powi(2)).sqrt();
            let count = next_click_count(
                editor.click_count.get(),
                editor.last_click_button.get(),
                button,
                now_ms.saturating_sub(editor.last_click_ms.get()),
                distance,
            );
            editor.pressed_button.set(Some(button));
            editor.click_count.set(count);
            editor.last_click_button.set(Some(button));
            editor.last_click_ms.set(now_ms);
            editor.last_click_at.set((x, y));
            dispatch_input(
                editor,
                PlatformInput::MouseDown(MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count: count,
                    first_mouse: false,
                }),
            );
        } else {
            if editor.pressed_button.get() == Some(button) {
                editor.pressed_button.set(None);
            }
            dispatch_input(
                editor,
                PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count: editor.click_count.get(),
                }),
            );
        }
    });
}

/// Forwarded scroll in lines plus the X11 state mask.
pub fn linux_x11_scroll(
    editor_id: u64,
    x: f32,
    y: f32,
    delta_x: f32,
    delta_y: f32,
    state_mask: u16,
) {
    if !x.is_finite() || !y.is_finite() || !delta_x.is_finite() || !delta_y.is_finite() {
        return;
    }
    forward_input(
        editor_id,
        ForeignBackend::X11,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: point(px(x), px(y)),
            delta: ScrollDelta::Lines(point(delta_x, delta_y)),
            modifiers: x11_state_to_modifiers(state_mask),
            touch_phase: gpui::TouchPhase::Moved,
        }),
    );
}

/// Dispatches a forwarded X11 key event to an already-borrowed editor without
/// re-entering the thread-local registry.
pub(crate) fn dispatch_x11_key(
    editor: &LinuxForeignEditor,
    keysym: u32,
    pressed: bool,
    is_repeat: bool,
    text: Option<&str>,
    state_mask: u16,
) {
    let modifiers = x11_state_to_modifiers(state_mask);
    let key = resolve_key_name(keysym, text);
    let input = if pressed {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                modifiers,
                key,
                key_char: text.map(str::to_owned),
            },
            is_held: is_repeat,
            prefer_character_input: false,
        })
    } else {
        PlatformInput::KeyUp(KeyUpEvent {
            keystroke: Keystroke {
                modifiers,
                key,
                key_char: None,
            },
        })
    };
    dispatch_input(editor, input);
}

/// Forwarded key press/release: X11 keysym, optional commit text, and the
/// X11 state mask. Repeats are held presses (`is_repeat`).
pub fn linux_x11_key(
    editor_id: u64,
    keysym: u32,
    pressed: bool,
    is_repeat: bool,
    text: Option<&str>,
    state_mask: u16,
) {
    with_editor(editor_id, ForeignBackend::X11, |editor| {
        dispatch_x11_key(editor, keysym, pressed, is_repeat, text, state_mask);
    });
}

/// Placeholder-backed create for the C entry point (see [`linux_x11_create_with`]).
pub(crate) fn linux_x11_create_placeholder(
    parent: u32,
    width: u32,
    height: u32,
    scale: f32,
    label: &str,
) -> *mut LinuxForeignContext {
    linux_x11_create_with(parent, width, height, scale, label, |_, cx| {
        cx.new(|_| PlaceholderRootView)
    })
}
