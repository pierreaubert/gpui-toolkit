use super::slider_disabled_view::SliderDisabledView;
use super::slider_percentage_view::SliderPercentageView;
use super::slider_scroll_wheel_view::SliderScrollWheelView;
use super::slider_test_view::SliderTestView;
use super::slider_value_change_view::SliderValueChangeView;
use gpui::{
    Context, InteractiveElement, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    ScrollDelta, ScrollWheelEvent, Styled, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point,
};
use gpui_ui_kit::slider::{Slider, SliderSize};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Ordinary wheel input navigates; Alt/Option wheel input edits the slider.
#[gpui::test]
async fn test_slider_alt_scroll_preserves_parent_navigation(cx: &mut TestAppContext) {
    struct ScrollView {
        value: Rc<RefCell<f32>>,
        changes: Arc<AtomicUsize>,
        parent_scrolls: Arc<AtomicUsize>,
    }

    impl Render for ScrollView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let value = self.value.clone();
            let changes = self.changes.clone();
            let parent_scrolls = self.parent_scrolls.clone();
            div()
                .size_full()
                .on_scroll_wheel(move |_, _, _| {
                    parent_scrolls.fetch_add(1, Ordering::SeqCst);
                })
                .child(
                    Slider::new("alt-scroll-slider")
                        .value(*self.value.borrow())
                        .min(0.0)
                        .max(100.0)
                        .scroll_requires_alt(true)
                        .on_change(move |next, _, _| {
                            *value.borrow_mut() = next;
                            changes.fetch_add(1, Ordering::SeqCst);
                        }),
                )
        }
    }

    let value = Rc::new(RefCell::new(50.0));
    let changes = Arc::new(AtomicUsize::new(0));
    let parent_scrolls = Arc::new(AtomicUsize::new(0));
    let window = cx.add_window({
        let value = value.clone();
        let changes = changes.clone();
        let parent_scrolls = parent_scrolls.clone();
        move |_, _| ScrollView {
            value,
            changes,
            parent_scrolls,
        }
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    // The minimal view places the slider at the window origin. Positive
    // callback assertions below prove that this point reaches its real track.
    let position = point(gpui::px(100.0), gpui::px(10.0));

    cx.simulate_event(ScrollWheelEvent {
        position,
        delta: ScrollDelta::Lines(point(1.0, 0.0)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    cx.run_until_parked();
    assert_eq!(*value.borrow(), 50.0);
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    assert_eq!(parent_scrolls.load(Ordering::SeqCst), 1);

    cx.simulate_event(ScrollWheelEvent {
        position,
        delta: ScrollDelta::Lines(point(1.0, 0.0)),
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        touch_phase: TouchPhase::Moved,
    });
    cx.run_until_parked();
    assert!(
        *value.borrow() > 50.0,
        "Alt/Option wheel must edit the value"
    );
    assert_eq!(changes.load(Ordering::SeqCst), 1);
    assert_eq!(parent_scrolls.load(Ordering::SeqCst), 1);
}

#[gpui::test]
async fn test_slider_renders(cx: &mut TestAppContext) {
    let _window = cx.add_window(|_window, _cx| SliderTestView);
}

/// Test different size variants
#[gpui::test]
async fn test_slider_sizes(cx: &mut TestAppContext) {
    struct SizeTestView;

    impl Render for SizeTestView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    Slider::new("slider-sm")
                        .size(SliderSize::Sm)
                        .value(0.25)
                        .min(0.0)
                        .max(1.0),
                )
                .child(
                    Slider::new("slider-md")
                        .size(SliderSize::Md)
                        .value(0.5)
                        .min(0.0)
                        .max(1.0),
                )
                .child(
                    Slider::new("slider-lg")
                        .size(SliderSize::Lg)
                        .value(0.75)
                        .min(0.0)
                        .max(1.0),
                )
        }
    }

    let _window = cx.add_window(|_window, _cx| SizeTestView);
}

#[gpui::test]
async fn test_slider_value_change_callback(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderValueChangeView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    // Initial value should be 50
    assert!(
        ((*value.borrow()) - 50.0).abs() < 0.01,
        "Initial value should be 50"
    );
}

/// Test scroll wheel up increases value
#[gpui::test]
async fn test_slider_scroll_wheel_up_increases_value(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderScrollWheelView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    assert!(
        ((*value.borrow()) - 50.0).abs() < 0.01,
        "Initial value should be 50"
    );

    {
        let bounds = cx.debug_bounds("scroll-wheel-slider").expect("missing debug_bounds for scroll-wheel-slider");
        let center = bounds.center();

        cx.simulate_event(ScrollWheelEvent {
            position: center,
            delta: ScrollDelta::Lines(point(0.0, -1.0)), // Negative = scroll up
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();

        let new_val = *value.borrow();
        assert!(
            new_val > 50.0,
            "Value should increase after scroll up, got {new_val}"
        );
        assert_eq!(
            change_count.load(Ordering::SeqCst),
            1,
            "on_change should have been called once"
        );
    }
}

/// Test scroll wheel down decreases value
#[gpui::test]
async fn test_slider_scroll_wheel_down_decreases_value(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderScrollWheelView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("scroll-wheel-slider").expect("missing debug_bounds for scroll-wheel-slider");
        let center = bounds.center();

        cx.simulate_event(ScrollWheelEvent {
            position: center,
            delta: ScrollDelta::Lines(point(0.0, 1.0)), // Positive = scroll down
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();

        let new_val = *value.borrow();
        assert!(
            new_val < 50.0,
            "Value should decrease after scroll down, got {new_val}"
        );
    }
}

/// Test scroll wheel with Shift for fine control
#[gpui::test]
async fn test_slider_scroll_wheel_shift_fine_control(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderScrollWheelView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("scroll-wheel-slider").expect("missing debug_bounds for scroll-wheel-slider");
        let center = bounds.center();

        cx.simulate_event(ScrollWheelEvent {
            position: center,
            delta: ScrollDelta::Lines(point(0.0, -1.0)),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();

        let new_val = *value.borrow();
        assert!(
            new_val > 50.0 && new_val < 51.0,
            "Shift+scroll should give fine control, got {new_val}"
        );
    }
}

/// Test scroll wheel respects bounds (clamped at max)
#[gpui::test]
async fn test_slider_scroll_wheel_respects_max_bound(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(95.0)); // Near max
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderScrollWheelView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("scroll-wheel-slider").expect("missing debug_bounds for scroll-wheel-slider");
        let center = bounds.center();

        for _ in 0..10 {
            cx.simulate_event(ScrollWheelEvent {
                position: center,
                delta: ScrollDelta::Lines(point(0.0, -1.0)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            });
            cx.run_until_parked();
        }

        let new_val = *value.borrow();
        assert!(
            new_val <= 100.0,
            "Value should be clamped at max (100), got {new_val}"
        );
    }
}

/// Test scroll wheel respects bounds (clamped at min)
#[gpui::test]
async fn test_slider_scroll_wheel_respects_min_bound(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(5.0)); // Near min
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderScrollWheelView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("scroll-wheel-slider").expect("missing debug_bounds for scroll-wheel-slider");
        let center = bounds.center();

        for _ in 0..10 {
            cx.simulate_event(ScrollWheelEvent {
                position: center,
                delta: ScrollDelta::Lines(point(0.0, 1.0)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            });
            cx.run_until_parked();
        }

        let new_val = *value.borrow();
        assert!(
            new_val >= 0.0,
            "Value should be clamped at min (0), got {new_val}"
        );
    }
}

/// Test disabled slider ignores scroll wheel
#[gpui::test]
async fn test_slider_disabled_ignores_scroll_wheel(cx: &mut TestAppContext) {
    let change_count = Arc::new(AtomicUsize::new(0));
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderDisabledView {
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("disabled-slider").expect("missing debug_bounds for disabled-slider");
        let center = bounds.center();

        cx.simulate_event(ScrollWheelEvent {
            position: center,
            delta: ScrollDelta::Lines(point(0.0, -1.0)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();

        assert_eq!(
            change_count.load(Ordering::SeqCst),
            0,
            "Disabled slider should not respond to scroll wheel"
        );
    }
}

/// Test disabled slider ignores clicks
#[gpui::test]
async fn test_slider_disabled_ignores_clicks(cx: &mut TestAppContext) {
    let change_count = Arc::new(AtomicUsize::new(0));
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderDisabledView {
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("disabled-slider").expect("missing debug_bounds for disabled-slider");
        let center = bounds.center();
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        assert_eq!(
            change_count.load(Ordering::SeqCst),
            0,
            "Disabled slider should not respond to clicks"
        );
    }
}

/// Test clicking on slider track changes value
#[gpui::test]
async fn test_slider_click_changes_value(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderValueChangeView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("change-test-slider").expect("missing debug_bounds for change-test-slider");
        // Click near the right side of the track
        let right_side = gpui::point(bounds.right() - gpui::px(10.0), bounds.center().y);
        cx.simulate_mouse_down(right_side, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        let new_val = *value.borrow();
        // Value should be near maximum since we clicked near the right
        assert!(
            new_val > 80.0,
            "Clicking right side should set high value, got {new_val}"
        );
    }
}

/// Test dragging a slider changes its bound value.
///
/// This intentionally uses fixed coordinates in a minimal full-window view
/// rather than `debug_bounds`, because optional debug bounds allowed the
/// previous interaction regression to pass without exercising the slider.
#[gpui::test]
async fn test_slider_drag_changes_value(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderValueChangeView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    let start = gpui::point(gpui::px(100.0), gpui::px(10.0));
    let end = gpui::point(gpui::px(180.0), gpui::px(10.0));

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();

    let new_val = *value.borrow();
    assert!(
        new_val > 50.0,
        "Dragging right should increase value from 50, got {new_val}"
    );
    assert!(
        change_count.load(Ordering::SeqCst) > 0,
        "on_change should have been called during drag"
    );
}

/// Test percentage stays clamped at 100% max
#[gpui::test]
async fn test_slider_percentage_clamped_at_max(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(100.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderPercentageView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("percentage-slider").expect("missing debug_bounds for percentage-slider");
        let center = bounds.center();

        for _ in 0..5 {
            cx.simulate_event(ScrollWheelEvent {
                position: center,
                delta: ScrollDelta::Lines(point(0.0, -1.0)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            });
            cx.run_until_parked();
        }

        let final_val = *value.borrow();
        assert!(
            final_val <= 100.0,
            "Percentage should not exceed 100%, got {final_val}"
        );
    }
}

/// Test percentage stays clamped at 0% min
#[gpui::test]
async fn test_slider_percentage_clamped_at_min(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(0.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderPercentageView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("percentage-slider").expect("missing debug_bounds for percentage-slider");
        let center = bounds.center();

        for _ in 0..5 {
            cx.simulate_event(ScrollWheelEvent {
                position: center,
                delta: ScrollDelta::Lines(point(0.0, 1.0)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            });
            cx.run_until_parked();
        }

        let final_val = *value.borrow();
        assert!(
            final_val >= 0.0,
            "Percentage should not go below 0%, got {final_val}"
        );
    }
}

/// Test multiple scroll events accumulate
#[gpui::test]
async fn test_slider_multiple_scroll_events(cx: &mut TestAppContext) {
    let value: Rc<RefCell<f32>> = Rc::new(RefCell::new(50.0));
    let change_count = Arc::new(AtomicUsize::new(0));

    let value_clone = value.clone();
    let change_count_clone = change_count.clone();

    let window = cx.add_window(move |_window, _cx| SliderScrollWheelView {
        value: value_clone,
        change_count: change_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("scroll-wheel-slider").expect("missing debug_bounds for scroll-wheel-slider");
        let center = bounds.center();

        // Scroll up 3 times
        for _ in 0..3 {
            cx.simulate_event(ScrollWheelEvent {
                position: center,
                delta: ScrollDelta::Lines(point(0.0, -1.0)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            });
            cx.run_until_parked();
        }

        let new_val = *value.borrow();
        assert!(
            new_val > 60.0,
            "Value should increase significantly after 3 scrolls, got {new_val}"
        );
        assert!(
            change_count.load(Ordering::SeqCst) >= 3,
            "on_change should have been called at least 3 times"
        );
    }
}

#[gpui::test]
async fn test_slider_with_labels(cx: &mut TestAppContext) {
    struct LabeledSliderView;

    impl Render for LabeledSliderView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(
                Slider::new("labeled-slider")
                    .value(50.0)
                    .min(0.0)
                    .max(100.0)
                    .label("Volume")
                    .show_value(true),
            )
        }
    }

    let _window = cx.add_window(|_window, _cx| LabeledSliderView);
}

#[gpui::test]
async fn test_slider_with_step(cx: &mut TestAppContext) {
    struct SteppedSliderView;

    impl Render for SteppedSliderView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(
                Slider::new("stepped-slider")
                    .value(50.0)
                    .min(0.0)
                    .max(100.0)
                    .step(10.0), // Steps of 10
            )
        }
    }

    let _window = cx.add_window(|_window, _cx| SteppedSliderView);
}

#[gpui::test]
async fn test_slider_negative_range(cx: &mut TestAppContext) {
    struct NegativeRangeView;

    impl Render for NegativeRangeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(
                Slider::new("negative-slider")
                    .value(0.0)
                    .min(-60.0)
                    .max(12.0)
                    .label("Gain (dB)"),
            )
        }
    }

    let _window = cx.add_window(|_window, _cx| NegativeRangeView);
}

#[gpui::test]
async fn test_slider_zero_to_one_range(cx: &mut TestAppContext) {
    struct ZeroOneRangeView;

    impl Render for ZeroOneRangeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(Slider::new("zero-one-slider").value(0.5).min(0.0).max(1.0))
        }
    }

    let _window = cx.add_window(|_window, _cx| ZeroOneRangeView);
}
