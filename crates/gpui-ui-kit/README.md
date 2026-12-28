# gpui-ui-kit

A reusable UI component library for [GPUI](https://github.com/zed-industries/zed) applications.

Provides composable, styled UI components with consistent theming for building desktop applications with the GPUI framework.

## Showcase

First app built with gpui-ui-kit is [SotF](https://github.com/pierreaubert/sotf).

![SotF](./docs/images/sotf-v0.5.3.png)

## Installation

Add to your `Cargo.toml`:

```toml
[dependencies]
gpui-ui-kit = { git = "https://github.com/pierreaubert/gpui-toolkit", version = "0.12.0" }
gpui = { package = "sotf-gpui-toolkit-gpui", git = "https://github.com/pierreaubert/sotf-3rdparties", rev = "e2bd32ed1594103ad31a77b79ae078ff0cf8f395", version = "0.2.3", default-features = false }
```

## Components

### Core Components

| Component | Description |
|-----------|-------------|
| `Button` | Styled button with variants (Primary, Secondary, Destructive, Ghost, Outline) |
| `IconButton` | Icon-only button with hover states |
| `Card` | Container with optional header, content, and footer sections |
| `Dialog` | Modal dialog with backdrop, title, and customizable size |
| `Menu` / `MenuBar` | Navigation menus and menu bars |
| `ContextMenu` | Right-click context menu with positioned backdrop and click-outside dismiss |
| `Popover` | Floating panel with 8 placement options, backdrop dismiss, and theme factory |
| `ConfirmDialog` | Confirmation prompt with Default/Destructive/Warning variants |
| `Lightbox` | Display-only image overlay with caption and backdrop dismiss |
| `HoverCard` | Text-only card shown next to a hovered target |
| `Layer` | Minimal overlay container without stacking management |
| `Tabs` | Tabbed navigation with Underline, Enclosed, and Pills variants |
| `TopNav` | Top navigation bar with brand slot, items, and trailing actions |
| `MobileNav` | Mobile bottom tab bar with parent-owned selection |
| `Pagination` | Page-button control with ellipsis gaps and keyboard stepping |
| `Toast` / `ToastContainer` | Notification toasts with positioning |

### Form Components

| Component | Description |
|-----------|-------------|
| `Input` | Text input with label, placeholder, validation, mouse drag selection, clipboard (Cmd+C/V/X), and Emacs keybindings |
| `NumberInput` | Numeric input with +/- buttons, min/max bounds, step size, scroll wheel support, and keyboard navigation |
| `Checkbox` | Checkbox with label and indeterminate state |
| `RadioGroup` | Single-select radio group with keyboard navigation and disabled options |
| `Toggle` | Toggle switch |
| `Select` | Dropdown select with options |
| `ButtonSet` | Grouped button options for single selection |
| `ColorPicker` | Color picker with palette and custom color input |
| `Slider` | Horizontal slider with value display |
| `DateRangeInput` | Date range field showing start/end bounds without range selection |
| `TimeInput` | Clock-time field showing an optional `HH:MM` value without time selection |
| `DateTimeInput` | Date-time field showing optional date and time parts without selection |
| `FileInput` | File picker trigger row with chosen file name and browse activation |
| `Tokenizer` | Multi-value token editor with removable chips |
| `Field` | Shared label, control slot, and help or error text |
| `FieldStatus` | Validation message with severity styling |
| `Calendar` | Month-grid date picker with min/max bounds and keyboard selection |
| `Wizard` | Multi-step wizard with navigation and step validation |

### Data Display

| Component | Description |
|-----------|-------------|
| `Badge` / `BadgeDot` | Status badges with variants |
| `Progress` / `CircularProgress` | Progress bars and circular indicators |
| `Spinner` / `LoadingDots` | Loading indicators |
| `ThinkingOrb` | Dotted 3D "thinking orb" status animations (9 states, GPU-rendered via vello, requires the `vello` feature) |
| `Avatar` / `AvatarGroup` | User avatars with status indicators |
| `ImageView` | Load and display images with fit modes, rounded corners, and a fallback |
| `Table` | Data table with sorting, selection, and pagination |
| `QrCode` | QR code display with custom size, foreground, and background colors |
| `KeyboardShortcutLabel` | Renders keyboard shortcuts as styled key caps (e.g., `⌘+K`) |
| `EmptyState` | Placeholder for empty lists/containers with icon, title, description, and action |
| `Chat` | Conversation transcript with role-based message bubbles |
| `Markdown` | Small Markdown renderer for headings, code, lists, and quotes |
| `Blockquote` | Styled quotation with an optional citation |
| `Carousel` | Slide rotation with previous, next, and dot navigation |
| `SelectableCard` | Card with selected state and click activation |
| `Citation` | Standalone source reference with attribution |
| `Timestamp` | Muted inline time label |
| `MetadataList` | Label/value detail rows with dividers |
| `List` | Static selectable rows with descriptions and keyboard navigation |
| `Text` / `Heading` / `Code` / `Link` | Typography components |

### Images

```rust
use gpui::px;
use gpui_ui_kit::{ImageFit, ImageView};

let image = ImageView::new("cover")
    .path("images/cover.png")
    .alt("Album cover")
    .width(px(240.0))
    .height(px(160.0))
    .fit(ImageFit::Contain);
```

`src` accepts a file path or URL; `path` also accepts native `PathBuf` values.
For embedded assets, encoded bytes or predecoded images, use `source` with a
GPUI `ImageSource` (for example, `Arc<gpui::Image>`). GPUI loads and decodes
the image asynchronously and shows the placeholder if loading fails. URL
loading depends on the application's GPUI HTTP client; relative file paths
are resolved from the process working directory.

### Large Data Surfaces

`DataVirtualWindow` provides renderer-free virtualization math for large tables
and trees. Use `DataVirtualWindow::from_viewport(...)` to compute the visible
item window from scroll geometry, then pass it to `Table::virtual_window(...)`
or `TreeView::virtual_window(...)`. The window clamps invalid ranges, preserves
original row/node ordering, and leaves keyboard navigation based on the complete
visible data set. `Table::virtual_viewport(...)` and
`TreeView::virtual_viewport(...)` also preserve scroll extent with fixed-height
before/after spacers; use `virtual_window_with_row_height(...)` when supplying a
manual window that should keep the same scroll geometry.

### Retained 2D Surface

`GameSurface` paints a validated, ordered Scene2D display list directly with
GPUI-native quads, paths, and shaped text. Stable node and hit IDs, a shared
contain-fit transform, regular-grid picking, focused keyboard input, ordered
pointer trajectories, semantic labels, and transform/opacity transitions make
it useful for boards and custom diagrams. Keep game rules in the application
and retain a `Scene2DState` when the scene changes over time.

```rust
use gpui_ui_kit::scene2d::{GameSurface, Scene2DScene, Scene2DState, SceneRect};

let scene = Scene2DScene::new(SceneRect::new(0.0, 0.0, 320.0, 240.0));
let state = Scene2DState::new(scene)?;
let surface = GameSurface::from_state("board", state.clone())
    .aria_label("Game board")
    .on_input(|event, _window, _cx| {
        // Route normalized pointer, key, and lifecycle events to application state.
        let _ = event;
    });
```

Use `state.replace_scene(...)` to publish a validated target, then notify the
owning GPUI view. `Scene2DViewTransform` exposes the same forward and inverse
coordinate mapping used by native painting. Run `cargo run -p gpui-ui-kit
--example scene2d_debug` for an interactive drawing example.

### Visual Regression

`gpui_ui_kit::ui_kit_visual_regression_manifest()` exposes the release screenshot
inventory for the UI kit. It expands core, form, overlay, data-display,
navigation, mobile, workflow, and feedback stories across desktop, narrow-panel,
and mobile-preview viewports plus light, dark, and high-contrast schemes.
Each capture has stable baseline, actual, and diff artifact paths under
`artifacts/gpui-ui-kit/visual/` for component-lab or CI screenshot runners.

### Feedback

| Component | Description |
|-----------|-------------|
| `Alert` / `InlineAlert` | Contextual feedback messages (Info, Success, Warning, Error) |
| `SearchBar` | Search input with icon, clear button, and size variants |
| `Tooltip` | Hover tooltips with placement options |
| `Skeleton` | Loading placeholder with text, rectangle, and circle shapes |

### Layout

| Component | Description |
|-----------|-------------|
| `VStack` / `HStack` | Vertical and horizontal stack layouts |
| `Spacer` | Flexible spacer element |
| `Divider` | Horizontal/vertical dividers with optional interactivity |
| `Grid` | Fixed-column grid layout with design-system gaps |
| `Center` | Single-child centering container with optional max width |
| `AspectRatio` | Fixed aspect-ratio box with common ratio presets |
| `Resizable` | User-resizable panel with edge/corner drag handles |
| `VisuallyHidden` | Screen-reader-only content with skip-link focus reveal |
| `PaneDivider` | Resizable pane divider for split views |
| `Sidebar` | Collapsible side panel with left/right positioning, header, footer, and scrollable content |
| `AppShell` | Application frame with header, sidebar, content, and footer slots |
| `StatusBar` | Horizontal bar with left/center/right sections for top or bottom of window |
| `Accordion` | Collapsible content panels |
| `Breadcrumbs` | Navigation breadcrumbs |

### Audio Controls

Audio-specific controls and visualizations live in the sibling
`gpui-audio-kit` crate. Import `Potentiometer`, `VerticalSlider`,
`VolumeKnob`, `AudioDesignTokens`, meters, spectrum elements, and audio scale
helpers from `gpui_audio_kit`.

### Accessibility

All components support ARIA roles and labels via the `accessibility` module. Since GPUI has no native accessibility support, this stores semantic metadata in a runtime `AccessibilityTree` for tests, dev tools, and future screen reader bridges.

```rust
use gpui_ui_kit::{Button, AriaRole};

// Icon-only button with accessible name
Button::new("save-btn", "💾")
    .aria_label("Save document")

// Override default role
Button::new("link-btn", "Visit website")
    .aria_role(AriaRole::Link)

// All components auto-register with sensible defaults:
// Button -> AriaRole::Button
// Checkbox -> AriaRole::Checkbox
// RadioGroup -> AriaRole::Radiogroup (options -> AriaRole::Radio)
// Toggle -> AriaRole::Switch
// Slider -> AriaRole::Slider (with value_range)
// Select -> AriaRole::Combobox
// Dialog -> AriaRole::Dialog
// Toast -> AriaRole::Status (or Alert for errors)
```

`gpui_ui_kit::accessibility_readiness_report()` exposes a stable release-QA
report for native accessibility bridge planning. It records implemented
metadata/snapshot rows, tested accessible-name audit helpers, a tested
host/native adapter payload contract, and the remaining cross-platform
screen-reader QA gate.

```rust
use gpui_ui_kit::accessibility_readiness_report;

let report = accessibility_readiness_report();
assert!(!report.all_release_ready());
assert!(
    report
        .blocking_entries()
        .any(|entry| entry.id == "cross-platform-screen-reader-qa")
);
```

Host adapters consume `AccessibilityTree::to_bridge_snapshot()` through
`AccessibilityBridgeSnapshot::to_native_adapter_payload(adapter_id, target)`.
The payload validates non-empty adapter ids and release-blocking missing
accessible names, then exports deterministic roles, labels, descriptions,
states, values, focusability, visibility, and action hints.

### Security Surface

`gpui_ui_kit::security_surface_report()` exposes a stable release-QA report for
security-relevant dependencies and background tasks:

- QR components use the `qrcode` crate in-process and do not perform camera,
  file-system, network, or clipboard I/O.
- The `qr_debug` example demonstrates in-process QR rendering only. Camera
  scanning and operating-system permission handling remain host-app concerns,
  keeping native capture backends out of the UI kit's dependency graph.
- `AnimatedQrCode` and `SwipePanel` use weak-entity scoped timer loops
  (`smol::Timer` natively, `BackgroundExecutor::timer` on wasm) for
  repaint/spring animation. The tasks exit when their entity is gone, and
  the swipe-panel task also stops when animation completes.

The report includes `schema_version`, `report_type`, stable entry ids,
Markdown output, and blocking-entry helpers for release tooling.

## Usage Examples

### Button

```rust
use gpui_ui_kit::{Button, ButtonVariant, ButtonSize};

// Basic button
Button::new("btn-save", "Save")

// Primary button with click handler
Button::new("btn-submit", "Submit")
    .variant(ButtonVariant::Primary)
    .on_click(|window, cx| {
        println!("Button clicked!");
    })

// Destructive button
Button::new("btn-delete", "Delete")
    .variant(ButtonVariant::Destructive)
    .size(ButtonSize::Sm)

// Ghost button with icon
Button::new("btn-menu", "Menu")
    .variant(ButtonVariant::Ghost)
    .icon_left("☰")

// Full width disabled button
Button::new("btn-loading", "Loading...")
    .full_width(true)
    .disabled(true)
```

### Card

```rust
use gpui_ui_kit::Card;
use gpui::div;

Card::new()
    .header(div().child("Card Title"))
    .content(div().child("Card content goes here"))
    .footer(
        div().flex().gap_2()
            .child(Button::new("cancel", "Cancel").variant(ButtonVariant::Ghost))
            .child(Button::new("save", "Save"))
    )
```

### Input

```rust
use gpui_ui_kit::{Input, InputSize, InputVariant};

// Basic input with label
Input::new("email")
    .label("Email")
    .placeholder("Enter your email")

// Input with error
Input::new("username")
    .label("Username")
    .value("invalid!")
    .error("Username contains invalid characters")

// Filled variant with icon
Input::new("search")
    .variant(InputVariant::Filled)
    .placeholder("Search...")
    .icon_left("🔍")

// Input with change callback
Input::new("name")
    .label("Name")
    .on_change(|value, window, cx| {
        println!("Input changed: {}", value);
    })
```

**Input Features:**
- **Mouse drag selection**: Click and drag to select text ranges
- **Double-click**: Select all text
- **Clipboard**: Cmd+C (copy), Cmd+V (paste), Cmd+X (cut), Cmd+A (select all)
- **Emacs keybindings**: Ctrl+A (beginning), Ctrl+E (end), Ctrl+K (kill to end), Ctrl+U (kill to beginning)
- **Navigation**: Arrow keys, Home/End, Backspace/Delete

### NumberInput

```rust
use gpui_ui_kit::{NumberInput, NumberInputSize};

// Basic number input
NumberInput::new("quantity")
    .label("Quantity")
    .value(10.0)
    .min(0.0)
    .max(100.0)
    .step(1.0)

// Number input with decimals and units
NumberInput::new("frequency")
    .label("Frequency")
    .value(1000.0)
    .min(20.0)
    .max(20000.0)
    .step(10.0)
    .decimals(1)
    .unit("Hz")
    .width(120.0)
    .on_change(|value, window, cx| {
        println!("Frequency: {} Hz", value);
    })

// Compact size for dense layouts
NumberInput::new("gain")
    .value(0.0)
    .min(-12.0)
    .max(12.0)
    .step(0.5)
    .decimals(1)
    .unit("dB")
    .size(NumberInputSize::Sm)
```

**NumberInput Features:**
- **+/- buttons**: Click to increment/decrement by step size
- **Click to edit**: Click the value to enter edit mode
- **Double-click**: Select all text in edit mode
- **Scroll wheel**: Scroll up/down to adjust value
- **Arrow keys**: Up/Down to adjust value when focused
- **Bounds enforcement**: Values clamped to min/max range

### Tabs

```rust
use gpui_ui_kit::{Tabs, TabItem, TabVariant};

Tabs::new()
    .tabs(vec![
        TabItem::new("general", "General").icon("⚙"),
        TabItem::new("audio", "Audio").icon("🔊"),
        TabItem::new("video", "Video").icon("🎬").badge("New"),
    ])
    .selected_index(0)
    .variant(TabVariant::Underline)
    .on_change(|index, window, cx| {
        println!("Selected tab: {}", index);
    })
```

### Dialog

```rust
use gpui_ui_kit::{Dialog, DialogSize};
use gpui::div;

Dialog::new("confirm-dialog")
    .title("Confirm Action")
    .size(DialogSize::Md)
    .content(div().child("Are you sure you want to proceed?"))
    .footer(
        div().flex().gap_2().justify_end()
            .child(Button::new("cancel", "Cancel").variant(ButtonVariant::Ghost))
            .child(Button::new("confirm", "Confirm"))
    )
    .on_close(|window, cx| {
        // Handle dialog close
    })
```

### ContextMenu

```rust
use gpui_ui_kit::{ContextMenu, MenuItem};

ContextMenu::new("file-context-menu", vec![
    MenuItem::new("cut", "Cut").with_shortcut("⌘X"),
    MenuItem::new("copy", "Copy").with_shortcut("⌘C"),
    MenuItem::separator(),
    MenuItem::new("paste", "Paste").with_shortcut("⌘V"),
    MenuItem::new("delete", "Delete").danger(),
])
    .position(mouse_position)
    .on_select(|id, window, cx| {
        println!("Selected: {}", id);
    })
    .on_close(|window, cx| {
        // Dismiss context menu
    })
```

### Popover

```rust
use gpui_ui_kit::{Popover, PopoverPlacement};

Popover::new("device-picker")
    .placement(PopoverPlacement::BottomStart)
    .width(px(240.0))
    .content(div().child("Popover content"))
    .on_close(|window, cx| {
        // Dismiss popover
    })
```

### Lightbox

```rust
use gpui_ui_kit::Lightbox;

Lightbox::new("artwork", "assets/painting.png")
    .caption("Gallery preview")
    .open(true)
```

### HoverCard

```rust
use gpui_ui_kit::{HoverCard, HoverCardPlacement};

HoverCard::new("user-ada", "Ada Lovelace")
    .description("First programmer, Analytical Engine.")
    .placement(HoverCardPlacement::Right)
    .open(true)
```

### Layer

```rust
use gpui_ui_kit::Layer;

Layer::new("session-expired")
    .open(true)
    .child(div().child("Session expired."))
```

### ConfirmDialog

```rust
use gpui_ui_kit::{ConfirmDialog, ConfirmDialogVariant};

ConfirmDialog::new("delete-confirm")
    .title("Delete Album")
    .message("Are you sure? This cannot be undone.")
    .variant(ConfirmDialogVariant::Destructive)
    .confirm_label("Delete")
    .on_confirm(|window, cx| { /* delete */ })
    .on_cancel(|window, cx| { /* dismiss */ })
```

### Sidebar

```rust
use gpui_ui_kit::{Sidebar, SidebarSide};

Sidebar::new("nav-sidebar")
    .side(SidebarSide::Left)
    .width(px(260.0))
    .collapsed(false)
    .header(div().child("Navigation"))
    .content(div().child("Sidebar content"))
    .footer(div().child("Footer"))
```

### StatusBar

```rust
use gpui_ui_kit::{StatusBar, StatusBarPosition};

StatusBar::new("footer")
    .position(StatusBarPosition::Bottom)
    .left(div().child("Playing: Track 1"))
    .center(div().child("00:00 / 03:45"))
    .right(div().child("Vol: 80%"))
```

### AppShell

```rust
use gpui_ui_kit::{AppShell, AppShellSidebarSide};

AppShell::new("app")
    .header(div().child("Header"))
    .sidebar(div().child("Sidebar"))
    .sidebar_side(AppShellSidebarSide::Left)
    .content(div().child("Main content"))
    .footer(div().child("Footer"))
```

### TopNav

```rust
use gpui_ui_kit::{TopNav, TopNavItem, TopNavSize};

TopNav::new("main-nav")
    .brand(div().child("Acme"))
    .item(TopNavItem::new("home", "Home").active(true))
    .item(TopNavItem::new("docs", "Docs"))
    .size(TopNavSize::Md)
```

### MobileNav

```rust
use gpui_ui_kit::{MobileNav, MobileNavItem};

MobileNav::new("tabs")
    .item(MobileNavItem::new("home", "Home").icon("H"))
    .item(MobileNavItem::new("search", "Search").icon("S"))
    .selected("home")
    .on_select(|id, _window, _cx| {
        // Store the selected tab id
    })
```

### DateRangeInput

```rust
use gpui_ui_kit::{CalendarDate, DateRangeInput};

DateRangeInput::new("stay")
    .start(CalendarDate { year: 2026, month: 10, day: 1 })
    .end(CalendarDate { year: 2026, month: 10, day: 7 })
    .clearable(true)
    .on_change(|start, end, _window, _cx| {
        // Store the new bounds
    })
```

### TimeInput

```rust
use gpui_ui_kit::{ClockTime, TimeInput};

TimeInput::new("standup")
    .value(ClockTime::new(9, 30).unwrap())
    .clearable(true)
    .on_change(|value, _window, _cx| {
        // Store the new time
    })
```

### DateTimeInput

```rust
use gpui_ui_kit::{CalendarDate, ClockTime, DateTimeInput};

DateTimeInput::new("launch")
    .date(CalendarDate { year: 2026, month: 10, day: 7 })
    .time(ClockTime::new(9, 30).unwrap())
    .on_change(|date, time, _window, _cx| {
        // Store the new parts
    })
```

### FileInput

```rust
use gpui_ui_kit::FileInput;

FileInput::new("avatar-upload")
    .file_name("portrait.png")
    .accept(".png,.jpg")
    .on_browse(|_window, _cx| {
        // Open the native file picker
    })
```

### Tokenizer

```rust
use gpui_ui_kit::Tokenizer;

Tokenizer::new("tags")
    .tokens(["drums", "bass"])
    .on_remove(|index, _window, _cx| {
        // Drop the token at index
    })
```

### Field

```rust
use gpui_ui_kit::{Field, Tokenizer};

Field::new("gain-field")
    .label("Gain")
    .required(true)
    .child(Tokenizer::new("gain-control"))
    .help("Applied before the limiter.")
```

### FieldStatus

```rust
use gpui_ui_kit::{FieldStatus, FieldStatusVariant};

FieldStatus::new("gain-status", "Gain is required.")
    .variant(FieldStatusVariant::Error)
```

### Skeleton

```rust
use gpui_ui_kit::{Skeleton, SkeletonSize, SkeletonVariant};

Skeleton::new("profile-loading")
    .variant(SkeletonVariant::Circular)
    .size(SkeletonSize::Lg)
```

### Chat

```rust
use gpui_ui_kit::{Chat, ChatMessage};

Chat::new("support-thread")
    .message(ChatMessage::system("Ada joined the thread"))
    .message(ChatMessage::user("Ada", "The nightly build failed."))
    .message(ChatMessage::assistant("Queued a retry."))
```

### Markdown

```rust
use gpui_ui_kit::Markdown;

Markdown::new("release-notes", "# Title\n\nShipped today.")
```

### Blockquote

```rust
use gpui_ui_kit::Blockquote;

Blockquote::new("review", "Ship small, ship often.")
    .cite("Release captain")
```

### Carousel

```rust
use gpui_ui_kit::{Carousel, CarouselSlide};

Carousel::new("tour")
    .slide(CarouselSlide::new("Fast", "Starts in milliseconds."))
    .slide(CarouselSlide::new("Portable", "Runs on every target."))
    .index(current)
    .on_change(|next, _window, _cx| {
        // Store `next` as the new index.
    })
```

### SelectableCard

```rust
use gpui_ui_kit::SelectableCard;

SelectableCard::new("plan-pro", "Pro")
    .description("For teams shipping weekly.")
    .selected(current == "pro")
    .on_click(|_window, _cx| {
        // Store the new selection.
    })
```

### Citation

```rust
use gpui_ui_kit::{Citation, CitationVariant};

Citation::new("ref-1", "Move slowly and fix things.")
    .source("Maintenance handbook")
    .variant(CitationVariant::Block)
```

### Timestamp

```rust
use gpui_ui_kit::Timestamp;

Timestamp::new("edited-at", "Edited 2 hours ago")
```

### MetadataList

```rust
use gpui_ui_kit::{MetadataEntry, MetadataList};

MetadataList::new("file-meta")
    .entry(MetadataEntry::new("Author", "Ada"))
    .entry(MetadataEntry::new("License", "MIT"))
```

### Calendar

```rust
use gpui_ui_kit::{Calendar, CalendarDate};

Calendar::new("departure")
    .visible(2026, 10)
    .selected(CalendarDate::new(2026, 10, 7).unwrap())
    .on_select(|date, _window, _cx| {
        // Store `date` as the new selection.
    })
```

### Pagination

```rust
use gpui_ui_kit::Pagination;

Pagination::new("results")
    .page(5)
    .total_pages(12)
    .on_change(|page, _window, _cx| {
        // Fetch and show `page`.
    })
```

### List

```rust
use gpui_ui_kit::{List, ListItem};

List::new(
    "servers",
    vec![
        ListItem::new("a", "Alpha").description("Primary region"),
        ListItem::new("b", "Beta").disabled(true),
    ],
)
.selected("a")
.on_select(|id, _window, _cx| {
    // Show details for `id`.
})
```

### SearchBar

```rust
use gpui_ui_kit::{SearchBar, SearchBarSize};

SearchBar::new("library-search")
    .placeholder("Search albums...")
    .value(current_query)
    .size(SearchBarSize::Md)
    .on_change(|query, window, cx| {
        // Filter results
    })
```

### KeyboardShortcutLabel

```rust
use gpui_ui_kit::{KeyboardShortcutLabel, KeyboardShortcutSize};

KeyboardShortcutLabel::new("⌘+K")
KeyboardShortcutLabel::new("Ctrl+Shift+P").size(KeyboardShortcutSize::Lg)
```

### EmptyState

```rust
use gpui_ui_kit::EmptyState;

EmptyState::new("No albums found")
    .description("Try adjusting your search filters")
    .icon("♪")
    .action(Button::new("clear", "Clear Filters"))
```

### Alert

```rust
use gpui_ui_kit::{Alert, AlertVariant, InlineAlert};

// Full alert with title
Alert::new("error-alert", "Something went wrong. Please try again.")
    .title("Error")
    .variant(AlertVariant::Error)
    .closeable(true)
    .on_close(|window, cx| {
        // Dismiss alert
    })

// Inline alert
InlineAlert::new("Operation completed successfully")
    .variant(AlertVariant::Success)
```

### Stack Layouts

```rust
use gpui_ui_kit::{VStack, HStack, Spacer, Divider, StackSpacing, StackAlign};

// Vertical stack
VStack::new()
    .spacing(StackSpacing::Lg)
    .align(StackAlign::Center)
    .child(Text::new("Title").size(TextSize::Xl))
    .child(Text::new("Subtitle"))
    .child(Spacer::new())
    .child(Button::new("action", "Action"))

// Horizontal stack with divider
HStack::new()
    .spacing(StackSpacing::Md)
    .child(Button::new("a", "Option A"))
    .child(Divider::vertical())
    .child(Button::new("b", "Option B"))
```

### Progress

```rust
use gpui_ui_kit::{Progress, CircularProgress, ProgressVariant, ProgressSize};

// Linear progress bar
Progress::new(75.0)
    .variant(ProgressVariant::Success)
    .size(ProgressSize::Md)
    .show_label(true)

// Circular progress
CircularProgress::new(60.0)
    .size(px(64.0))
    .variant(ProgressVariant::Default)
    .show_label(true)
```

### QR Code

```rust
use gpui_ui_kit::QrCode;

// Basic QR code
QrCode::new("https://example.com")

// Custom size
QrCode::new("https://example.com")
    .size(px(300.0))

// Custom colors
QrCode::new("https://example.com")
    .size(px(200.0))
    .fg(rgba(0x1a1a1aFF))
    .bg(rgba(0xFFFFFFFF))
```

### ThinkingOrb

```rust
use gpui_ui_kit::{OrbState, ThinkingOrb};

// Entity component: create it once in a Context, then render the entity.
let orb = cx.new(|cx| ThinkingOrb::new(OrbState::Working, px(64.0), cx));
// In render: parent.child(orb.clone())

// Builder configuration
cx.new(|cx| {
    ThinkingOrb::new(OrbState::Searching, px(96.0), cx)
        .speed(2.0)              // multiply the preset animation speed
        .count_scale(1.5)        // dot density (radii counter-scale: constant ink)
        .paused(true)            // freeze the clock
        .aria_label("Searching") // override the state's default label
});

// Live updates
orb.update(cx, |orb, cx| orb.set_count_scale(2.0, cx));
orb.update(cx, |orb, cx| orb.set_paused(false, cx));
```

### Checkbox and Toggle

```rust
use gpui_ui_kit::{Checkbox, Toggle, CheckboxSize, ToggleSize};

// Checkbox with label
Checkbox::new("agree")
    .label("I agree to the terms")
    .checked(true)
    .on_change(|checked, window, cx| {
        println!("Checked: {}", checked);
    })

// Toggle switch
Toggle::new("notifications")
    .label("Enable notifications")
    .checked(false)
    .size(ToggleSize::Md)
```

### RadioGroup

```rust
use gpui_ui_kit::{RadioGroup, RadioGroupSize, RadioOption};

RadioGroup::new("shipping")
    .options(vec![
        RadioOption::new("standard", "Standard (5 days)"),
        RadioOption::new("express", "Express (2 days)"),
        RadioOption::new("overnight", "Overnight").disabled(true),
    ])
    .selected(Some("standard"))
    .size(RadioGroupSize::Md)
    .on_change(|value, window, cx| {
        println!("Selected: {}", value);
    })
```

### Select

```rust
use gpui_ui_kit::{Select, SelectOption, SelectSize};

Select::new("theme-select")
    .label("Theme")
    .placeholder("Choose a theme")
    .options(vec![
        SelectOption::new("light", "Light"),
        SelectOption::new("dark", "Dark"),
        SelectOption::new("system", "System").disabled(true),
    ])
    .selected("dark")
    .on_change(|value, window, cx| {
        println!("Selected: {}", value);
    })
```

### Avatar

```rust
use gpui_ui_kit::{Avatar, AvatarGroup, AvatarSize, AvatarStatus};

// Single avatar with status
Avatar::new("user-1")
    .initials("JD")
    .size(AvatarSize::Lg)
    .status(AvatarStatus::Online)

// Avatar group
AvatarGroup::new()
    .avatars(vec![
        Avatar::new("u1").initials("AB"),
        Avatar::new("u2").initials("CD"),
        Avatar::new("u3").initials("EF"),
    ])
    .max_visible(3)
```

### Table

```rust
use gpui_ui_kit::table::{Table, Column, SortDirection, SortState, SelectionMode};

let table = Table::new("my-table", vec![item1, item2])
    .column(Column::new("id", "ID").width(px(50.0)).cell_render(|item, _, _, _| item.id.to_string()))
    .column(Column::new("name", "Name").cell_render(|item, _, _, _| item.name.clone()))
    .sort(SortState { column_id: "name".into(), direction: SortDirection::Ascending })
    .on_sort(|state, window, cx| {
        // Handle sort change
    })
    .selection_mode(SelectionMode::Single)
    .on_selection_change(|indices, window, cx| {
        // Handle selection change
    })
    .show_footer(true);
```

### Tooltip

```rust
use gpui_ui_kit::{Tooltip, TooltipPlacement, WithTooltip};

// Wrap any element with a tooltip
WithTooltip::new(
    Button::new("help", "?").variant(ButtonVariant::Ghost),
    Tooltip::new("Click for help").placement(TooltipPlacement::Bottom)
)
```

### Accordion

```rust
use gpui_ui_kit::{Accordion, AccordionItem, AccordionMode};
use gpui::div;

Accordion::new("faq")
    .mode(AccordionMode::Single)
    .items(vec![
        AccordionItem::new("q1", "What is GPUI?")
            .content(div().child("GPUI is a GPU-accelerated UI framework.")),
        AccordionItem::new("q2", "How do I install it?")
            .content(div().child("Add it to your Cargo.toml dependencies.")),
    ])
```

### ButtonSet

```rust
use gpui_ui_kit::{ButtonSet, ButtonSetOption, ButtonSetSize};

ButtonSet::new("view-mode")
    .options(vec![
        ButtonSetOption::new("list", "List").icon("☰"),
        ButtonSetOption::new("grid", "Grid").icon("⊞"),
        ButtonSetOption::new("compact", "Compact").icon("≡"),
    ])
    .selected("grid")
    .size(ButtonSetSize::Md)
    .on_change(|value, window, cx| {
        println!("View mode: {}", value);
    })
```

### Wizard

```rust
use gpui_ui_kit::{Wizard, WizardStep, WizardStepStatus};
use gpui::div;

Wizard::new("setup-wizard")
    .steps(vec![
        WizardStep::new("welcome", "Welcome")
            .status(WizardStepStatus::Completed)
            .content(div().child("Welcome to the setup wizard!")),
        WizardStep::new("config", "Configuration")
            .status(WizardStepStatus::Current)
            .content(div().child("Configure your settings here.")),
        WizardStep::new("finish", "Finish")
            .status(WizardStepStatus::Pending)
            .content(div().child("Setup complete!")),
    ])
    .current_step(1)
    .on_next(|step, window, cx| {
        println!("Moving to step: {}", step);
    })
    .on_back(|step, window, cx| {
        println!("Going back to step: {}", step);
    })
```

## Theming

Components use a default dark theme. Button theme can be customized:

```rust
use gpui_ui_kit::{Button, ButtonTheme};
use gpui::rgb;

let custom_theme = ButtonTheme {
    accent: rgb(0x6366f1),      // Indigo accent
    accent_hover: rgb(0x818cf8),
    surface: rgb(0x374151),
    surface_hover: rgb(0x4b5563),
    text_primary: rgb(0xffffff),
    text_secondary: rgb(0xd1d5db),
    error: rgb(0xef4444),
    border: rgb(0x6b7280),
};

Button::new("themed", "Themed Button")
    .theme(custom_theme)
```

## Design Patterns

### Builder Pattern

All components use the builder pattern for configuration:

```rust
Component::new(required_args)
    .optional_setting(value)
    .another_setting(value)
    // Either render directly or build for additional handlers
```

### FormField Macro (Procedural)

Use the `FormField` derive macro to generate builder boilerplate for custom form components:

```rust
use gpui_ui_kit::FormField;

#[derive(FormField)]
pub struct MyCustomInput {
    #[field(required)]
    id: ElementId,

    #[field(optional, into)]
    value: Option<SharedString>,

    #[field(optional, into)]
    label: Option<SharedString>,

    disabled: bool,
}

// Generated API:
let input = MyCustomInput::new("my-id")
    .value("Hello")
    .label("Name")
    .disabled(true);
```

**Macro Attributes:**
- `#[field(required)]` - Required in constructor
- `#[field(optional)]` - Optional field, wraps in `Some()`
- `#[field(into)]` - Accepts `impl Into<T>` for the setter
- `#[field(builder = false)]` - Skip builder method
- `#[field(default = "expr")]` - Custom default value
- `#[field(skip)]` - Skip field entirely

### Event Handlers

Components that support interaction accept closures:

```rust
Button::new("btn", "Click")
    .on_click(|window, cx| {
        // Handle click
    })

Checkbox::new("cb")
    .on_change(|checked, window, cx| {
        // Handle change
    })
```

### Using with GPUI Listeners

For components that need `cx.listener()`, use the `build()` method:

```rust
Button::new("btn", "Save")
    .build()
    .on_click(cx.listener(|this, _event, window, cx| {
        this.save(cx);
    }))
```

## Testing

The library includes a comprehensive test suite to prevent regressions:

```bash
# Run all tests
cargo test --lib --tests

# Run specific test suite
cargo test --test i18n_tests      # Translation coverage
cargo test --test component_tests  # Component API tests

# Setup git hooks for automatic testing
./scripts/setup-hooks.sh
```

**Test Coverage**:
- ✅ **Integration Tests** (237 tests): Comprehensive UI component tests including mouse actions, button clicks, keyboard navigation, and visual rendering
- ✅ **Interaction Tests** (37 tests): Verify all stateful components support mouse and keyboard events
- ✅ **Component Tests** (15 tests): Ensure component APIs work correctly and configurations are valid
- ✅ **I18n Tests** (11 tests): Verify all translations exist across 5 languages (English, French, German, Spanish, Japanese)
- ✅ **Library Tests** (10 tests): Verify MiniApp configuration and utilities
- ✅ **310 total tests** covering critical functionality

See [`tests/README.md`](tests/README.md) for the detailed testing guide and quick reference.

## Development

### Running the Showcase

```bash
cargo run -p gpui-showcase --release
# Or run an individual component example, such as:
cargo run -p gpui-ui-kit --example button_debug
```

The showcase demonstrates all components with:
- Interactive examples for each component
- Theme switching (Light/Dark)
- Language switching (5 languages)
- Navigation sidebar

### Before Committing

```bash
# Format code
cargo fmt

# Run tests
cargo test --lib --tests

# Run clippy
cargo clippy --all-targets -- -D warnings
```

Or setup git hooks to run automatically:
```bash
./scripts/setup-hooks.sh
```

## Examples

A showcase is provided that demonstrate the capabilities of the library. Here are few examples:

| Buttons | Fonts |
| :---: | :---: |
| ![Buttons](./docs/images/1.png) | ![Fonts](./docs/images/2.png) |
| Badges | Avatars |
| ![Badges](./docs/images/3.png) | ![Avatars](./docs/images/4.png) |
| Inputs | Progress |
| ![Inputs](./docs/images/5.png) | ![Progress](./docs/images/6.png) |
| Alerts |  |
| ![Alerts](./docs/images/7.png) | ![2](./docs/images/8.png) |
| Tabs | Layouts |
| ![Tabs](./docs/images/9.png) | ![Layouts](./docs/images/10.png) |
| Menus |  |
| ![Menus](./docs/images/11.png) |  |
| Wizard | Workflow |
| ![Wizard](./docs/images/14.png) | ![Workflow](./docs/images/15.png) |


## Adding a New Component

This section is a step-by-step checklist for adding a new component to gpui-ui-kit. Follow every step to ensure consistency with the existing library.

### Checklist

- [ ] **1. Create the component source** (`src/<component>.rs`)
- [ ] **2. Register the module** in `src/lib.rs`
- [ ] **3. Add i18n translation keys** in `src/i18n.rs`
- [ ] **4. Write unit tests** in `tests/components/<component>_test.rs`
- [ ] **5. Write integration tests** in `tests/integration/<component>_test.rs`
- [ ] **6. Add a debug example** in `examples/<component>_debug.rs`
- [ ] **7. Add a showcase section** in `../gpui-showcase/src/showcase/sections/render_<component>.rs`
- [ ] **8. Register in the showcase** in `../gpui-showcase/src/showcase.rs`
- [ ] **9. Update documentation** (this README + component tables)
- [ ] **10. Verify** everything compiles and all tests pass

### Step 1: Create the Component Source

Create `src/<component>.rs`. Follow these conventions:

- Use the **builder pattern** with setter methods returning `Self`
- Use the `FormField` derive macro for form components to reduce boilerplate
- Use `IntoElement` for rendering (implement `RenderOnce` or `Render`)
- Support optional `ComponentTheme` for per-instance theme overrides
- Keep event handler closures as `Option<Box<dyn Fn(...)>>`

```rust
// src/my_widget.rs
use gpui::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MyWidgetVariant {
    #[default]
    Default,
    Primary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MyWidgetSize {
    Sm,
    #[default]
    Md,
    Lg,
}

pub struct MyWidget {
    id: ElementId,
    label: SharedString,
    variant: MyWidgetVariant,
    size: MyWidgetSize,
    disabled: bool,
    on_click: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
}

impl MyWidget {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: MyWidgetVariant::Default,
            size: MyWidgetSize::Md,
            disabled: false,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: MyWidgetVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: MyWidgetSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for MyWidget {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        // ... render using theme colors
        div().id(self.id).child(self.label.clone())
    }
}

impl IntoElement for MyWidget {
    type Element = <Self as RenderOnce>::Element;

    fn into_element(self) -> Self::Element {
        self.into_any_element()
    }
}
```

### Step 2: Register the Module

Add the module and re-exports in `src/lib.rs`:

```rust
// In the appropriate section of src/lib.rs:
pub mod my_widget;

// Re-export commonly used types:
pub use my_widget::{MyWidget, MyWidgetSize, MyWidgetVariant};
```

### Step 3: Add i18n Translation Keys

In `src/i18n.rs`:

1. Add a `TranslationKey` variant for the showcase section title:
   ```rust
   // In the TranslationKey enum, under "Section titles":
   SectionMyWidget,
   ```

2. Add translations in **all 5 language functions** (`add_english`, `add_french`, `add_german`, `add_spanish`, `add_japanese`):
   ```rust
   // In add_english():
   t.insert(TranslationKey::SectionMyWidget, "My Widget");
   // In add_french():
   t.insert(TranslationKey::SectionMyWidget, "Mon Widget");
   // In add_german():
   t.insert(TranslationKey::SectionMyWidget, "Mein Widget");
   // In add_spanish():
   t.insert(TranslationKey::SectionMyWidget, "Mi Widget");
   // In add_japanese():
   t.insert(TranslationKey::SectionMyWidget, "マイウィジェット");
   ```

3. Add any component-specific label keys the same way (e.g., `LabelMyWidgetEnabled`).

### Step 4: Write Unit Tests

Create `tests/components/my_widget_test.rs`:

```rust
//! MyWidget component tests

use gpui_ui_kit::my_widget::{MyWidget, MyWidgetSize, MyWidgetVariant};

#[test]
fn test_my_widget_creation() {
    let widget = MyWidget::new("test", "Label");
    let _ = widget;
}

#[test]
fn test_my_widget_variants() {
    let variants = [MyWidgetVariant::Default, MyWidgetVariant::Primary];
    for variant in &variants {
        let widget = MyWidget::new("test", "Label").variant(*variant);
        let _ = widget;
    }
}

#[test]
fn test_my_widget_sizes() {
    let sizes = [MyWidgetSize::Sm, MyWidgetSize::Md, MyWidgetSize::Lg];
    for size in &sizes {
        let widget = MyWidget::new("test", "Label").size(*size);
        let _ = widget;
    }
}

#[test]
fn test_my_widget_disabled() {
    let widget = MyWidget::new("test", "Label").disabled(true);
    let _ = widget;
}

#[test]
fn test_my_widget_with_click_handler() {
    let widget = MyWidget::new("test", "Label")
        .on_click(|_window, _cx| {});
    let _ = widget;
}

#[test]
fn test_my_widget_full_configuration() {
    let widget = MyWidget::new("test", "Label")
        .variant(MyWidgetVariant::Primary)
        .size(MyWidgetSize::Lg)
        .disabled(false)
        .on_click(|_window, _cx| {});
    let _ = widget;
}
```

Register in `tests/components/mod.rs`:
```rust
mod my_widget_test;
```

### Step 5: Write Integration Tests

Create `tests/integration/my_widget_test.rs`:

```rust
//! Integration tests for MyWidget component

use gpui::{Context, TestAppContext, Window, div, prelude::*};
use gpui_ui_kit::my_widget::{MyWidget, MyWidgetSize, MyWidgetVariant};

struct MyWidgetTestView;

impl Render for MyWidgetTestView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(MyWidget::new("test", "Hello"))
    }
}

#[gpui::test]
async fn test_my_widget_renders(cx: &mut TestAppContext) {
    let _window = cx.add_window(|_window, _cx| MyWidgetTestView);
}

#[gpui::test]
async fn test_my_widget_all_variants(cx: &mut TestAppContext) {
    struct AllVariantsView;

    impl Render for AllVariantsView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(MyWidget::new("a", "Default").variant(MyWidgetVariant::Default))
                .child(MyWidget::new("b", "Primary").variant(MyWidgetVariant::Primary))
        }
    }

    let _window = cx.add_window(|_window, _cx| AllVariantsView);
}

#[gpui::test]
async fn test_my_widget_all_sizes(cx: &mut TestAppContext) {
    struct AllSizesView;

    impl Render for AllSizesView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(MyWidget::new("a", "Sm").size(MyWidgetSize::Sm))
                .child(MyWidget::new("b", "Md").size(MyWidgetSize::Md))
                .child(MyWidget::new("c", "Lg").size(MyWidgetSize::Lg))
        }
    }

    let _window = cx.add_window(|_window, _cx| AllSizesView);
}

#[gpui::test]
async fn test_my_widget_disabled(cx: &mut TestAppContext) {
    struct DisabledView;

    impl Render for DisabledView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(MyWidget::new("test", "Disabled").disabled(true))
        }
    }

    let _window = cx.add_window(|_window, _cx| DisabledView);
}
```

Register in `tests/integration/mod.rs`:
```rust
mod my_widget_test;
```

### Step 6: Add a Debug Example

Create `examples/my_widget_debug.rs` for standalone testing:

```rust
use gpui::*;
use gpui_ui_kit::my_widget::{MyWidget, MyWidgetVariant};
use gpui_ui_kit::theme::ThemeExt;
use gpui_ui_kit::*;

struct MyWidgetDebugView;

impl Render for MyWidgetDebugView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .bg(theme.bg)
            .p_8()
            .flex()
            .flex_col()
            .gap_4()
            .child(MyWidget::new("default", "Default"))
            .child(MyWidget::new("primary", "Primary").variant(MyWidgetVariant::Primary))
            .child(MyWidget::new("disabled", "Disabled").disabled(true))
    }
}

fn main() {
    Application::new().run(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None, size(px(400.0), px(300.0)), cx,
                ))),
                ..Default::default()
            },
            |_window, _cx| MyWidgetDebugView,
        )
        .unwrap();
    });
}
```

Register in `Cargo.toml` under `[[example]]`:
```toml
[[example]]
name = "my_widget_debug"
```

### Step 7: Add a Showcase Section

Create `examples/includes/render_my_widget.inc.rs`:

```rust
impl Showcase {
    fn render_my_widget_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section_title = cx.t(TranslationKey::SectionMyWidget);

        VStack::new()
            .spacing(StackSpacing::Lg)
            .child(self.section_header(section_title))
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(MyWidget::new("default", "Default").variant(MyWidgetVariant::Default))
                    .child(MyWidget::new("primary", "Primary").variant(MyWidgetVariant::Primary)),
            )
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(MyWidget::new("sm", "Small").size(MyWidgetSize::Sm))
                    .child(MyWidget::new("md", "Medium").size(MyWidgetSize::Md))
                    .child(MyWidget::new("lg", "Large").size(MyWidgetSize::Lg)),
            )
    }
}
```

### Step 8: Register in the Showcase

In `../gpui-showcase/src/showcase.rs`:

1. Add variant to `ShowcaseSection` enum:
   ```rust
   pub enum ShowcaseSection {
       // ... existing variants
       MyWidget,
   }
   ```

2. Add to `ShowcaseGroup::sections()` in `../gpui-showcase/src/showcase/showcase_group.rs` where the component belongs.

3. Add the match arm in the `render_section_content` method:
   ```rust
   ShowcaseSection::MyWidget => self.render_my_widget_section(cx).into_any_element(),
   ```

Also register the renderer module in `../gpui-showcase/src/showcase/sections/mod.rs`.

### Step 9: Update Documentation

1. Add the component to the appropriate table in **this README** (Core/Form/Data Display/etc.)
2. Add a **Usage Example** code block showing the API
3. Update the **Test Coverage** numbers

### Step 10: Verify

```bash
# Check compilation
cargo check -p gpui-ui-kit --all-targets

# Run clippy
cargo clippy -p gpui-ui-kit --all-targets

# Run all tests
cargo test -p gpui-ui-kit --lib --tests

# Run the showcase to visually verify
cargo run -p gpui-showcase --release

# Format
cargo fmt -p gpui-ui-kit
```

### File Summary

| What | Where |
|------|-------|
| Component source | `src/<component>.rs` |
| Module registration | `src/lib.rs` |
| Translation keys | `src/i18n.rs` (all 5 languages) |
| Unit tests | `tests/components/<component>_test.rs` + `tests/components/mod.rs` |
| Integration tests | `tests/integration/<component>_test.rs` + `tests/integration/mod.rs` |
| Debug example | `examples/<component>_debug.rs` + `Cargo.toml` |
| Showcase section | `../gpui-showcase/src/showcase/sections/render_<component>.rs` |
| Showcase registration | `../gpui-showcase/src/showcase.rs` (enum + sections + render match) |
| README entry | Component table + usage example |

## License

Permissive [ISC License](https://en.wikipedia.org/wiki/ISC_license)
