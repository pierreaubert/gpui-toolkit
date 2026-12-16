//! Press-tracking regression pins for U8 (bugs-20251215.md).
//!
//! The notification action/dismiss buttons and the toast close button fired
//! on a bare `on_mouse_up(MouseButton::Left)` with no press tracking on the
//! element. GPUI dispatches mouse-up to whatever element is under the cursor
//! at release, so a drag starting elsewhere and ending over a button ran the
//! handler without a click — for side-effect actions (e.g. "Disconnect") that
//! fires real operations from an accidental drag release.
//!
//! Each test proves both halves of the contract:
//!   1. positive control — a real press+release on the button DOES fire it
//!      (so the coordinates and event path are proven, not assumed);
//!   2. the regression — a drag that starts elsewhere and releases over the
//!      button must NOT fire the handler.

use gpui::{
    Context, IntoElement, Modifiers, MouseButton, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
use gpui_ui_kit::notification::Notification;
use gpui_ui_kit::toast::Toast;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

// ============================================================================
// Toast close button
// ============================================================================

struct DragCloseHost {
    close_count: Arc<AtomicUsize>,
}

impl Render for DragCloseHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let close_count = self.close_count.clone();
        div().size_full().child(
            Toast::new("u8-close-toast", "This toast can be closed")
                .closeable(true)
                .on_close(move |_window, _cx| {
                    close_count.fetch_add(1, Ordering::SeqCst);
                }),
        )
    }
}

#[gpui::test]
async fn test_toast_close_ignores_drag_release(cx: &mut TestAppContext) {
    let close_count = Arc::new(AtomicUsize::new(0));
    let close_count_for_window = close_count.clone();
    let window = cx.add_window(move |_window, _cx| DragCloseHost {
        close_count: close_count_for_window,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // Positive control: a real press+release on the close button fires it.
    let bounds = vcx
        .debug_bounds("u8-close-toast-close")
        .expect("missing debug_bounds for u8-close-toast-close");
    let center = bounds.center();
    vcx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        close_count.load(Ordering::SeqCst),
        1,
        "positive control: press+release on the close button must fire it"
    );

    // Regression: a drag starting on the toast body and releasing over the
    // close button must NOT fire the handler.
    let press = point(center.x - px(60.0), center.y);
    vcx.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(center, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        close_count.load(Ordering::SeqCst),
        1,
        "a drag release over the close button must not fire it (counter stays 1)"
    );
}

// ============================================================================
// Notification dismiss button
// ============================================================================

struct DragDismissHost {
    dismiss_count: Arc<AtomicUsize>,
}

impl Render for DragDismissHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let dismiss_count = self.dismiss_count.clone();
        div().size(px(400.0)).child(
            Notification::new("u8-dismiss-notification", "Connection lost")
                .dismissible(true)
                .on_dismiss(move |_window, _cx| {
                    dismiss_count.fetch_add(1, Ordering::SeqCst);
                }),
        )
    }
}

#[gpui::test]
async fn test_notification_dismiss_ignores_drag_release(cx: &mut TestAppContext) {
    let dismiss_count = Arc::new(AtomicUsize::new(0));
    let dismiss_count_for_window = dismiss_count.clone();
    let window = cx.add_window(move |_window, _cx| DragDismissHost {
        dismiss_count: dismiss_count_for_window,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // Derived geometry: the banner is w_full inside a 400px host with px_4
    // (16px) horizontal padding, so the last (rightmost) child's right edge
    // sits at x = 400 - 16 = 384; aiming 3px inside that edge lands in the
    // dismiss button's padding regardless of glyph width. The banner is one
    // items_center row at y = 0; y = 22 is inside the button's vertical band
    // for any plausible font metric.
    let button = point(px(381.0), px(22.0));

    // Positive control: a real press+release on the button fires it.
    vcx.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        dismiss_count.load(Ordering::SeqCst),
        1,
        "positive control: press+release on the dismiss button must fire it"
    );

    // Regression: a drag starting on the banner body and releasing over the
    // dismiss button must NOT fire the handler.
    let press = point(px(60.0), px(22.0));
    vcx.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(button, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        dismiss_count.load(Ordering::SeqCst),
        1,
        "a drag release over the dismiss button must not fire it (counter stays 1)"
    );
}

// ============================================================================
// Notification action button
// ============================================================================

struct DragActionHost {
    action_count: Arc<AtomicUsize>,
}

impl Render for DragActionHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let action_count = self.action_count.clone();
        div().size(px(400.0)).child(
            Notification::new("u8-action-notification", "Connection lost")
                .action("Disconnect", move |_window, _cx| {
                    action_count.fetch_add(1, Ordering::SeqCst);
                })
                .dismissible(false),
        )
    }
}

#[gpui::test]
async fn test_notification_action_ignores_drag_release(cx: &mut TestAppContext) {
    let action_count = Arc::new(AtomicUsize::new(0));
    let action_count_for_window = action_count.clone();
    let window = cx.add_window(move |_window, _cx| DragActionHost {
        action_count: action_count_for_window,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // Same derived geometry as the dismiss test; with dismissible(false) the
    // action button is the banner's last child, so its right edge is again
    // at x = 384 and x = 381 lands inside its px_3 padding band.
    let button = point(px(381.0), px(22.0));

    // Positive control: a real press+release on the button fires it.
    vcx.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        action_count.load(Ordering::SeqCst),
        1,
        "positive control: press+release on the action button must fire it"
    );

    // Regression: a drag starting on the banner body and releasing over the
    // action button must NOT fire the handler.
    let press = point(px(60.0), px(22.0));
    vcx.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(button, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        action_count.load(Ordering::SeqCst),
        1,
        "a drag release over the action button must not fire it (counter stays 1)"
    );
}