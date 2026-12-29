//! Multi-window state isolation tests for `gpui-audio-kit` interactive controls
//! migrated to `window.use_keyed_state`.

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, Render, TestAppContext, VisualTestContext, Window, div,
    point, px,
};
use gpui_audio_kit::audio::potentiometer::Potentiometer;
use gpui_audio_kit::audio::vertical_slider::VerticalSlider;
use gpui_audio_kit::audio::volume_knob::VolumeKnob;
use gpui_design::DesignSystemState;
use gpui_ui_kit::accessibility::AccessibilityTree;
use gpui_ui_kit::i18n::I18nState;
use gpui_ui_kit::theme::{ThemeState, ThemeVariant};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

#[allow(
    clippy::struct_field_names,
    reason = "test counters clearly identify each control"
)]
struct SharedAudioControlsView {
    pot_changes: Rc<Cell<usize>>,
    slider_changes: Rc<Cell<usize>>,
    knob_changes: Rc<Cell<usize>>,
}

impl Render for SharedAudioControlsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let pot_changes = self.pot_changes.clone();
        let slider_changes = self.slider_changes.clone();
        let knob_changes = self.knob_changes.clone();

        div()
            .id("audio-isolation-root")
            .w(px(400.0))
            .h(px(400.0))
            .flex()
            .flex_row()
            .gap_4()
            .child(
                Potentiometer::new("shared-pot")
                    .value(50.0)
                    .min(0.0)
                    .max(100.0)
                    .label("Gain")
                    .on_change(move |_, _, _| {
                        pot_changes.set(pot_changes.get() + 1);
                    }),
            )
            .child(
                VerticalSlider::new("shared-fader")
                    .value(50.0)
                    .min(0.0)
                    .max(100.0)
                    .label("Level")
                    .on_change(move |_, _, _| {
                        slider_changes.set(slider_changes.get() + 1);
                    }),
            )
            .child(
                VolumeKnob::new()
                    .id("shared-knob")
                    .value(0.5)
                    .label("Out")
                    .on_change(move |_, _, _| {
                        knob_changes.set(knob_changes.get() + 1);
                    }),
            )
    }
}

#[gpui::test]
async fn audio_kit_controls_isolate_state_across_two_windows(cx: &mut TestAppContext) {
    let pot_a = Rc::new(Cell::new(0usize));
    let pot_b = Rc::new(Cell::new(0usize));
    let slider_a = Rc::new(Cell::new(0usize));
    let slider_b = Rc::new(Cell::new(0usize));
    let knob_a = Rc::new(Cell::new(0usize));
    let knob_b = Rc::new(Cell::new(0usize));

    let win_a = cx.add_window({
        let pot_a = pot_a.clone();
        let slider_a = slider_a.clone();
        let knob_a = knob_a.clone();
        move |_, cx| {
            cx.set_global(ThemeState::with_variant(ThemeVariant::Dark));
            cx.set_global(DesignSystemState::new());
            cx.set_global(I18nState::new());
            cx.set_global(AccessibilityTree::new());
            SharedAudioControlsView {
                pot_changes: pot_a,
                slider_changes: slider_a,
                knob_changes: knob_a,
            }
        }
    });

    let win_b = cx.add_window({
        let pot_b = pot_b.clone();
        let slider_b = slider_b.clone();
        let knob_b = knob_b.clone();
        move |_, _cx| SharedAudioControlsView {
            pot_changes: pot_b,
            slider_changes: slider_b,
            knob_changes: knob_b,
        }
    });

    let mut vcx_a = VisualTestContext::from_window(win_a.into(), cx);
    let mut vcx_b = VisualTestContext::from_window(win_b.into(), cx);
    vcx_a.run_until_parked();
    vcx_b.run_until_parked();

    // Drag `shared-pot` in window A only.
    let pot_bounds_a = vcx_a
        .debug_bounds("shared-pot")
        .expect("window A potentiometer bounds");
    vcx_a.simulate_mouse_down(
        pot_bounds_a.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_move(
        point(pot_bounds_a.center().x, pot_bounds_a.center().y - px(25.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_up(
        point(pot_bounds_a.center().x, pot_bounds_a.center().y - px(25.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.run_until_parked();

    assert!(pot_a.get() >= 1);
    assert_eq!(pot_b.get(), 0);
    assert!(vcx_a.update(|window, app| window.is_element_focused(&"shared-pot".into(), app)));
    assert!(!vcx_b.update(|window, app| window.is_element_focused(&"shared-pot".into(), app)));

    // Drag `shared-fader` track in window A only.
    let fader_bounds_a = vcx_a
        .debug_bounds("shared-fader")
        .expect("window A vertical slider bounds");
    let fader_track_pt = point(fader_bounds_a.center().x, fader_bounds_a.bottom() - px(60.0));
    vcx_a.simulate_mouse_down(fader_track_pt, MouseButton::Left, Modifiers::default());
    vcx_a.simulate_mouse_move(
        point(fader_track_pt.x, fader_track_pt.y - px(25.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_up(
        point(fader_track_pt.x, fader_track_pt.y - px(25.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.run_until_parked();

    assert!(slider_a.get() >= 1);
    assert_eq!(slider_b.get(), 0);

    // Drag `shared-knob` in window A only.
    let knob_bounds_a = vcx_a
        .debug_bounds("shared-knob")
        .expect("window A volume knob bounds");
    vcx_a.simulate_mouse_down(
        knob_bounds_a.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_move(
        point(
            knob_bounds_a.center().x,
            knob_bounds_a.center().y - px(20.0),
        ),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_up(
        point(
            knob_bounds_a.center().x,
            knob_bounds_a.center().y - px(20.0),
        ),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.run_until_parked();

    assert!(knob_a.get() >= 1);
    assert_eq!(knob_b.get(), 0);
}

#[test]
fn migrated_audio_kit_modules_have_no_thread_local_state_maps() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel_path in [
        "src/audio/potentiometer.rs",
        "src/audio/vertical_slider.rs",
        "src/audio/volume_knob.rs",
    ] {
        let content = std::fs::read_to_string(manifest_dir.join(rel_path))
            .unwrap_or_else(|e| panic!("failed to read {rel_path}: {e}"));
        assert!(
            !content.contains("thread_local!"),
            "{rel_path} must not contain thread_local! state maps"
        );
        assert!(
            !content.contains("store_drag_state("),
            "{rel_path} must use window.use_keyed_state instead of store_drag_state"
        );
    }
}
