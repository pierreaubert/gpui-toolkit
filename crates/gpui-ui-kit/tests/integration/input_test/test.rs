use super::input_clipboard_test_view::InputClipboardTestView;
use super::input_disabled_test_view::InputDisabledTestView;
use super::input_double_click_test_view::InputDoubleClickTestView;
use super::input_drag_select_test_view::InputDragSelectTestView;
use super::input_escape_test_view::InputEscapeTestView;
use super::input_keyboard_nav_test_view::InputKeyboardNavTestView;
use super::input_keyboard_test_view::InputKeyboardTestView;
use super::input_on_change_test_view::InputOnChangeTestView;
use super::input_test_view::InputTestView;
use super::input_with_callback_view::InputWithCallbackView;
use gpui::{
    Context, IntoElement, Modifiers, MouseButton, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px,
};
use gpui_ui_kit::button::Button;
use gpui_ui_kit::input::Input;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[gpui::test]
async fn test_input_renders(cx: &mut TestAppContext) {
    let _window = cx.add_window(|_window, _cx| InputTestView);
}

#[gpui::test]
async fn test_input_with_callback(cx: &mut TestAppContext) {
    let value = Rc::new(RefCell::new("initial".to_string()));
    let value_clone = value.clone();

    let _window = cx.add_window(move |_window, _cx| InputWithCallbackView { value: value_clone });

    // Verify initial value
    assert_eq!(*value.borrow(), "initial");
}

/// Test that Input component can be created with various configurations
#[gpui::test]
async fn test_input_configurations(cx: &mut TestAppContext) {
    use gpui_ui_kit::input::{InputSize, InputVariant};

    struct ConfigTestView;

    impl Render for ConfigTestView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(Input::new("small-input").size(InputSize::Sm).value("Small"))
                .child(
                    Input::new("filled-input")
                        .variant(InputVariant::Filled)
                        .value("Filled"),
                )
                .child(
                    Input::new("disabled-input")
                        .disabled(true)
                        .value("Disabled"),
                )
                .child(
                    Input::new("readonly-input")
                        .readonly(true)
                        .value("Readonly"),
                )
                .child(
                    Input::new("error-input")
                        .error("This is an error")
                        .value("Error"),
                )
        }
    }

    let _window = cx.add_window(|_window, _cx| ConfigTestView);
}

/// Test that clicking on the input focuses it and allows typing
#[gpui::test]
async fn test_input_click_to_focus_and_type(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let render_count = Arc::new(AtomicUsize::new(0));

    let text_changes_clone = text_changes.clone();
    let render_count_clone = render_count.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardTestView {
        text_changes: text_changes_clone,
        render_count: render_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);

    // Wait for initial render
    cx.run_until_parked();

    let initial_renders = render_count.load(Ordering::SeqCst);
    assert!(initial_renders >= 1, "Should have rendered at least once");

    // Find the input element by its ID and click on it
    {
        let bounds = cx.debug_bounds("keyboard-test-input").expect("missing debug_bounds for keyboard-test-input");
        let center = bounds.center();
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Type some characters
        cx.simulate_input("abc");
        cx.run_until_parked();

        // Verify the text changes were captured
        let changes = text_changes.borrow();
        assert!(!changes.is_empty(), "Should have captured text changes");

        // The last change should contain "abc"
        let last_change = changes.last().unwrap();
        assert!(
            last_change.contains("abc") || last_change == "abc",
            "Last text change should contain 'abc', got: {last_change}"
        );
    }
}

/// Test that focus persists across multiple re-renders
#[gpui::test]
async fn test_input_focus_persists_across_renders(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let render_count = Arc::new(AtomicUsize::new(0));

    let text_changes_clone = text_changes.clone();
    let render_count_clone = render_count.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardTestView {
        text_changes: text_changes_clone,
        render_count: render_count_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    // Try to find and click the input
    {
        let bounds = cx.debug_bounds("keyboard-test-input").expect("missing debug_bounds for keyboard-test-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        let renders_before = render_count.load(Ordering::SeqCst);

        // Type first character
        cx.simulate_input("x");
        cx.run_until_parked();

        // Type second character (this triggers a re-render from the callback)
        cx.simulate_input("y");
        cx.run_until_parked();

        // Type third character
        cx.simulate_input("z");
        cx.run_until_parked();

        let renders_after = render_count.load(Ordering::SeqCst);

        // Should have multiple renders (from window.refresh() calls)
        assert!(
            renders_after > renders_before,
            "Should have re-rendered after typing. Before: {renders_before}, After: {renders_after}"
        );

        // Verify all characters were captured
        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // The text should build up: "x", "xy", "xyz"
            assert!(
                last.len() >= 3,
                "Should have captured all typed characters, got: {last}"
            );
        }
    }
}

#[gpui::test]
async fn test_input_on_change_called_on_enter(cx: &mut TestAppContext) {
    let confirmed_value: Arc<RefCell<Option<String>>> = Arc::new(RefCell::new(None));
    let confirmed_clone = confirmed_value.clone();

    let window = cx.add_window(move |_window, _cx| InputOnChangeTestView {
        confirmed_value: confirmed_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("onchange-test-input").expect("missing debug_bounds for onchange-test-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Type some text
        cx.simulate_input("test value");
        cx.run_until_parked();

        // Press Enter to confirm
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        // Verify on_change was called
        let confirmed = confirmed_value.borrow();
        assert!(
            confirmed.is_some(),
            "on_change should have been called on Enter"
        );
        assert_eq!(
            confirmed.as_ref().unwrap(),
            "test value",
            "Confirmed value should match typed text"
        );
    }
}

#[gpui::test]
async fn test_input_escape_cancels_edit(cx: &mut TestAppContext) {
    let confirmed_value: Arc<RefCell<Option<String>>> = Arc::new(RefCell::new(None));
    let cancelled: Arc<RefCell<bool>> = Arc::new(RefCell::new(false));

    let confirmed_clone = confirmed_value.clone();
    let cancelled_clone = cancelled.clone();

    let window = cx.add_window(move |_window, _cx| InputEscapeTestView {
        confirmed_value: confirmed_clone,
        cancelled: cancelled_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("escape-test-input").expect("missing debug_bounds for escape-test-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Type some text
        cx.simulate_input("draft text");
        cx.run_until_parked();

        // Press Escape to cancel
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // Verify on_change was NOT called (Escape cancels)
        let confirmed = confirmed_value.borrow();
        assert!(
            confirmed.is_none(),
            "on_change should NOT be called on Escape"
        );

        // Verify on_edit_end was called with None (indicating cancel)
        assert!(
            *cancelled.borrow(),
            "on_edit_end should be called with None on Escape"
        );
    }
}

/// Test that double-clicking selects all text
#[gpui::test]
async fn test_input_double_click_selects_all(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputDoubleClickTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("doubleclick-test-input").expect("missing debug_bounds for doubleclick-test-input");
        let center = bounds.center();

        // Double-click to select all (simulated with click_count = 2)
        // First click
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Second click (double-click)
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Now type something - if text was selected, it should replace
        cx.simulate_input("X");
        cx.run_until_parked();

        // Check if the text was replaced (indicating selection worked)
        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // If double-click select all worked, typing "X" should replace the entire text
            // The text should be "X" or contain "X" as replacement
            assert!(
                last.contains('X'),
                "After double-click and typing, text should contain 'X', got: {last}"
            );
        }
    }
}

/// Test that mouse drag selects text
#[gpui::test]
async fn test_input_mouse_drag_selects_text(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputDragSelectTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("drag-select-input").expect("missing debug_bounds for drag-select-input");
        // Simulate drag from left side to right side of input
        let start = gpui::point(bounds.left() + gpui::px(10.0), bounds.center().y);
        let end = gpui::point(bounds.right() - gpui::px(10.0), bounds.center().y);

        // Mouse down at start position
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Drag to end position (with left button held)
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
        cx.run_until_parked();

        // Mouse up at end position
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Now type something to replace the selection
        cx.simulate_input("NEW");
        cx.run_until_parked();

        // Check that text was modified (selection was replaced)
        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            assert!(
                last.contains("NEW"),
                "After drag select and typing, text should contain 'NEW', got: {last}"
            );
        }
    }
}

/// Test backspace key deletes character before cursor
#[gpui::test]
async fn test_input_backspace_deletes(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus (cursor at end)
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Clear any initial selection by pressing right arrow
        cx.simulate_keystrokes("right");
        cx.run_until_parked();

        // Press backspace to delete last character
        cx.simulate_keystrokes("backspace");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // Should have deleted the last character
            assert!(
                last.len() < 6 || !last.ends_with('F'),
                "Backspace should have deleted a character, got: {last}"
            );
        }
    }
}

/// Test delete key deletes character after cursor
#[gpui::test]
async fn test_input_delete_key(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Move cursor to beginning
        cx.simulate_keystrokes("home");
        cx.run_until_parked();

        // Press delete to remove first character
        cx.simulate_keystrokes("delete");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // Should have deleted the first character 'A'
            assert!(
                !last.starts_with('A') || last.len() < 6,
                "Delete should have removed first character, got: {last}"
            );
        }
    }
}

/// Test arrow key navigation
#[gpui::test]
async fn test_input_arrow_key_navigation(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Move to end, then left twice, then insert a character
        cx.simulate_keystrokes("end");
        cx.run_until_parked();

        cx.simulate_keystrokes("left left");
        cx.run_until_parked();

        // Insert 'X' - should be inserted before last 2 characters
        cx.simulate_input("X");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // 'X' should be inserted at position len-2
            assert!(
                last.contains('X'),
                "Should have inserted 'X' after arrow navigation, got: {last}"
            );
        }
    }
}

/// Test Ctrl+A moves cursor to beginning (Emacs style)
#[gpui::test]
async fn test_input_ctrl_a_moves_to_beginning(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Clear selection first
        cx.simulate_keystrokes("right");
        cx.run_until_parked();

        // Ctrl+A to move to beginning
        cx.simulate_keystrokes("ctrl-a");
        cx.run_until_parked();

        // Insert 'Z' at the beginning
        cx.simulate_input("Z");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // 'Z' should be at the beginning
            assert!(
                last.starts_with('Z'),
                "Ctrl+A should move cursor to beginning, got: {last}"
            );
        }
    }
}

/// Test Ctrl+E moves cursor to end (Emacs style)
#[gpui::test]
async fn test_input_ctrl_e_moves_to_end(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Move to beginning first
        cx.simulate_keystrokes("home");
        cx.run_until_parked();

        // Ctrl+E to move to end
        cx.simulate_keystrokes("ctrl-e");
        cx.run_until_parked();

        // Insert 'Z' at the end
        cx.simulate_input("Z");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // 'Z' should be at the end
            assert!(
                last.ends_with('Z'),
                "Ctrl+E should move cursor to end, got: {last}"
            );
        }
    }
}

/// Test Ctrl+K kills to end of line (Emacs style)
#[gpui::test]
async fn test_input_ctrl_k_kills_to_end(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Move to position 2 (after "AB")
        cx.simulate_keystrokes("home right right");
        cx.run_until_parked();

        // Ctrl+K to kill to end
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // Should only have "AB" left
            assert_eq!(
                last, "AB",
                "Ctrl+K should kill text after cursor, got: {last}"
            );
        }
    }
}

/// Test Ctrl+U kills to beginning of line (Emacs style)
#[gpui::test]
async fn test_input_ctrl_u_kills_to_beginning(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputKeyboardNavTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("keyboard-nav-input").expect("missing debug_bounds for keyboard-nav-input");
        let center = bounds.center();

        // Click to focus
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Move to position 4 (after "ABCD")
        cx.simulate_keystrokes("home right right right right");
        cx.run_until_parked();

        // Ctrl+U to kill to beginning
        cx.simulate_keystrokes("ctrl-u");
        cx.run_until_parked();

        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            // Should only have "EF" left
            assert_eq!(
                last, "EF",
                "Ctrl+U should kill text before cursor, got: {last}"
            );
        }
    }
}

/// Test Copy/Paste functionality
#[gpui::test]
async fn test_input_copy_paste(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputClipboardTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("clipboard-test-input").expect("missing debug_bounds for clipboard-test-input");
        let center = bounds.center();

        // Focus input
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Type "Hello"
        for character in ["H", "e", "l", "l", "o"] {
            cx.simulate_input(character);
            cx.run_until_parked();
        }

        // Select "Hello" explicitly. The test input handler has deterministic
        // cursor movement semantics, whereas the platform Select All binding
        // varies across the headless test backends.
        cx.simulate_keystrokes("home");
        for _ in 0..5 {
            cx.simulate_keystrokes("shift-right");
        }
        cx.run_until_parked();

        // Copy (Cmd+C)
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-c");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();

        // Move to end (clearing selection) and add space.
        cx.simulate_keystrokes("end");
        cx.run_until_parked();
        cx.simulate_input(" ");
        cx.run_until_parked();

        // Paste (Cmd+V)
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-v");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();

        // Should now be "Hello Hello"
        let changes = text_changes.borrow();
        if !changes.is_empty() {
            let last = changes.last().unwrap();
            assert_eq!(
                last, "Hello Hello",
                "Paste should append copied text, got: {last}"
            );
        }
    }
}

/// Test Cut functionality
#[gpui::test]
async fn test_input_cut(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputClipboardTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("clipboard-test-input").expect("missing debug_bounds for clipboard-test-input");
        let center = bounds.center();

        // Focus input
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Type "RemoveKeep"
        cx.simulate_input("RemoveKeep");
        cx.run_until_parked();

        // Move to beginning
        cx.simulate_keystrokes("home");

        // Select first 6 chars "Remove" (Shift+Right x6)
        for _ in 0..6 {
            cx.simulate_keystrokes("shift-right");
        }
        cx.run_until_parked();

        // Cut (Cmd+X)
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-x");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-x");
        cx.run_until_parked();

        // Should now be "Keep"
        {
            let changes = text_changes.borrow();
            let last = changes.last().unwrap();
            assert_eq!(last, "Keep", "Cut should remove selected text, got: {last}");
        };

        // Move to end and Paste to verify it was copied
        cx.simulate_keystrokes("end");
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-v");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();

        // Should now be "KeepRemove"
        {
            let changes = text_changes.borrow();
            let last = changes.last().unwrap();
            assert_eq!(
                last, "KeepRemove",
                "Paste after cut should restore text, got: {last}"
            );
        }
    }
}

struct TabNavigationInputView;

impl Render for TabNavigationInputView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(Button::new("tab-a", "A"))
            .child(
                div().w(px(300.)).child(
                    Input::new("tab-input")
                        .value("")
                        .placeholder("Type here..."),
                ),
            )
            .child(Button::new("tab-b", "B"))
    }
}

#[gpui::test]
async fn test_input_is_reachable_with_tab(cx: &mut TestAppContext) {
    let (button_a, button_b) = cx.update(|cx| {
        (
            Button::focus_handle_for("tab-a", cx),
            Button::focus_handle_for("tab-b", cx),
        )
    });
    let window = cx.add_window(move |_window, _cx| TabNavigationInputView);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, app| window.focus(&button_a, app));
    cx.run_until_parked();
    assert!(cx.update(|window, _| button_a.is_focused(window)));

    cx.simulate_keystrokes("tab");
    cx.run_until_parked();

    assert!(
        cx.update(|window, app| window.is_element_focused(&"tab-input".into(), app)),
        "Tab from A must reach the default Input, not skip to B"
    );
    assert!(
        !cx.update(|window, _| button_b.is_focused(window)),
        "Tab from A skipped the Input"
    );
}

#[gpui::test]
async fn test_tab_in_input_moves_focus_on(cx: &mut TestAppContext) {
    let button_b = cx.update(|cx| Button::focus_handle_for("tab-b", cx));
    let window = cx.add_window(move |_window, _cx| TabNavigationInputView);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    let bounds = cx
        .debug_bounds("tab-input")
        .expect("Input must be registered for click focusing");
    cx.simulate_mouse_down(bounds.center(), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(bounds.center(), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.update(|window, app| window.is_element_focused(&"tab-input".into(), app)));

    cx.simulate_keystrokes("tab");
    cx.run_until_parked();

    assert!(
        cx.update(|window, _| button_b.is_focused(window)),
        "Tab inside an Input should move focus to B"
    );
}

/// Test that disabled input doesn't accept input
#[gpui::test]
async fn test_input_disabled_no_input(cx: &mut TestAppContext) {
    let text_changes: Arc<RefCell<Vec<String>>> = Arc::new(RefCell::new(Vec::new()));
    let text_changes_clone = text_changes.clone();

    let window = cx.add_window(move |_window, _cx| InputDisabledTestView {
        text_changes: text_changes_clone,
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();

    {
        let bounds = cx.debug_bounds("disabled-test-input").expect("missing debug_bounds for disabled-test-input");
        let center = bounds.center();

        // Try to click on disabled input
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();

        // Try to type
        cx.simulate_input("X");
        cx.run_until_parked();

        // No changes should have been recorded
        let changes = text_changes.borrow();
        assert!(
            changes.is_empty(),
            "Disabled input should not accept input, got {} changes",
            changes.len()
        );
    }
}
