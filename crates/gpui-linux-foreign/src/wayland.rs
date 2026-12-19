//! Wayland foreign-parent binding: GPUI editors in host surfaces (CLAP-wayland).
//!
//! Attach hands the host `wl_display*` and parent `wl_surface*` plus the
//! logical size and backing scale to [`linux_wayland_create_with`]; the
//! fork backend adopts the display in guest mode and creates its own
//! desync subsurface, seat, pointer, and keyboard on the host connection,
//! so input arrives from the compositor directly without host forwarding.
//! The `mouse_*`/`scroll`/`key` entries exist for hosts that prefer
//! forwarding raw events instead.
//!
//! [`linux_wayland_create_with`]: crate::wayland::linux_wayland_create_with

// Rust guideline compliant 2026-02-21

use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::lifecycle::AttachGuard;
use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, MouseDownEvent, MouseMoveEvent, PlatformInput, Render, ScrollDelta,
    ScrollWheelEvent, Styled as _, TouchPhase, Window, WindowOptions, div, point, px,
};
use gpui_foreign_parent::{FrameDecision, FrameScheduler, TransitionCell, ffi_boundary};
use gpui_linux::foreign_parent::{
    ForeignParentPlatform, WaylandForeignParent, clear_pending_wayland_foreign_parent,
    stash_pending_wayland_foreign_parent,
};

use crate::editor::{
    ForeignBackend, LinuxForeignContext, LinuxForeignEditor, PendingAttach, claim_ui_thread,
    forward_input, register_editor, unregister_editor, with_editor,
};
use crate::geometry::ForeignBounds;
use crate::input::{
    modifiers_from_bits, next_click_count, resolve_key_name, wayland_button_to_gpui,
};

/// Neutral placeholder root for the C entry point.
///
/// The C ABI cannot carry a Rust factory, so `gpui_linux_wayland_create`
/// renders an empty root. Hosts that need real editor content inject it
/// through [`linux_wayland_create_with`].
struct PlaceholderRootView;

impl Render for PlaceholderRootView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

/// Create a GPUI context embedded in a host Wayland surface, with content.
///
/// Rust-native constructor behind `gpui_linux_wayland_create`: plugin
/// crates call this with their own root-view factory instead of going
/// through the C ABI. Returns null when the host record is invalid, a
/// required Wayland global is missing, or the window fails to open. All
/// calls must happen on the host UI thread.
///
/// # Safety
///
/// `display` must be null or a live `wl_display*`, and `parent_surface`
/// must be null or a live `wl_surface*` on that display; both must outlive
/// the editor and callbacks active when close is requested.
pub unsafe fn linux_wayland_create_with<V: Render + 'static>(
    display: *mut c_void,
    parent_surface: *mut c_void,
    width: u32,
    height: u32,
    scale: f32,
    label: &str,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> *mut LinuxForeignContext {
    ffi_boundary(std::ptr::null_mut(), || {
        // SAFETY: null-checked here; the caller guarantees the liveness documented above.
        let (Some(host), Some(bounds)) = (
            unsafe { WaylandForeignParent::new(display, parent_surface, width, height, scale) },
            ForeignBounds::new(width, height, scale),
        ) else {
            return std::ptr::null_mut();
        };
        let Some(_attach) = AttachGuard::enter() else {
            return std::ptr::null_mut();
        };
        let mut pending = PendingAttach::new();
        let platform = match ForeignParentPlatform::new_wayland(&host) {
            Ok(platform) => Rc::new(platform),
            Err(_) => return std::ptr::null_mut(),
        };

        // Claim the UI thread only now that this create's own
        // validation (host, bounds, platform) has passed, so a failed
        // first call cannot claim it for the wrong thread.
        if !claim_ui_thread() {
            return std::ptr::null_mut();
        }

        // Stash the host record so `open_window` takes it one-shot during
        // `app.run()`.
        stash_pending_wayland_foreign_parent(host);
        let app = gpui::Application::with_platform(platform.clone());
        // The foreign `run()` invokes the launch callback synchronously, so
        // pin the app cell for the lifetime of the editor.
        let app_cell = app.clone_app_cell();
        pending.pin = Some(app_cell.clone());

        let opened = Rc::new(Cell::new(None));
        let opened_capture = Rc::clone(&opened);
        let guest_dirty = Rc::new(Cell::new(true));
        let guest_dirty_capture = Rc::clone(&guest_dirty);
        let create_label = label.to_owned();
        app.run(move |cx: &mut App| {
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
                Ok(handle) => opened_capture.set(Some(*handle)),
                Err(err) => {
                    eprintln!(
                        "gpui-linux-foreign: Wayland open_window failed for {create_label}: {err:#}"
                    );
                }
            }
        });

        let Some(window) = opened.get() else {
            clear_pending_wayland_foreign_parent();
            return std::ptr::null_mut();
        };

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
        register_editor(ForeignBackend::Wayland, editor, app_cell)
    })
}

/// Closes a Wayland token, deferring resources and the app pin through active callbacks.
///
/// Unknown, stale, wrong-backend and wrong-thread ids do nothing. The host
/// parent must outlive callbacks already in progress when close is requested.
pub fn linux_wayland_destroy(editor_id: u64) {
    unregister_editor(editor_id, ForeignBackend::Wayland);
}

/// Request one frame. Call from the host frame timer: pumps native events,
/// converges any debounced resize, then forwards one throttled frame
/// request — overdrive is coalesced, and pumps while windowless are
/// dropped and counted.
pub fn linux_wayland_request_frame(editor_id: u64) {
    with_editor(editor_id, ForeignBackend::Wayland, |editor| {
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
pub fn linux_wayland_resize(editor_id: u64, width: u32, height: u32, scale: f32) {
    let Some(bounds) = ForeignBounds::new(width, height, scale) else {
        return;
    };
    with_editor(editor_id, ForeignBackend::Wayland, |editor| {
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
pub fn linux_wayland_set_active(editor_id: u64, active: bool) {
    with_editor(editor_id, ForeignBackend::Wayland, |editor| {
        editor.active.update(active);
    });
}

/// Report host pointer enter/leave; transitions only reach GPUI.
pub fn linux_wayland_set_hovered(editor_id: u64, hovered: bool) {
    with_editor(editor_id, ForeignBackend::Wayland, |editor| {
        editor.hovered.update(hovered);
    });
}

/// Forwarded pointer motion in logical pixels plus modifier bits.
pub fn linux_wayland_mouse_move(editor_id: u64, x: f32, y: f32, modifiers: Modifiers) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    with_editor(editor_id, ForeignBackend::Wayland, |editor| {
        let pressed_button = editor.pressed_button.get();
        editor.scheduler.invalidate();
        editor.platform.input_foreign(
            editor.window,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button,
                modifiers,
            }),
        );
    });
}

/// Forwarded button press/release: evdev code, logical position, modifier
/// bits, and a millisecond clock for click counts.
pub fn linux_wayland_mouse_button(
    editor_id: u64,
    button_code: u32,
    pressed: bool,
    x: f32,
    y: f32,
    modifiers: Modifiers,
    now_ms: u64,
) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    with_editor(editor_id, ForeignBackend::Wayland, |editor| {
        let button = wayland_button_to_gpui(button_code);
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
            forward_input(
                editor_id,
                ForeignBackend::Wayland,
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
            forward_input(
                editor_id,
                ForeignBackend::Wayland,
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

/// Forwarded scroll in lines plus modifier bits.
pub fn linux_wayland_scroll(
    editor_id: u64,
    x: f32,
    y: f32,
    delta_x: f32,
    delta_y: f32,
    modifiers: Modifiers,
) {
    if !x.is_finite() || !y.is_finite() || !delta_x.is_finite() || !delta_y.is_finite() {
        return;
    }
    forward_input(
        editor_id,
        ForeignBackend::Wayland,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: point(px(x), px(y)),
            delta: ScrollDelta::Lines(point(delta_x, delta_y)),
            modifiers,
            touch_phase: TouchPhase::Moved,
        }),
    );
}

/// Forwarded key press/release: XKB keysym, optional commit text, and
/// modifier bits. Repeats are held presses (`is_repeat`).
pub fn linux_wayland_key(
    editor_id: u64,
    keysym: u32,
    pressed: bool,
    is_repeat: bool,
    text: Option<&str>,
    modifiers: Modifiers,
) {
    let key = resolve_key_name(keysym, text);
    let key_char = if pressed {
        text.map(str::to_owned)
    } else {
        None
    };
    if pressed {
        forward_input(
            editor_id,
            ForeignBackend::Wayland,
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke {
                    modifiers,
                    key,
                    key_char,
                },
                is_held: is_repeat,
                prefer_character_input: false,
            }),
        );
    } else {
        forward_input(
            editor_id,
            ForeignBackend::Wayland,
            PlatformInput::KeyUp(KeyUpEvent {
                keystroke: Keystroke {
                    modifiers,
                    key,
                    key_char: None,
                },
            }),
        );
    }
}

/// Decode C-ABI modifier bits for the forwarded-input entries.
pub fn linux_wayland_modifiers(bits: u8) -> Modifiers {
    modifiers_from_bits(bits)
}

/// Placeholder-backed create for the C entry point (see [`linux_wayland_create_with`]).
///
/// # Safety
///
/// See [`linux_wayland_create_with`].
pub(crate) unsafe fn linux_wayland_create_placeholder(
    display: *mut c_void,
    parent_surface: *mut c_void,
    width: u32,
    height: u32,
    scale: f32,
    label: &str,
) -> *mut LinuxForeignContext {
    // SAFETY: forwarded from the caller contract (see the function docs).
    unsafe {
        linux_wayland_create_with(
            display,
            parent_surface,
            width,
            height,
            scale,
            label,
            |_, cx| cx.new(|_| PlaceholderRootView),
        )
    }
}
