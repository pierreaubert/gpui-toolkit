//! Multi-window state isolation and window-close cleanup tests for `gpui-ui-kit`
//! widgets migrated to `window.use_keyed_state` and `(Option<WindowId>, ElementId)`
//! drag-state partitioning.

use gpui::prelude::*;
use gpui::{
    Context, ElementId, Modifiers, MouseButton, Pixels, Render, SharedString, TestAppContext,
    VisualTestContext, Window, WindowId, div, point, px,
};
use gpui_design::DesignSystemState;
use gpui_ui_kit::accordion::{Accordion, AccordionItem};
use gpui_ui_kit::accessibility::AccessibilityTree;
use gpui_ui_kit::button::Button;
use gpui_ui_kit::button_set::{ButtonSet, ButtonSetOption};
use gpui_ui_kit::drag_list::{DragItem, DragList};
use gpui_ui_kit::i18n::I18nState;
use gpui_ui_kit::icon_button::IconButton;
use gpui_ui_kit::input::{Input, clear_all_input_states, input_state_count, is_input_editing};
use gpui_ui_kit::interaction::{
    DragState, clear_drag_state, clear_drag_state_for_window, clear_window_drag_states,
    drag_has_moved, drag_has_moved_for_window, get_drag_state, get_drag_state_for_window,
    mark_drag_moved_for_window, store_drag_state, store_drag_state_for_window,
};
use gpui_ui_kit::number_input::{NumberInput, is_number_input_editing};
use gpui_ui_kit::radio_group::{RadioGroup, RadioOption};
use gpui_ui_kit::resizable::{Resizable, ResizableHandle};
use gpui_ui_kit::scroll_area::ScrollArea;
use gpui_ui_kit::select::{Select, SelectOption};
use gpui_ui_kit::slider::Slider;
use gpui_ui_kit::split_pane::SplitPane;
use gpui_ui_kit::swipe_panel::{SwipePanel, SwipePanelState};
use gpui_ui_kit::theme::{ThemeState, ThemeVariant};
use gpui_ui_kit::visually_hidden::VisuallyHidden;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

struct SharedWidgetsWindow {
    input_value: SharedString,
    number_value: f64,
    slider_value: f32,
    resizable_width: Rc<Cell<Option<Pixels>>>,
    slider_changes: Rc<Cell<usize>>,
    input_changes: Rc<Cell<usize>>,
}

impl Render for SharedWidgetsWindow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let input_changes = self.input_changes.clone();
        let slider_changes = self.slider_changes.clone();
        let resizable_width = self.resizable_width.clone();

        div()
            .id("isolation-root")
            .w(px(600.0))
            .h(px(1000.0))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                Input::new("shared-input")
                    .value(self.input_value.clone())
                    .on_text_change(move |_, _, _| {
                        input_changes.set(input_changes.get() + 1);
                    }),
            )
            .child(NumberInput::new("shared-number").value(self.number_value))
            .child(
                Select::new("shared-select")
                    .options(vec![
                        SelectOption::new("a", "Alpha"),
                        SelectOption::new("b", "Beta"),
                    ])
                    .selected("a"),
            )
            .child(
                ScrollArea::new("shared-scroll", div().h(px(120.0)).child("Scrollable"))
                    .max_height(px(40.0)),
            )
            .child(Button::new("shared-button", "Press"))
            .child(ButtonSet::new("shared-button-set").options(vec![
                ButtonSetOption::new("one", "One"),
                ButtonSetOption::new("two", "Two"),
            ]))
            .child(IconButton::new("shared-icon-btn", "+"))
            .child(
                RadioGroup::new("shared-radio")
                    .options(vec![RadioOption::new("r1", "R1")])
                    .selected(Some("r1".into())),
            )
            .child(Accordion::new().item(AccordionItem::new("shared-acc", "Section")))
            .child(DragList::new(
                "shared-drag-list",
                vec![DragItem::new("item-0", div().child("Item 0"))],
            ))
            .child(
                div().w(px(200.0)).h(px(40.0)).child(
                    SplitPane::new("shared-split")
                        .first(div().child("Left"))
                        .second(div().child("Right")),
                ),
            )
            .child(
                div()
                    .id("shared-resizable-box")
                    .debug_selector(|| "shared-resizable-box".to_string())
                    .w(px(200.0))
                    .h(px(100.0))
                    .child(
                        Resizable::new("shared-resizable")
                            .handle(ResizableHandle::Corner)
                            .width(px(200.0))
                            .height(px(100.0))
                            .on_resize(move |w, _h, _, _| {
                                resizable_width.set(w);
                            })
                            .child(div().child("Resizable")),
                    ),
            )
            .child(
                Slider::new("shared-slider")
                    .value(self.slider_value)
                    .min(0.0)
                    .max(100.0)
                    .width(200.0)
                    .on_change(move |_, _, _| {
                        slider_changes.set(slider_changes.get() + 1);
                    }),
            )
            .child(
                SwipePanel::new("shared-swipe")
                    .state(SwipePanelState::Collapsed)
                    .content(div().child("Drawer")),
            )
            .child(
                VisuallyHidden::new("shared-hidden")
                    .focusable(true)
                    .child("Skip"),
            )
    }
}

#[test]
fn interaction_drag_state_is_partitioned_by_window_id() {
    let id = ElementId::Name("shared-drag".into());
    let win_a = WindowId::from(11);
    let win_b = WindowId::from(22);

    store_drag_state(id.clone(), 1.0, 0.1);
    store_drag_state_for_window(win_a, id.clone(), 10.0, 0.5);
    store_drag_state_for_window(win_b, id.clone(), 20.0, 0.9);
    mark_drag_moved_for_window(win_a, &id);

    assert_eq!(
        get_drag_state(&id),
        Some(DragState {
            start_pos: 1.0,
            start_value: 0.1
        })
    );
    assert_eq!(
        get_drag_state_for_window(win_a, &id),
        Some(DragState {
            start_pos: 10.0,
            start_value: 0.5
        })
    );
    assert_eq!(
        get_drag_state_for_window(win_b, &id),
        Some(DragState {
            start_pos: 20.0,
            start_value: 0.9
        })
    );
    assert!(!drag_has_moved(&id));
    assert!(drag_has_moved_for_window(win_a, &id));
    assert!(!drag_has_moved_for_window(win_b, &id));

    clear_window_drag_states(win_a);
    assert_eq!(get_drag_state_for_window(win_a, &id), None);
    assert!(!drag_has_moved_for_window(win_a, &id));
    assert!(get_drag_state(&id).is_some());
    assert!(get_drag_state_for_window(win_b, &id).is_some());

    clear_drag_state(id.clone());
    clear_drag_state_for_window(win_b, id.clone());
    assert_eq!(get_drag_state(&id), None);
    assert_eq!(get_drag_state_for_window(win_b, &id), None);
}

#[gpui::test]
async fn ui_kit_widgets_isolate_state_across_two_windows(cx: &mut TestAppContext) {
    clear_all_input_states();

    let res_a = Rc::new(Cell::new(None));
    let res_b = Rc::new(Cell::new(None));
    let slider_a = Rc::new(Cell::new(0usize));
    let slider_b = Rc::new(Cell::new(0usize));
    let input_a = Rc::new(Cell::new(0usize));
    let input_b = Rc::new(Cell::new(0usize));

    let win_a = cx.add_window({
        let res_a = res_a.clone();
        let slider_a = slider_a.clone();
        let input_a = input_a.clone();
        move |_, cx| {
            cx.set_global(ThemeState::with_variant(ThemeVariant::Dark));
            cx.set_global(DesignSystemState::new());
            cx.set_global(I18nState::new());
            cx.set_global(AccessibilityTree::new());
            SharedWidgetsWindow {
                input_value: "alpha".into(),
                number_value: 10.0,
                slider_value: 25.0,
                resizable_width: res_a,
                slider_changes: slider_a,
                input_changes: input_a,
            }
        }
    });

    let win_b = cx.add_window({
        let res_b = res_b.clone();
        let slider_b = slider_b.clone();
        let input_b = input_b.clone();
        move |_, _cx| SharedWidgetsWindow {
            input_value: "beta".into(),
            number_value: 20.0,
            slider_value: 75.0,
            resizable_width: res_b,
            slider_changes: slider_b,
            input_changes: input_b,
        }
    });

    let mut vcx_a = VisualTestContext::from_window(win_a.into(), cx);
    let mut vcx_b = VisualTestContext::from_window(win_b.into(), cx);
    vcx_a.run_until_parked();
    vcx_b.run_until_parked();

    // Both windows registered live active inputs cleanly.
    assert_eq!(input_state_count(), (2, 2, 2));
    assert!(!is_input_editing());
    assert!(!is_number_input_editing());

    // Click and type in window A's `shared-input`.
    let input_bounds_a = vcx_a
        .debug_bounds("shared-input")
        .expect("window A input bounds");
    vcx_a.simulate_mouse_down(
        input_bounds_a.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_up(
        input_bounds_a.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_keystrokes("x");
    vcx_a.run_until_parked();

    assert!(input_a.get() >= 1);
    assert_eq!(input_b.get(), 0);
    assert!(vcx_a.update(|window, app| window.is_element_focused(&"shared-input".into(), app)));
    assert!(!vcx_b.update(|window, app| window.is_element_focused(&"shared-input".into(), app)));

    // Drag window A's `shared-slider`.
    let slider_bounds_a = vcx_a
        .debug_bounds("shared-slider")
        .expect("window A slider bounds");
    vcx_a.simulate_mouse_down(
        slider_bounds_a.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_move(
        point(slider_bounds_a.center().x + px(30.0), slider_bounds_a.center().y),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_up(
        point(slider_bounds_a.center().x + px(30.0), slider_bounds_a.center().y),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.run_until_parked();

    assert!(slider_a.get() >= 1);
    assert_eq!(slider_b.get(), 0);

    // Resize window A's `shared-resizable`.
    let grip_bounds_a = vcx_a
        .debug_bounds("shared-resizable-box")
        .expect("window A resizable bounds");
    let grip_pt = point(grip_bounds_a.right() - px(4.0), grip_bounds_a.bottom() - px(4.0));
    vcx_a.simulate_mouse_down(grip_pt, MouseButton::Left, Modifiers::default());
    vcx_a.simulate_mouse_move(
        point(grip_pt.x - px(40.0), grip_pt.y - px(20.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.simulate_mouse_up(
        point(grip_pt.x - px(40.0), grip_pt.y - px(20.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx_a.run_until_parked();

    assert!(res_a.get().is_some());
    assert_eq!(res_b.get(), None);

    // Closing window A removes its active-input entry while preserving window B's.
    vcx_a.update(|window, _app| window.remove_window());
    vcx_a.run_until_parked();
    vcx_b.run_until_parked();
    assert_eq!(input_state_count(), (1, 1, 1));

    clear_all_input_states();
}

#[test]
fn migrated_ui_kit_modules_have_no_element_id_thread_local_maps() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let modules = [
        "src/input.rs",
        "src/number_input.rs",
        "src/select.rs",
        "src/scroll_area.rs",
        "src/button_set.rs",
        "src/icon_button.rs",
        "src/radio_group.rs",
        "src/accordion.rs",
        "src/drag_list.rs",
        "src/split_pane.rs",
        "src/resizable.rs",
        "src/swipe_panel.rs",
        "src/visually_hidden.rs",
    ];
    for rel_path in modules {
        let content = std::fs::read_to_string(manifest_dir.join(rel_path))
            .unwrap_or_else(|e| panic!("failed to read {rel_path}: {e}"));
        assert!(
            !content.contains("FxHashMap<ElementId"),
            "{rel_path} still contains a bare ElementId-keyed FxHashMap"
        );
        assert!(
            !content.contains("BoundedSelectCache<ElementId"),
            "{rel_path} still contains a bare ElementId-keyed BoundedSelectCache"
        );
        assert!(
            !content.contains("FxHashMap<String, FocusHandle"),
            "{rel_path} still contains a bare String-keyed focus map"
        );
    }

    let button_src = std::fs::read_to_string(manifest_dir.join("src/button.rs"))
        .expect("failed to read src/button.rs");
    assert!(
        button_src.contains("FxHashMap<(WindowId, ElementId), ScrollAnchor>"),
        "src/button.rs scroll anchors must be partitioned by (WindowId, ElementId)"
    );
    assert!(
        button_src.contains("window.use_keyed_state"),
        "src/button.rs RenderOnce must use window.use_keyed_state"
    );
}
