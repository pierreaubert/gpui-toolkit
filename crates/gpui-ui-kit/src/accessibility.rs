//! Accessibility support for gpui-ui-kit
//!
//! Provides ARIA roles, labels, and accessibility-tree integration.
//! Components register a platform-neutral UI-kit tree for audits and bridge
//! snapshots, and apply the subset of that metadata supported by GPUI's
//! native AccessKit element API. Platform screen-reader validation remains a
//! separate release-QA requirement.

use crate::collection_diff::{CollectionPatch, diff_by_key};
use gpui::prelude::StatefulInteractiveElement;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, EntityId, Global, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Role, SharedString, Stateful, Window,
};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// Schema version for platform-neutral accessibility bridge snapshots.
pub const ACCESSIBILITY_BRIDGE_SCHEMA_VERSION: u32 = 1;

/// Stable report type for platform-neutral accessibility bridge snapshots.
pub const ACCESSIBILITY_BRIDGE_REPORT_TYPE: &str = "gpui-ui-kit-accessibility-bridge";

/// Schema version for host/native accessibility adapter payloads.
pub const ACCESSIBILITY_ADAPTER_SCHEMA_VERSION: u32 = 1;

/// Stable report type for host/native accessibility adapter payloads.
pub const ACCESSIBILITY_ADAPTER_REPORT_TYPE: &str = "gpui-ui-kit-native-accessibility-adapter";

/// Schema version for native accessibility bridge readiness reports.
pub const ACCESSIBILITY_READINESS_SCHEMA_VERSION: u32 = 1;

/// Stable report type for native accessibility bridge readiness reports.
pub const ACCESSIBILITY_READINESS_REPORT_TYPE: &str = "gpui-ui-kit-accessibility-readiness";

/// Release-readiness status for an accessibility bridge surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibilityReadinessStatus {
    /// UI-kit emits the metadata needed by this surface.
    Implemented,
    /// The surface is covered by component or bridge snapshot tests.
    ComponentTested,
    /// Real platform screen-reader QA still needs to be executed.
    PlatformQaPending,
}

impl AccessibilityReadinessStatus {
    /// Stable status label for generated reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Implemented => "implemented",
            Self::ComponentTested => "component-tested",
            Self::PlatformQaPending => "platform-qa-pending",
        }
    }

    /// Whether this status is enough for a UI-kit native-accessibility claim.
    pub const fn is_release_ready(self) -> bool {
        matches!(self, Self::Implemented | Self::ComponentTested)
    }
}

/// One accessibility bridge readiness row for release QA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessibilityReadinessEntry {
    /// Stable row id.
    pub id: &'static str,
    /// Human-readable bridge surface.
    pub surface: &'static str,
    /// Current readiness state.
    pub status: AccessibilityReadinessStatus,
    /// Evidence recorded by this crate.
    pub evidence: &'static str,
    /// Remaining requirement before native accessibility can be claimed.
    pub release_requirement: &'static str,
}

/// Versioned native accessibility readiness report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessibilityReadinessReport {
    pub schema_version: u32,
    pub report_type: &'static str,
    pub reviewed_on: &'static str,
    pub entries: &'static [AccessibilityReadinessEntry],
}

impl AccessibilityReadinessReport {
    /// Return true only when every accessibility row is release-ready.
    pub fn all_release_ready(self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.status.is_release_ready())
    }

    /// Return entries that still block a native-accessibility claim.
    pub fn blocking_entries(self) -> impl Iterator<Item = &'static AccessibilityReadinessEntry> {
        self.entries
            .iter()
            .filter(|entry| !entry.status.is_release_ready())
    }

    /// Render the report as Markdown for release notes.
    pub fn to_markdown_table(self) -> String {
        let mut markdown = format!(
            "# GPUI UI Kit Accessibility Readiness\n\n\
             - schema_version: {}\n\
             - report_type: `{}`\n\
             - reviewed_on: {}\n\n\
             | Surface | Status | Evidence | Release requirement |\n\
             | --- | --- | --- | --- |\n",
            self.schema_version, self.report_type, self.reviewed_on
        );

        for entry in self.entries {
            markdown.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                entry.surface,
                entry.status.as_str(),
                entry.evidence,
                entry.release_requirement
            ));
        }

        markdown
    }
}

const ACCESSIBILITY_READINESS_ENTRIES: &[AccessibilityReadinessEntry] = &[
    AccessibilityReadinessEntry {
        id: "aria-metadata",
        surface: "ARIA role/state/value metadata",
        status: AccessibilityReadinessStatus::Implemented,
        evidence: "AriaRole, AriaState, AriaLive, AriaProps, and AccessibilityNode provide stable role, state, live-region, level, value, label, and description metadata for UI-kit components.",
        release_requirement: "Keep semantic defaults and component accessibility tests green before release.",
    },
    AccessibilityReadinessEntry {
        id: "bridge-snapshot",
        surface: "Platform-neutral bridge snapshot",
        status: AccessibilityReadinessStatus::ComponentTested,
        evidence: "AccessibilityTree::to_bridge_snapshot() exports ordered AccessibilityBridgeNode payloads with schema_version, report_type, role names, labels, states, live metadata, levels, and values.",
        release_requirement: "Keep bridge snapshot contract tests green and attach snapshot examples for release QA.",
    },
    AccessibilityReadinessEntry {
        id: "accessible-name-audit",
        surface: "Accessible-name release audit",
        status: AccessibilityReadinessStatus::ComponentTested,
        evidence: "AccessibilityBridgeSnapshot::blocking_entries() reports interactive/non-separator nodes without accessible names, and all_nodes_named() provides a release gate helper.",
        release_requirement: "Run app-level snapshots and resolve unnamed controls before claiming app accessibility readiness.",
    },
    AccessibilityReadinessEntry {
        id: "focus-keyboard-handoff",
        surface: "Keyboard focus handoff",
        status: AccessibilityReadinessStatus::ComponentTested,
        evidence: "focus_integration_report() records FocusGroup, form, overlay, data-navigation, mobile-surface, and native-accessibility readiness rows for keyboard handoff.",
        release_requirement: "Attach product-level keyboard-only walkthrough evidence before claiming end-to-end accessibility parity.",
    },
    AccessibilityReadinessEntry {
        id: "desktop-interaction-evidence",
        surface: "Desktop interaction and accessibility evidence",
        status: AccessibilityReadinessStatus::ComponentTested,
        evidence: "scripts/qa_desktop_accessibility.py validates and exports the tested pointer, keyboard, focus, disabled-state, accessible-name/action, native-adapter, reduced-motion, and high-contrast contracts as deterministic JSON and Markdown.",
        release_requirement: "Keep the evidence artifact and its referenced component, conformance, and renderer tests green; do not treat it as a native screen-reader walkthrough.",
    },
    AccessibilityReadinessEntry {
        id: "native-host-adapter",
        surface: "Host/native adapter payload",
        status: AccessibilityReadinessStatus::ComponentTested,
        evidence: "AccessibilityBridgeSnapshot::to_native_adapter_payload() validates adapter ids and accessible names, then exports deterministic native adapter nodes with stable ids, roles, names, descriptions, states, values, focusability, visibility, and action hints.",
        release_requirement: "Keep native adapter contract tests green and retain a platform-specific adapter or GPUI AccessKit integration for each selected host.",
    },
    AccessibilityReadinessEntry {
        id: "gpui-accesskit-element-bridge",
        surface: "GPUI/AccessKit element bridge",
        status: AccessibilityReadinessStatus::ComponentTested,
        evidence: "apply_native_accessibility() maps UI-kit roles, labels, toggle/selection/expansion state, numeric values, and heading levels to GPUI's AccessKit element API; core buttons, form controls, selects, sliders, and numeric inputs use it.",
        release_requirement: "Keep native element metadata and action tests green, then validate the resulting tree with the screen reader on each selected target.",
    },
    AccessibilityReadinessEntry {
        id: "cross-platform-screen-reader-qa",
        surface: "Cross-platform screen-reader QA",
        status: AccessibilityReadinessStatus::PlatformQaPending,
        evidence: "No VoiceOver, Narrator, Orca/AT-SPI, iOS VoiceOver, or Android TalkBack walkthrough artifact is recorded in this crate.",
        release_requirement: "Run and attach platform screen-reader walkthrough results for the selected release targets.",
    },
];

/// Return the current native accessibility readiness report.
pub const fn accessibility_readiness_report() -> AccessibilityReadinessReport {
    AccessibilityReadinessReport {
        schema_version: ACCESSIBILITY_READINESS_SCHEMA_VERSION,
        report_type: ACCESSIBILITY_READINESS_REPORT_TYPE,
        reviewed_on: "2026-12-28",
        entries: ACCESSIBILITY_READINESS_ENTRIES,
    }
}

/// Return all native accessibility readiness rows.
pub const fn accessibility_readiness_entries() -> &'static [AccessibilityReadinessEntry] {
    ACCESSIBILITY_READINESS_ENTRIES
}

/// WAI-ARIA roles for UI components
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AriaRole {
    #[default]
    None,
    Button,
    Checkbox,
    Radio,
    Radiogroup,
    Textbox,
    MultilineTextbox,
    Spinbutton,
    Slider,
    Combobox,
    Listbox,
    Option,
    Switch,
    Tab,
    Tabpanel,
    Tablist,
    Dialog,
    Alertdialog,
    Alert,
    Status,
    Progressbar,
    Menu,
    Menuitem,
    Menubar,
    Toolbar,
    Table,
    Row,
    Columnheader,
    Cell,
    Tree,
    Treeitem,
    Navigation,
    Search,
    Heading,
    Link,
    Img,
    Group,
    Separator,
    Tooltip,
    Region,
    Document,
    Code,
    Math,
}

impl AriaRole {
    /// Map a UI-kit role to the corresponding GPUI/AccessKit role.
    ///
    /// `None` and `Separator` intentionally return `None`: AccessKit does not
    /// expose an equivalent role that GPUI can set on a stateful `Div`.
    pub const fn native_role(self) -> Option<Role> {
        match self {
            Self::None | Self::Separator => None,
            Self::Button => Some(Role::Button),
            Self::Checkbox => Some(Role::CheckBox),
            Self::Radio => Some(Role::RadioButton),
            Self::Radiogroup => Some(Role::RadioGroup),
            Self::Textbox => Some(Role::TextInput),
            Self::MultilineTextbox => Some(Role::MultilineTextInput),
            Self::Spinbutton => Some(Role::SpinButton),
            Self::Slider => Some(Role::Slider),
            Self::Combobox => Some(Role::ComboBox),
            Self::Listbox => Some(Role::ListBox),
            Self::Option => Some(Role::ListBoxOption),
            Self::Switch => Some(Role::Switch),
            Self::Tab => Some(Role::Tab),
            Self::Tabpanel => Some(Role::TabPanel),
            Self::Tablist => Some(Role::TabList),
            Self::Dialog => Some(Role::Dialog),
            Self::Alertdialog => Some(Role::AlertDialog),
            Self::Alert => Some(Role::Alert),
            Self::Status => Some(Role::Status),
            Self::Progressbar => Some(Role::ProgressIndicator),
            Self::Menu => Some(Role::Menu),
            Self::Menuitem => Some(Role::MenuItem),
            Self::Menubar => Some(Role::MenuBar),
            Self::Toolbar => Some(Role::Toolbar),
            Self::Table => Some(Role::Table),
            Self::Row => Some(Role::Row),
            Self::Columnheader => Some(Role::ColumnHeader),
            Self::Cell => Some(Role::Cell),
            Self::Tree => Some(Role::Tree),
            Self::Treeitem => Some(Role::TreeItem),
            Self::Navigation => Some(Role::Navigation),
            Self::Search => Some(Role::Search),
            Self::Heading => Some(Role::Heading),
            Self::Link => Some(Role::Link),
            Self::Img => Some(Role::Image),
            Self::Group => Some(Role::Group),
            Self::Tooltip => Some(Role::Tooltip),
            Self::Region => Some(Role::Region),
            Self::Document => Some(Role::Document),
            Self::Code => Some(Role::Code),
            Self::Math => Some(Role::Math),
        }
    }
}

/// Apply UI-kit accessibility metadata to a native GPUI element.
///
/// GPUI currently exposes role, name, selection/expansion/toggle state, value
/// metadata, and heading level. Fields such as disabled, hidden, descriptions,
/// and live-region politeness remain in the platform-neutral tree until GPUI
/// exposes corresponding native APIs.
pub fn apply_native_accessibility(
    mut element: Stateful<Div>,
    label: impl Into<SharedString>,
    props: &AriaProps,
) -> Stateful<Div> {
    if let Some(role) = props.role.native_role() {
        element = element.role(role);
    }
    element = element.aria_label(label);

    for state in &props.states {
        match state {
            AriaState::Checked(value) | AriaState::Pressed(value) => {
                element = element.aria_toggled((*value).into());
            }
            AriaState::Mixed => {
                element = element.aria_toggled(gpui::Toggled::Mixed);
            }
            AriaState::Expanded(value) => {
                element = element.aria_expanded(*value);
            }
            AriaState::Selected(value) => {
                element = element.aria_selected(*value);
            }
            AriaState::Disabled | AriaState::Hidden | AriaState::Modal => {}
        }
    }

    if let Some(value) = props.value_now {
        element = element.aria_numeric_value(value);
    }
    if let Some(value) = props.value_min {
        element = element.aria_min_numeric_value(value);
    }
    if let Some(value) = props.value_max {
        element = element.aria_max_numeric_value(value);
    }
    if let Some(value) = &props.value_text {
        element = element.aria_value(value.clone());
    }
    if let Some(level) = props.level {
        element = element.aria_level(level as usize);
    }

    element
}

/// ARIA state for components with checked/pressed/expanded states
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AriaState {
    Checked(bool),
    Mixed,
    Pressed(bool),
    Expanded(bool),
    Selected(bool),
    Disabled,
    Hidden,
    /// Modal dialog semantics (`aria-modal="true"`). Native passthrough is a
    /// no-op until GPUI exposes a modal API; the bridge snapshot carries it.
    Modal,
}

/// aria-live region behavior
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AriaLive {
    Off,
    Polite,
    Assertive,
}

/// Accessibility properties that a component can carry.
///
/// The accessible name (label) lives on [`AccessibilityNode`], not here.
/// `AriaProps` carries the role, states, and value metadata.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AriaProps {
    pub role: AriaRole,
    pub description: Option<SharedString>,
    pub states: SmallVec<[AriaState; 4]>,
    pub live: Option<AriaLive>,
    pub level: Option<u8>,
    pub value_now: Option<f64>,
    pub value_min: Option<f64>,
    pub value_max: Option<f64>,
    pub value_text: Option<SharedString>,
}

impl AriaProps {
    pub fn with_role(role: AriaRole) -> Self {
        Self {
            role,
            ..Default::default()
        }
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn state(mut self, state: AriaState) -> Self {
        self.states.push(state);
        self
    }

    /// Conditionally add a state
    pub fn maybe_state(self, condition: bool, state: AriaState) -> Self {
        if condition { self.state(state) } else { self }
    }

    pub fn live(mut self, live: AriaLive) -> Self {
        self.live = Some(live);
        self
    }

    pub fn level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    pub fn value_range(mut self, now: f64, min: f64, max: f64) -> Self {
        self.value_now = Some(now);
        self.value_min = Some(min);
        self.value_max = Some(max);
        self
    }

    pub fn value_text(mut self, text: impl Into<SharedString>) -> Self {
        self.value_text = Some(text.into());
        self
    }
}

impl AriaRole {
    /// Stable lowercase role name for native accessibility adapters.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Button => "button",
            Self::Checkbox => "checkbox",
            Self::Radio => "radio",
            Self::Radiogroup => "radiogroup",
            Self::Textbox => "textbox",
            Self::MultilineTextbox => "multilinetextbox",
            Self::Spinbutton => "spinbutton",
            Self::Slider => "slider",
            Self::Combobox => "combobox",
            Self::Listbox => "listbox",
            Self::Option => "option",
            Self::Switch => "switch",
            Self::Tab => "tab",
            Self::Tabpanel => "tabpanel",
            Self::Tablist => "tablist",
            Self::Dialog => "dialog",
            Self::Alertdialog => "alertdialog",
            Self::Alert => "alert",
            Self::Status => "status",
            Self::Progressbar => "progressbar",
            Self::Menu => "menu",
            Self::Menuitem => "menuitem",
            Self::Menubar => "menubar",
            Self::Toolbar => "toolbar",
            Self::Table => "table",
            Self::Row => "row",
            Self::Columnheader => "columnheader",
            Self::Cell => "cell",
            Self::Tree => "tree",
            Self::Treeitem => "treeitem",
            Self::Navigation => "navigation",
            Self::Search => "search",
            Self::Heading => "heading",
            Self::Link => "link",
            Self::Img => "img",
            Self::Group => "group",
            Self::Separator => "separator",
            Self::Tooltip => "tooltip",
            Self::Region => "region",
            Self::Document => "document",
            Self::Code => "code",
            Self::Math => "math",
        }
    }
}

impl AriaState {
    /// Stable state name and optional boolean value for native accessibility adapters.
    pub const fn bridge_name_value(self) -> (&'static str, Option<bool>) {
        match self {
            Self::Checked(value) => ("checked", Some(value)),
            Self::Mixed => ("mixed", None),
            Self::Pressed(value) => ("pressed", Some(value)),
            Self::Expanded(value) => ("expanded", Some(value)),
            Self::Selected(value) => ("selected", Some(value)),
            Self::Disabled => ("disabled", None),
            Self::Hidden => ("hidden", None),
            Self::Modal => ("modal", None),
        }
    }
}

impl AriaLive {
    /// Stable live-region name for native accessibility adapters.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }
}

/// A node in the accessibility tree
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityNode {
    pub element_id: ElementId,
    pub label: SharedString,
    pub props: AriaProps,
}

/// State exported in a platform-neutral bridge snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityBridgeState {
    pub name: &'static str,
    pub value: Option<bool>,
}

/// Numeric/text value metadata exported in a platform-neutral bridge snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityBridgeValue {
    pub now: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub text: Option<SharedString>,
}

/// Platform family a host/native accessibility adapter targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeAccessibilityTarget {
    Desktop,
    Macos,
    Windows,
    Linux,
    Ios,
    Android,
    Test,
}

impl NativeAccessibilityTarget {
    /// Stable target label for adapter manifests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Test => "test",
        }
    }
}

/// Platform-neutral action hint for host/native accessibility adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeAccessibilityAction {
    Focus,
    Press,
    SetValue,
    Increment,
    Decrement,
    Expand,
    Collapse,
}

impl NativeAccessibilityAction {
    /// Stable action label for native adapter payloads.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Press => "press",
            Self::SetValue => "set-value",
            Self::Increment => "increment",
            Self::Decrement => "decrement",
            Self::Expand => "expand",
            Self::Collapse => "collapse",
        }
    }
}

/// Validation failure while converting a bridge snapshot into a native adapter payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeAccessibilityAdapterError {
    EmptyAdapterId,
    MissingAccessibleNames(Vec<String>),
}

impl std::fmt::Display for NativeAccessibilityAdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyAdapterId => write!(f, "native accessibility adapter id is empty"),
            Self::MissingAccessibleNames(element_ids) => write!(
                f,
                "native accessibility adapter payload has unnamed interactive nodes: {}",
                element_ids.join(", ")
            ),
        }
    }
}

impl std::error::Error for NativeAccessibilityAdapterError {}

/// One deterministic node ready for host/native accessibility adapter consumption.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeAccessibilityAdapterNode {
    pub index: usize,
    pub element_key: String,
    pub role: AriaRole,
    pub role_name: &'static str,
    pub name: SharedString,
    pub description: Option<SharedString>,
    pub states: Vec<AccessibilityBridgeState>,
    pub live: Option<&'static str>,
    pub level: Option<u8>,
    pub value: AccessibilityBridgeValue,
    pub focusable: bool,
    pub disabled: bool,
    pub hidden: bool,
    pub actions: Vec<NativeAccessibilityAction>,
}

/// Validated payload handed from UI-kit to a host/native accessibility adapter.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeAccessibilityAdapterPayload {
    pub schema_version: u32,
    pub report_type: &'static str,
    pub adapter_id: SharedString,
    pub target: NativeAccessibilityTarget,
    pub nodes: Vec<NativeAccessibilityAdapterNode>,
}

impl NativeAccessibilityAdapterPayload {
    pub fn action_labels(&self) -> Vec<&'static str> {
        self.nodes
            .iter()
            .flat_map(|node| node.actions.iter().map(|action| action.as_str()))
            .collect()
    }
}

/// Node exported for native platform accessibility adapters.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityBridgeNode {
    pub element_id: ElementId,
    pub role: AriaRole,
    pub role_name: &'static str,
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub states: Vec<AccessibilityBridgeState>,
    pub live: Option<&'static str>,
    pub level: Option<u8>,
    pub value: AccessibilityBridgeValue,
    /// Whether this node owns keyboard focus in the queried GPUI window.
    ///
    /// The default bridge snapshot leaves this false because it has no window
    /// context. Use `to_bridge_snapshot_for_window` for live focus evidence.
    pub focused: bool,
}

impl AccessibilityBridgeNode {
    pub fn from_node(node: &AccessibilityNode) -> Self {
        let states = node
            .props
            .states
            .iter()
            .map(|state| {
                let (name, value) = state.bridge_name_value();
                AccessibilityBridgeState { name, value }
            })
            .collect();

        Self {
            element_id: node.element_id.clone(),
            role: node.props.role,
            role_name: node.props.role.as_str(),
            label: node.label.clone(),
            description: node.props.description.clone(),
            states,
            live: node.props.live.map(AriaLive::as_str),
            level: node.props.level,
            value: AccessibilityBridgeValue {
                now: node.props.value_now,
                min: node.props.value_min,
                max: node.props.value_max,
                text: node.props.value_text.clone(),
            },
            focused: false,
        }
    }

    pub fn has_accessible_name(&self) -> bool {
        self.role == AriaRole::None
            || self.role == AriaRole::Separator
            || !self.label.as_ref().trim().is_empty()
    }

    pub fn element_key(&self) -> String {
        format!("{:?}", self.element_id)
    }

    pub fn is_disabled(&self) -> bool {
        self.states
            .iter()
            .any(|state| state.name == "disabled" && state.value.unwrap_or(true))
    }

    pub fn is_hidden(&self) -> bool {
        self.states
            .iter()
            .any(|state| state.name == "hidden" && state.value.unwrap_or(true))
    }

    pub fn state_value(&self, name: &str) -> Option<bool> {
        self.states
            .iter()
            .find(|state| state.name == name)
            .and_then(|state| state.value)
    }

    pub fn is_focusable_for_native_adapter(&self) -> bool {
        if self.is_disabled() || self.is_hidden() {
            return false;
        }

        matches!(
            self.role,
            AriaRole::Button
                | AriaRole::Checkbox
                | AriaRole::Radio
                | AriaRole::Textbox
                | AriaRole::MultilineTextbox
                | AriaRole::Spinbutton
                | AriaRole::Slider
                | AriaRole::Combobox
                | AriaRole::Listbox
                | AriaRole::Option
                | AriaRole::Switch
                | AriaRole::Tab
                | AriaRole::Dialog
                | AriaRole::Alertdialog
                | AriaRole::Menuitem
                | AriaRole::Treeitem
                | AriaRole::Link
                | AriaRole::Search
        )
    }

    pub fn native_adapter_actions(&self) -> Vec<NativeAccessibilityAction> {
        if !self.is_focusable_for_native_adapter() {
            return Vec::new();
        }

        let mut actions = vec![NativeAccessibilityAction::Focus];

        if matches!(
            self.role,
            AriaRole::Button
                | AriaRole::Checkbox
                | AriaRole::Radio
                | AriaRole::Switch
                | AriaRole::Tab
                | AriaRole::Menuitem
                | AriaRole::Option
                | AriaRole::Link
        ) {
            actions.push(NativeAccessibilityAction::Press);
        }

        if matches!(
            self.role,
            AriaRole::Textbox
                | AriaRole::MultilineTextbox
                | AriaRole::Spinbutton
                | AriaRole::Slider
                | AriaRole::Combobox
        ) {
            actions.push(NativeAccessibilityAction::SetValue);
        }

        if matches!(self.role, AriaRole::Spinbutton | AriaRole::Slider)
            && self.value.now.is_some()
            && self.value.min.is_some()
            && self.value.max.is_some()
        {
            actions.push(NativeAccessibilityAction::Increment);
            actions.push(NativeAccessibilityAction::Decrement);
        }

        match self.state_value("expanded") {
            Some(true) => actions.push(NativeAccessibilityAction::Collapse),
            Some(false) => actions.push(NativeAccessibilityAction::Expand),
            None => {}
        }

        actions
    }

    pub fn to_native_adapter_node(&self, index: usize) -> NativeAccessibilityAdapterNode {
        NativeAccessibilityAdapterNode {
            index,
            element_key: self.element_key(),
            role: self.role,
            role_name: self.role_name,
            name: self.label.clone(),
            description: self.description.clone(),
            states: self.states.clone(),
            live: self.live,
            level: self.level,
            value: self.value.clone(),
            focusable: self.is_focusable_for_native_adapter(),
            disabled: self.is_disabled(),
            hidden: self.is_hidden(),
            actions: self.native_adapter_actions(),
        }
    }
}

/// Ordered, platform-neutral accessibility tree export for native adapters.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityBridgeSnapshot {
    pub schema_version: u32,
    pub report_type: &'static str,
    pub nodes: Vec<AccessibilityBridgeNode>,
}

impl AccessibilityBridgeSnapshot {
    pub fn blocking_entries(&self) -> impl Iterator<Item = &AccessibilityBridgeNode> {
        self.nodes.iter().filter(|node| !node.has_accessible_name())
    }

    pub fn all_nodes_named(&self) -> bool {
        self.blocking_entries().next().is_none()
    }

    pub fn to_native_adapter_payload(
        &self,
        adapter_id: impl Into<SharedString>,
        target: NativeAccessibilityTarget,
    ) -> Result<NativeAccessibilityAdapterPayload, NativeAccessibilityAdapterError> {
        let adapter_id = adapter_id.into();
        if adapter_id.as_ref().trim().is_empty() {
            return Err(NativeAccessibilityAdapterError::EmptyAdapterId);
        }

        let missing_names = self
            .blocking_entries()
            .map(AccessibilityBridgeNode::element_key)
            .collect::<Vec<_>>();
        if !missing_names.is_empty() {
            return Err(NativeAccessibilityAdapterError::MissingAccessibleNames(
                missing_names,
            ));
        }

        Ok(NativeAccessibilityAdapterPayload {
            schema_version: ACCESSIBILITY_ADAPTER_SCHEMA_VERSION,
            report_type: ACCESSIBILITY_ADAPTER_REPORT_TYPE,
            adapter_id,
            target,
            nodes: self
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| node.to_native_adapter_node(index))
                .collect(),
        })
    }

    pub fn to_markdown_table(&self) -> String {
        let mut markdown = format!(
            "# {}\n\nschema_version: {}\n\n| Element | Role | Label | States | Value | Focused |\n|---|---|---|---|---|---|\n",
            self.report_type, self.schema_version
        );

        for node in &self.nodes {
            let states = if node.states.is_empty() {
                String::new()
            } else {
                node.states
                    .iter()
                    .map(|state| match state.value {
                        Some(value) => format!("{}={}", state.name, value),
                        None => state.name.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let value = match (
                node.value.now,
                node.value.min,
                node.value.max,
                node.value.text.as_ref(),
            ) {
                (_, _, _, Some(text)) => text.as_ref().to_string(),
                (Some(now), Some(min), Some(max), None) => format!("{now} [{min}..{max}]"),
                (Some(now), _, _, None) => now.to_string(),
                _ => String::new(),
            };

            markdown.push_str(&format!(
                "| `{:?}` | `{}` | {} | {} | {} | {} |\n",
                node.element_id,
                node.role_name,
                escape_markdown_cell(node.label.as_ref()),
                escape_markdown_cell(&states),
                escape_markdown_cell(&value),
                node.focused,
            ));
        }

        markdown
    }
}

fn escape_markdown_cell(value: &str) -> String {
    value.replace('|', "\\|")
}

const MAX_ACCESSIBILITY_TREE_NODES: usize = 4096;

#[derive(Default)]
struct EntitySweepTracker {
    entity_stack: Vec<(EntityId, u64)>,
    entity_generation: u64,
    seen_by_entity: FxHashMap<EntityId, FxHashMap<ElementId, u64>>,
}

impl EntitySweepTracker {
    fn clear(&mut self) {
        self.entity_stack.clear();
        self.entity_generation = 0;
        self.seen_by_entity.clear();
    }

    fn record_seen(&mut self, entity_id: EntityId, generation: u64, element_id: &ElementId) {
        let seen = self.seen_by_entity.entry(entity_id).or_default();
        if let Some(entry) = seen.get_mut(element_id) {
            *entry = generation;
        } else {
            seen.insert(element_id.clone(), generation);
        }
    }
}

struct AccessibilityWriteShadow {
    nodes: FxHashMap<ElementId, AccessibilityNode>,
    last_seen: FxHashMap<ElementId, u64>,
    entity_partitions: FxHashMap<EntityId, Vec<ElementId>>,
    generation: u64,
    frame_active: bool,
    tracker: Rc<RefCell<EntitySweepTracker>>,
}

impl AccessibilityWriteShadow {
    fn new(tracker: Rc<RefCell<EntitySweepTracker>>) -> Self {
        Self {
            nodes: FxHashMap::default(),
            last_seen: FxHashMap::default(),
            entity_partitions: FxHashMap::default(),
            generation: 0,
            frame_active: false,
            tracker,
        }
    }

    fn has_entity_partition(&self, entity_id: EntityId) -> bool {
        self.entity_partitions.contains_key(&entity_id)
    }

    fn clear_entity_tracker(&self, entity_id: EntityId) {
        self.tracker.borrow_mut().seen_by_entity.remove(&entity_id);
    }

    fn begin_entity_frame(&self, entity_id: EntityId) {
        let mut tracker = self.tracker.borrow_mut();
        tracker.entity_generation = tracker.entity_generation.wrapping_add(1);
        if tracker.entity_generation == 0 {
            tracker.seen_by_entity.clear();
            tracker.entity_generation = 1;
        }
        let generation = tracker.entity_generation;
        tracker.entity_stack.push((entity_id, generation));
    }

    fn check_end_entity_frame(&self, entity_id: EntityId) -> Option<u64> {
        let generation = {
            let mut tracker = self.tracker.borrow_mut();
            let pos = tracker
                .entity_stack
                .iter()
                .rposition(|(id, _)| *id == entity_id)?;
            let (_, generation) = tracker.entity_stack[pos];
            tracker.entity_stack.truncate(pos);
            generation
        };
        let has_stale = self.entity_partitions.get(&entity_id).is_some_and(|ids| {
            let tracker = self.tracker.borrow();
            let seen = tracker.seen_by_entity.get(&entity_id);
            ids.iter()
                .any(|id| seen.and_then(|map| map.get(id)).copied() != Some(generation))
        });
        has_stale.then_some(generation)
    }

    fn needs_register(&self, node: &AccessibilityNode) -> bool {
        let id = &node.element_id;
        if self.nodes.get(id).is_none_or(|existing| existing != node) {
            return true;
        }
        if self.frame_active && self.last_seen.get(id) != Some(&self.generation) {
            return true;
        }
        if let Some(&(entity_id, _)) = self.tracker.borrow().entity_stack.last()
            && !self
                .entity_partitions
                .get(&entity_id)
                .is_some_and(|ids| ids.contains(id))
        {
            return true;
        }
        false
    }

    fn prepare_register(&self, node: &AccessibilityNode) -> (bool, Option<EntityId>) {
        let active = {
            let mut tracker = self.tracker.borrow_mut();
            let active = tracker.entity_stack.last().copied();
            if let Some((entity_id, generation)) = active {
                tracker.record_seen(entity_id, generation, &node.element_id);
            }
            active
        };
        let needs = self.needs_register(node);
        (needs, active.map(|(entity_id, _)| entity_id))
    }

    fn prepare_register_for_entity(&self, entity_id: EntityId, node: &AccessibilityNode) -> bool {
        {
            let mut tracker = self.tracker.borrow_mut();
            if let Some(&(_, generation)) = tracker
                .entity_stack
                .iter()
                .rev()
                .find(|(id, _)| *id == entity_id)
            {
                tracker.record_seen(entity_id, generation, &node.element_id);
            }
        }
        let id = &node.element_id;
        self.nodes.get(id).is_none_or(|existing| existing != node)
            || (self.frame_active && self.last_seen.get(id) != Some(&self.generation))
            || !self
                .entity_partitions
                .get(&entity_id)
                .is_some_and(|ids| ids.contains(id))
    }
}

/// Write-side handle stored as its own never-mutated GPUI `Global` so widgets
/// registering accessibility nodes never record a `gpui-fast` read dependency
/// on `AccessibilityTree` itself (which would otherwise invalidate `.cached()`
/// views whenever any sibling widget mutates the tree).
struct AccessibilityWriteChannel {
    alive: Rc<Cell<bool>>,
    shadow: Rc<RefCell<AccessibilityWriteShadow>>,
}

impl Global for AccessibilityWriteChannel {}

fn accessibility_write_shadow(cx: &mut App) -> Option<Rc<RefCell<AccessibilityWriteShadow>>> {
    if !cx.has_global::<AccessibilityTree>() {
        return None;
    }
    if let Some(channel) = cx.try_global::<AccessibilityWriteChannel>()
        && channel.alive.get()
    {
        return Some(Rc::clone(&channel.shadow));
    }
    let channel = cx.global_mut::<AccessibilityTree>().write_channel();
    let shadow = Rc::clone(&channel.shadow);
    cx.set_global(channel);
    Some(shadow)
}

/// Runtime accessibility tree with bounded unscoped capacity and per-entity
/// partitioning for `gpui-fast` retained views.
pub struct AccessibilityTree {
    nodes: FxHashMap<ElementId, AccessibilityNode>,
    order: VecDeque<ElementId>,
    last_seen: FxHashMap<ElementId, u64>,
    entity_partitions: FxHashMap<EntityId, Vec<ElementId>>,
    generation: u64,
    frame_active: bool,
    tracker: Rc<RefCell<EntitySweepTracker>>,
    alive: Rc<Cell<bool>>,
    shadow: Rc<RefCell<AccessibilityWriteShadow>>,
}

impl Drop for AccessibilityTree {
    fn drop(&mut self) {
        self.alive.set(false);
    }
}

impl Global for AccessibilityTree {}

impl AccessibilityTree {
    pub fn new() -> Self {
        let tracker = Rc::new(RefCell::new(EntitySweepTracker::default()));
        let shadow = Rc::new(RefCell::new(AccessibilityWriteShadow::new(Rc::clone(
            &tracker,
        ))));
        Self {
            nodes: FxHashMap::default(),
            order: VecDeque::new(),
            last_seen: FxHashMap::default(),
            entity_partitions: FxHashMap::default(),
            generation: 0,
            frame_active: false,
            tracker,
            alive: Rc::new(Cell::new(true)),
            shadow,
        }
    }

    fn write_channel(&self) -> AccessibilityWriteChannel {
        AccessibilityWriteChannel {
            alive: Rc::clone(&self.alive),
            shadow: Rc::clone(&self.shadow),
        }
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.order.clear();
        self.last_seen.clear();
        self.entity_partitions.clear();
        self.frame_active = false;
        self.tracker.borrow_mut().clear();
        let mut shadow = self.shadow.borrow_mut();
        shadow.nodes.clear();
        shadow.last_seen.clear();
        shadow.entity_partitions.clear();
        shadow.frame_active = false;
    }

    /// Clear only the accessibility nodes owned by a specific `EntityId` (e.g.
    /// when a retained view re-renders or releases), leaving sibling retained
    /// views' nodes intact.
    pub fn clear_entity(&mut self, entity_id: EntityId) {
        self.tracker.borrow_mut().seen_by_entity.remove(&entity_id);
        let mut shadow = self.shadow.borrow_mut();
        shadow.entity_partitions.remove(&entity_id);
        if let Some(owned) = self.entity_partitions.remove(&entity_id) {
            for id in &owned {
                let shared = self.entity_partitions.values().any(|ids| ids.contains(id));
                if !shared {
                    self.nodes.remove(id);
                    self.last_seen.remove(id);
                    shadow.nodes.remove(id);
                    shadow.last_seen.remove(id);
                }
            }
            self.order.retain(|id| self.nodes.contains_key(id));
        }
    }

    #[cfg(test)]
    fn has_entity_partition(&self, entity_id: EntityId) -> bool {
        self.entity_partitions.contains_key(&entity_id)
    }

    /// Begin an entity-scoped accessibility frame without mutating the global
    /// tree so unchanged frames never invalidate `AccessibilityTree` readers.
    pub fn begin_entity_frame(&self, entity_id: EntityId) {
        let mut tracker = self.tracker.borrow_mut();
        tracker.entity_generation = tracker.entity_generation.wrapping_add(1);
        if tracker.entity_generation == 0 {
            tracker.seen_by_entity.clear();
            tracker.entity_generation = 1;
        }
        let generation = tracker.entity_generation;
        tracker.entity_stack.push((entity_id, generation));
    }

    fn check_end_entity_frame(&self, entity_id: EntityId) -> Option<u64> {
        let generation = {
            let mut tracker = self.tracker.borrow_mut();
            let pos = tracker
                .entity_stack
                .iter()
                .rposition(|(id, _)| *id == entity_id)?;
            let (_, generation) = tracker.entity_stack[pos];
            tracker.entity_stack.truncate(pos);
            generation
        };
        let has_stale = self.entity_partitions.get(&entity_id).is_some_and(|ids| {
            let tracker = self.tracker.borrow();
            let seen = tracker.seen_by_entity.get(&entity_id);
            ids.iter()
                .any(|id| seen.and_then(|map| map.get(id)).copied() != Some(generation))
        });
        has_stale.then_some(generation)
    }

    fn prune_entity_frame(&mut self, entity_id: EntityId, generation: u64) {
        let stale_ids = {
            let tracker = self.tracker.borrow();
            let seen = tracker.seen_by_entity.get(&entity_id);
            let Some(owned) = self.entity_partitions.get_mut(&entity_id) else {
                return;
            };
            let mut stale = Vec::new();
            owned.retain(|id| {
                let keep = seen.and_then(|map| map.get(id)).copied() == Some(generation);
                if !keep {
                    stale.push(id.clone());
                }
                keep
            });
            if owned.is_empty() {
                self.entity_partitions.remove(&entity_id);
            }
            stale
        };
        if stale_ids.is_empty() {
            return;
        }
        if let Some(seen) = self.tracker.borrow_mut().seen_by_entity.get_mut(&entity_id) {
            for id in &stale_ids {
                seen.remove(id);
            }
        }
        let mut shadow = self.shadow.borrow_mut();
        if let Some(owned) = self.entity_partitions.get(&entity_id) {
            shadow.entity_partitions.insert(entity_id, owned.clone());
        } else {
            shadow.entity_partitions.remove(&entity_id);
        }
        for id in &stale_ids {
            let shared = self.entity_partitions.values().any(|ids| ids.contains(id));
            if !shared {
                self.nodes.remove(id);
                self.last_seen.remove(id);
                shadow.nodes.remove(id);
                shadow.last_seen.remove(id);
            }
        }
        self.order.retain(|id| self.nodes.contains_key(id));
    }

    /// Finish an entity-scoped accessibility frame and discard nodes in
    /// `entity_id`'s partition that were not registered during the scope.
    pub fn end_entity_frame(&mut self, entity_id: EntityId) {
        if let Some(generation) = self.check_end_entity_frame(entity_id) {
            self.prune_entity_frame(entity_id, generation);
        }
    }

    /// Register a node partitioned under its owning `EntityId`.
    pub fn register_for_entity(&mut self, entity_id: EntityId, node: AccessibilityNode) {
        let id = node.element_id.clone();
        let list = self.entity_partitions.entry(entity_id).or_default();
        if !list.contains(&id) {
            list.push(id.clone());
            self.shadow
                .borrow_mut()
                .entity_partitions
                .entry(entity_id)
                .or_default()
                .push(id.clone());
        }
        {
            let mut tracker = self.tracker.borrow_mut();
            if let Some(&(_, generation)) = tracker
                .entity_stack
                .iter()
                .rev()
                .find(|(eid, _)| *eid == entity_id)
            {
                tracker.record_seen(entity_id, generation, &id);
            }
        }
        self.register(node);
    }

    /// Begin collecting the accessibility nodes rendered in a UI frame.
    ///
    /// Pair this with [`Self::end_frame`]. Nodes not registered between the
    /// two calls are removed, preventing hidden or unmounted components from
    /// accumulating stale native accessibility entries.
    pub fn begin_frame(&mut self) {
        debug_assert!(!self.frame_active, "accessibility frame already active");
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.last_seen.clear();
            self.generation = 1;
        }
        self.frame_active = true;
        let mut shadow = self.shadow.borrow_mut();
        if self.generation == 1 && self.last_seen.is_empty() {
            shadow.last_seen.clear();
        }
        shadow.generation = self.generation;
        shadow.frame_active = true;
    }

    /// Finish the current frame and discard nodes that were not rendered.
    pub fn end_frame(&mut self) {
        if !self.frame_active {
            return;
        }
        let generation = self.generation;
        self.nodes
            .retain(|id, _| self.last_seen.get(id) == Some(&generation));
        self.order.retain(|id| self.nodes.contains_key(id));
        self.last_seen
            .retain(|id, seen| *seen == generation && self.nodes.contains_key(id));
        self.entity_partitions.retain(|_, ids| {
            ids.retain(|id| self.nodes.contains_key(id));
            !ids.is_empty()
        });
        self.tracker.borrow_mut().seen_by_entity.retain(|_, seen| {
            seen.retain(|id, _| self.nodes.contains_key(id));
            !seen.is_empty()
        });
        self.frame_active = false;
        let mut shadow = self.shadow.borrow_mut();
        shadow.nodes.retain(|id, _| self.nodes.contains_key(id));
        shadow
            .last_seen
            .retain(|id, _| self.last_seen.contains_key(id));
        shadow.entity_partitions.retain(|_, ids| {
            ids.retain(|id| self.nodes.contains_key(id));
            !ids.is_empty()
        });
        shadow.frame_active = false;
    }

    /// Whether [`Self::register`] would change anything for `node`.
    ///
    /// Components register on every render, and `App::global_mut` counts as
    /// a change of the global on every call: under retained rendering, a
    /// view that read this tree is rebuilt whenever its generation moves.
    /// Checking immutably first keeps a frame in which nothing semantic
    /// changed from invalidating every reader.
    pub fn needs_register(&self, node: &AccessibilityNode) -> bool {
        let id = &node.element_id;
        if self.nodes.get(id).is_none_or(|existing| existing != node) {
            return true;
        }
        if self.frame_active && self.last_seen.get(id) != Some(&self.generation) {
            return true;
        }
        if let Some(&(entity_id, _)) = self.tracker.borrow().entity_stack.last()
            && !self
                .entity_partitions
                .get(&entity_id)
                .is_some_and(|ids| ids.contains(id))
        {
            return true;
        }
        false
    }

    #[cfg(test)]
    fn prepare_register_for_entity(&self, entity_id: EntityId, node: &AccessibilityNode) -> bool {
        {
            let mut tracker = self.tracker.borrow_mut();
            if let Some(&(_, generation)) = tracker
                .entity_stack
                .iter()
                .rev()
                .find(|(id, _)| *id == entity_id)
            {
                tracker.record_seen(entity_id, generation, &node.element_id);
            }
        }
        let id = &node.element_id;
        self.nodes.get(id).is_none_or(|existing| existing != node)
            || (self.frame_active && self.last_seen.get(id) != Some(&self.generation))
            || !self
                .entity_partitions
                .get(&entity_id)
                .is_some_and(|ids| ids.contains(id))
    }

    pub fn register(&mut self, node: AccessibilityNode) {
        let id = node.element_id.clone();
        if self.frame_active {
            self.last_seen.insert(id.clone(), self.generation);
            self.shadow
                .borrow_mut()
                .last_seen
                .insert(id.clone(), self.generation);
        }
        // Components register on every render. When a node's semantic data is
        // unchanged, preserve the existing allocation and map entry rather
        // than replacing it just because the UI frame was rebuilt.
        if self
            .nodes
            .get(&id)
            .is_some_and(|existing| existing == &node)
        {
            return;
        }
        if !self.nodes.contains_key(&id) {
            while !self.frame_active && self.nodes.len() >= MAX_ACCESSIBILITY_TREE_NODES {
                let Some(evicted) = self.order.pop_front() else {
                    break;
                };
                if self.nodes.remove(&evicted).is_some() {
                    self.last_seen.remove(&evicted);
                    self.entity_partitions.retain(|_, ids| {
                        ids.retain(|entry| entry != &evicted);
                        !ids.is_empty()
                    });
                    let mut shadow = self.shadow.borrow_mut();
                    shadow.nodes.remove(&evicted);
                    shadow.last_seen.remove(&evicted);
                    shadow.entity_partitions.retain(|_, ids| {
                        ids.retain(|entry| entry != &evicted);
                        !ids.is_empty()
                    });
                    let mut tracker = self.tracker.borrow_mut();
                    tracker.seen_by_entity.retain(|_, seen| {
                        seen.remove(&evicted);
                        !seen.is_empty()
                    });
                    break;
                }
            }
            self.order.push_back(id.clone());
        }
        self.shadow
            .borrow_mut()
            .nodes
            .insert(id.clone(), node.clone());
        self.nodes.insert(id, node);
    }

    pub fn get(&self, id: &ElementId) -> Option<&AccessibilityNode> {
        self.nodes.get(id)
    }

    pub fn nodes_in_order(&self) -> Vec<&AccessibilityNode> {
        self.order
            .iter()
            .filter_map(|id| self.nodes.get(id))
            .collect()
    }

    pub fn to_bridge_snapshot(&self) -> AccessibilityBridgeSnapshot {
        self.to_bridge_snapshot_for_focused_element(None)
    }

    /// Export an accessibility snapshot with focused state resolved against a
    /// specific GPUI window's current rendered frame.
    pub fn to_bridge_snapshot_for_window(
        &self,
        window: &Window,
        cx: &App,
    ) -> AccessibilityBridgeSnapshot {
        let focused_element = window.focused_element_id(cx);
        self.to_bridge_snapshot_for_focused_element(focused_element.as_ref())
    }

    fn to_bridge_snapshot_for_focused_element(
        &self,
        focused_element: Option<&ElementId>,
    ) -> AccessibilityBridgeSnapshot {
        AccessibilityBridgeSnapshot {
            schema_version: ACCESSIBILITY_BRIDGE_SCHEMA_VERSION,
            report_type: ACCESSIBILITY_BRIDGE_REPORT_TYPE,
            nodes: self
                .nodes_in_order()
                .into_iter()
                .map(|node| {
                    let mut node = AccessibilityBridgeNode::from_node(node);
                    node.focused = focused_element == Some(&node.element_id);
                    node
                })
                .collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

impl Default for AccessibilityTree {
    fn default() -> Self {
        Self::new()
    }
}

/// Stable identity key for an accessibility node.
///
/// Backed by the node's element id, this is the key [`diff_accessibility_nodes`]
/// and [`AccessibilityTree::apply_snapshot`] diff on.
pub fn accessibility_node_key(node: &AccessibilityNode) -> String {
    format!("{:?}", node.element_id)
}

/// Diff two ordered accessibility node lists by stable element identity.
///
/// Returns [`CollectionPatch`] operations (insert/delete/move/update) using
/// the same conventions as [`diff_by_key`]. Identical lists produce no
/// patches, so callers can skip snapshot rebuilds and native bridge exports
/// when nothing changed.
pub fn diff_accessibility_nodes(
    old: &[AccessibilityNode],
    new: &[AccessibilityNode],
) -> Vec<CollectionPatch<String>> {
    // Diff directly by `ElementId` (refcount clone, no `format!("{:?}")` String
    // allocation on every node per frame); format only emitted patch keys.
    diff_by_key(old, new, |node| node.element_id.clone())
        .into_iter()
        .map(|patch| match patch {
            CollectionPatch::Insert { key, index } => CollectionPatch::Insert {
                key: format!("{key:?}"),
                index,
            },
            CollectionPatch::Delete { key, index } => CollectionPatch::Delete {
                key: format!("{key:?}"),
                index,
            },
            CollectionPatch::Move { key, from, to } => CollectionPatch::Move {
                key: format!("{key:?}"),
                from,
                to,
            },
            CollectionPatch::Update { key, index } => CollectionPatch::Update {
                key: format!("{key:?}"),
                index,
            },
        })
        .collect()
}

impl AccessibilityTree {
    /// Replace the tree contents with `next`, diffing instead of rebuilding.
    ///
    /// Computes [`diff_accessibility_nodes`] between the current ordered nodes
    /// and `next`, then applies only the resulting patches: removed nodes are
    /// dropped, new nodes are inserted, survivors keep their order from `next`,
    /// and semantically unchanged nodes reuse their existing allocation. The
    /// patches are returned so callers can forward minimal updates (bridge
    /// snapshots, native adapter payloads) instead of re-exporting the tree.
    pub fn apply_snapshot(&mut self, next: Vec<AccessibilityNode>) -> Vec<CollectionPatch<String>> {
        let current: Vec<AccessibilityNode> = self.nodes_in_order().into_iter().cloned().collect();
        let patches = diff_accessibility_nodes(&current, &next);
        if patches.is_empty() {
            return patches;
        }

        let mut replacement: FxHashMap<ElementId, AccessibilityNode> =
            FxHashMap::with_capacity_and_hasher(next.len(), Default::default());
        let mut order = VecDeque::with_capacity(next.len());
        for node in next {
            let id = node.element_id.clone();
            order.push_back(id.clone());
            match self.nodes.remove(&id) {
                Some(existing) if existing == node => {
                    replacement.insert(id, existing);
                }
                _ => {
                    replacement.insert(id, node);
                }
            }
        }
        self.nodes = replacement;
        self.order = order;
        self.last_seen.retain(|id, _| self.nodes.contains_key(id));
        self.entity_partitions.retain(|_, ids| {
            ids.retain(|id| self.nodes.contains_key(id));
            !ids.is_empty()
        });
        self.tracker.borrow_mut().seen_by_entity.retain(|_, seen| {
            seen.retain(|id, _| self.nodes.contains_key(id));
            !seen.is_empty()
        });
        patches
    }
}

/// Element wrapper that scopes child `RenderOnce` and nested view accessibility
/// registrations to `entity_id` during `Element::request_layout`, sweeping
/// unmounted nodes in that entity partition without disturbing sibling retained
/// `gpui-fast` partitions or dirtying `AccessibilityTree` on unchanged frames.
pub struct AccessibilityScope {
    entity_id: EntityId,
    nodes: SmallVec<[AccessibilityNode; 1]>,
    child: AnyElement,
}

impl AccessibilityScope {
    /// Wrap `child` in an accessibility scope owned by `entity_id`.
    pub fn new(entity_id: EntityId, child: impl IntoElement) -> Self {
        Self {
            entity_id,
            nodes: SmallVec::new(),
            child: child.into_any_element(),
        }
    }

    /// Register a root [`AccessibilityNode`] inside this entity's scope during
    /// `Element::request_layout`.
    pub fn node(mut self, node: AccessibilityNode) -> Self {
        self.nodes.push(node);
        self
    }

    /// Register multiple root [`AccessibilityNode`]s inside this entity's scope
    /// during `Element::request_layout`.
    pub fn nodes(mut self, nodes: impl IntoIterator<Item = AccessibilityNode>) -> Self {
        self.nodes.extend(nodes);
        self
    }
}

impl IntoElement for AccessibilityScope {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

struct EntityScopeGuard {
    tracker: Option<Rc<RefCell<EntitySweepTracker>>>,
    entity_id: EntityId,
}

impl EntityScopeGuard {
    fn disarm(&mut self) {
        self.tracker = None;
    }
}

impl Drop for EntityScopeGuard {
    fn drop(&mut self) {
        if let Some(tracker) = self.tracker.take()
            && let Ok(mut tracker) = tracker.try_borrow_mut()
            && let Some(pos) = tracker
                .entity_stack
                .iter()
                .rposition(|(id, _)| *id == self.entity_id)
        {
            tracker.entity_stack.truncate(pos);
        }
    }
}

impl Element for AccessibilityScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        cx.begin_entity_accessibility_frame(self.entity_id);
        let mut guard = EntityScopeGuard {
            tracker: accessibility_write_shadow(cx)
                .map(|shadow| Rc::clone(&shadow.borrow().tracker)),
            entity_id: self.entity_id,
        };
        for node in self.nodes.drain(..) {
            cx.register_accessible(node);
        }
        let layout_id = self.child.request_layout(window, cx);
        guard.disarm();
        cx.end_entity_accessibility_frame(self.entity_id);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Extension trait for accessibility tree access on App
pub trait AccessibilityExt {
    fn register_accessible(&mut self, node: AccessibilityNode);
    fn accessibility_tree(&self) -> Option<&AccessibilityTree>;
    fn begin_accessibility_frame(&mut self);
    fn end_accessibility_frame(&mut self);
    fn begin_entity_accessibility_frame(&mut self, entity_id: EntityId);
    fn end_entity_accessibility_frame(&mut self, entity_id: EntityId);
    fn register_accessible_for_entity(&mut self, entity_id: EntityId, node: AccessibilityNode);
    fn clear_accessible_entity(&mut self, entity_id: EntityId);
}

impl AccessibilityExt for App {
    fn register_accessible(&mut self, node: AccessibilityNode) {
        // `global_mut` marks the global changed on every call, and
        // `try_global::<AccessibilityTree>()` records a read dependency on the
        // currently rendering view so any later tree mutation invalidates
        // `.cached()` views. Inspect the never-mutated write shadow instead so
        // writers never subscribe to tree updates, and only take `global_mut`
        // when registration actually mutates the tree.
        let Some(shadow) = accessibility_write_shadow(self) else {
            return;
        };
        let (needs, active_entity) = shadow.borrow().prepare_register(&node);
        if needs {
            if let Some(entity_id) = active_entity {
                self.global_mut::<AccessibilityTree>()
                    .register_for_entity(entity_id, node);
            } else {
                self.global_mut::<AccessibilityTree>().register(node);
            }
        }
    }

    fn accessibility_tree(&self) -> Option<&AccessibilityTree> {
        self.try_global::<AccessibilityTree>()
    }

    fn begin_accessibility_frame(&mut self) {
        if accessibility_write_shadow(self).is_some() {
            self.global_mut::<AccessibilityTree>().begin_frame();
        }
    }

    fn end_accessibility_frame(&mut self) {
        let active =
            accessibility_write_shadow(self).is_some_and(|shadow| shadow.borrow().frame_active);
        if active {
            self.global_mut::<AccessibilityTree>().end_frame();
        }
    }

    fn begin_entity_accessibility_frame(&mut self, entity_id: EntityId) {
        if let Some(shadow) = accessibility_write_shadow(self) {
            shadow.borrow().begin_entity_frame(entity_id);
        }
    }

    fn end_entity_accessibility_frame(&mut self, entity_id: EntityId) {
        let stale_generation = accessibility_write_shadow(self)
            .and_then(|shadow| shadow.borrow().check_end_entity_frame(entity_id));
        if let Some(generation) = stale_generation {
            self.global_mut::<AccessibilityTree>()
                .prune_entity_frame(entity_id, generation);
        }
    }

    fn register_accessible_for_entity(&mut self, entity_id: EntityId, node: AccessibilityNode) {
        let needs = accessibility_write_shadow(self).is_some_and(|shadow| {
            shadow
                .borrow()
                .prepare_register_for_entity(entity_id, &node)
        });
        if needs {
            self.global_mut::<AccessibilityTree>()
                .register_for_entity(entity_id, node);
        }
    }

    fn clear_accessible_entity(&mut self, entity_id: EntityId) {
        let Some(shadow) = accessibility_write_shadow(self) else {
            return;
        };
        let has_partition = {
            let shadow = shadow.borrow();
            shadow.clear_entity_tracker(entity_id);
            shadow.has_entity_partition(entity_id)
        };
        if has_partition {
            self.global_mut::<AccessibilityTree>()
                .clear_entity(entity_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ACCESSIBILITY_ADAPTER_REPORT_TYPE, ACCESSIBILITY_ADAPTER_SCHEMA_VERSION,
        ACCESSIBILITY_BRIDGE_REPORT_TYPE, ACCESSIBILITY_BRIDGE_SCHEMA_VERSION,
        ACCESSIBILITY_READINESS_REPORT_TYPE, ACCESSIBILITY_READINESS_SCHEMA_VERSION,
        AccessibilityNode, AccessibilityReadinessStatus, AccessibilityTree, AriaLive, AriaProps,
        AriaRole, AriaState, NativeAccessibilityAction, NativeAccessibilityAdapterError,
        NativeAccessibilityTarget, accessibility_node_key, accessibility_readiness_entries,
        accessibility_readiness_report, diff_accessibility_nodes,
    };
    use crate::collection_diff::CollectionPatch;
    use gpui::ElementId;

    #[test]
    fn aria_names_are_stable_for_bridge_adapters() {
        assert_eq!(AriaRole::Button.as_str(), "button");
        assert_eq!(AriaRole::Alertdialog.as_str(), "alertdialog");
        assert_eq!(AriaRole::Columnheader.as_str(), "columnheader");
        assert_eq!(AriaRole::Radio.as_str(), "radio");
        assert_eq!(AriaRole::Radiogroup.as_str(), "radiogroup");
        assert_eq!(
            AriaState::Checked(true).bridge_name_value(),
            ("checked", Some(true))
        );
        assert_eq!(AriaState::Mixed.bridge_name_value(), ("mixed", None));
        assert_eq!(AriaState::Modal.bridge_name_value(), ("modal", None));
        assert_eq!(AriaLive::Assertive.as_str(), "assertive");
    }

    #[test]
    fn ui_kit_roles_map_to_native_accesskit_roles() {
        assert_eq!(AriaRole::Button.native_role(), Some(gpui::Role::Button));
        assert_eq!(AriaRole::Checkbox.native_role(), Some(gpui::Role::CheckBox));
        assert_eq!(AriaRole::Textbox.native_role(), Some(gpui::Role::TextInput));
        assert_eq!(AriaRole::Combobox.native_role(), Some(gpui::Role::ComboBox));
        assert_eq!(
            AriaRole::Progressbar.native_role(),
            Some(gpui::Role::ProgressIndicator)
        );
        assert_eq!(AriaRole::Slider.native_role(), Some(gpui::Role::Slider));
        assert_eq!(AriaRole::Radio.native_role(), Some(gpui::Role::RadioButton));
        assert_eq!(
            AriaRole::Radiogroup.native_role(),
            Some(gpui::Role::RadioGroup)
        );
        assert_eq!(AriaRole::Tablist.native_role(), Some(gpui::Role::TabList));
        assert_eq!(AriaRole::None.native_role(), None);
        assert_eq!(AriaRole::Separator.native_role(), None);
    }

    #[test]
    fn native_accesskit_bridge_readiness_is_component_tested_but_screen_reader_qa_is_pending() {
        let entries = accessibility_readiness_entries();
        let native = entries
            .iter()
            .find(|entry| entry.id == "gpui-accesskit-element-bridge")
            .expect("GPUI AccessKit bridge readiness row");
        assert_eq!(native.status, AccessibilityReadinessStatus::ComponentTested);

        let screen_reader = entries
            .iter()
            .find(|entry| entry.id == "cross-platform-screen-reader-qa")
            .expect("screen-reader QA readiness row");
        assert_eq!(
            screen_reader.status,
            AccessibilityReadinessStatus::PlatformQaPending
        );
    }

    #[test]
    fn needs_register_tracks_changes_and_frame_sightings() {
        let node = || AccessibilityNode {
            element_id: ElementId::Name("volume".into()),
            label: "Volume".into(),
            props: AriaProps::with_role(AriaRole::Slider),
        };
        let mut tree = AccessibilityTree::new();
        assert!(tree.needs_register(&node()), "new node must register");
        tree.register(node());
        assert!(
            !tree.needs_register(&node()),
            "re-registering the same node outside a frame must be skippable"
        );

        tree.begin_frame();
        assert!(
            tree.needs_register(&node()),
            "first sighting in a frame must register for last_seen"
        );
        tree.register(node());
        assert!(
            !tree.needs_register(&node()),
            "second sighting in the same frame must be skippable"
        );
        tree.end_frame();

        let changed = AccessibilityNode {
            label: "Gain".into(),
            ..node()
        };
        assert!(tree.needs_register(&changed), "changed node must register");
    }

    #[test]
    fn accessibility_tree_exports_ordered_bridge_snapshot() {
        let mut tree = AccessibilityTree::new();
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("volume".into()),
            label: "Volume".into(),
            props: AriaProps::with_role(AriaRole::Slider)
                .description("Playback volume")
                .state(AriaState::Disabled)
                .value_range(75.0, 0.0, 100.0)
                .value_text("75%"),
        });
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("status".into()),
            label: "Saved".into(),
            props: AriaProps::with_role(AriaRole::Status).live(AriaLive::Polite),
        });

        let snapshot = tree.to_bridge_snapshot();

        assert_eq!(snapshot.schema_version, ACCESSIBILITY_BRIDGE_SCHEMA_VERSION);
        assert_eq!(snapshot.report_type, ACCESSIBILITY_BRIDGE_REPORT_TYPE);
        assert_eq!(snapshot.nodes.len(), 2);
        assert_eq!(snapshot.nodes[0].role, AriaRole::Slider);
        assert_eq!(snapshot.nodes[0].role_name, "slider");
        assert_eq!(snapshot.nodes[0].label.as_ref(), "Volume");
        assert_eq!(
            snapshot.nodes[0]
                .description
                .as_ref()
                .map(std::convert::AsRef::as_ref),
            Some("Playback volume")
        );
        assert_eq!(snapshot.nodes[0].states[0].name, "disabled");
        assert_eq!(snapshot.nodes[0].value.now, Some(75.0));
        assert_eq!(
            snapshot.nodes[0]
                .value
                .text
                .as_ref()
                .map(std::convert::AsRef::as_ref),
            Some("75%")
        );
        assert_eq!(snapshot.nodes[1].live, Some("polite"));
    }

    #[test]
    fn bridge_snapshot_reports_missing_accessible_names() {
        let mut tree = AccessibilityTree::new();
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("icon-only".into()),
            label: "".into(),
            props: AriaProps::with_role(AriaRole::Button),
        });
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("divider".into()),
            label: "".into(),
            props: AriaProps::with_role(AriaRole::Separator),
        });

        let snapshot = tree.to_bridge_snapshot();
        let blocking: Vec<_> = snapshot.blocking_entries().collect();

        assert_eq!(blocking.len(), 1);
        assert_eq!(blocking[0].role, AriaRole::Button);
        assert!(!snapshot.all_nodes_named());
    }

    #[test]
    fn bridge_snapshot_markdown_names_payload_shape() {
        let mut tree = AccessibilityTree::new();
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("ok".into()),
            label: "OK | Confirm".into(),
            props: AriaProps::with_role(AriaRole::Button).state(AriaState::Pressed(false)),
        });

        let markdown = tree.to_bridge_snapshot().to_markdown_table();

        assert!(markdown.contains("gpui-ui-kit-accessibility-bridge"));
        assert!(markdown.contains("schema_version: 1"));
        assert!(markdown.contains("`button`"));
        assert!(markdown.contains("OK \\| Confirm"));
        assert!(markdown.contains("pressed=false"));
    }

    #[test]
    fn bridge_snapshot_exports_native_adapter_payload() {
        let mut tree = AccessibilityTree::new();
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("volume".into()),
            label: "Volume".into(),
            props: AriaProps::with_role(AriaRole::Slider)
                .description("Playback volume")
                .value_range(75.0, 0.0, 100.0)
                .value_text("75%"),
        });
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("filters".into()),
            label: "Filters".into(),
            props: AriaProps::with_role(AriaRole::Combobox).state(AriaState::Expanded(false)),
        });
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("status".into()),
            label: "Saved".into(),
            props: AriaProps::with_role(AriaRole::Status).live(AriaLive::Polite),
        });

        let payload = tree
            .to_bridge_snapshot()
            .to_native_adapter_payload("macos-voiceover", NativeAccessibilityTarget::Macos)
            .expect("valid native adapter payload");

        assert_eq!(payload.schema_version, ACCESSIBILITY_ADAPTER_SCHEMA_VERSION);
        assert_eq!(payload.report_type, ACCESSIBILITY_ADAPTER_REPORT_TYPE);
        assert_eq!(payload.adapter_id.as_ref(), "macos-voiceover");
        assert_eq!(payload.target.as_str(), "macos");
        assert_eq!(payload.nodes.len(), 3);

        let slider = &payload.nodes[0];
        assert_eq!(slider.index, 0);
        assert!(slider.element_key.contains("volume"));
        assert_eq!(slider.role_name, "slider");
        assert!(slider.focusable);
        assert_eq!(slider.value.now, Some(75.0));
        assert!(slider.actions.contains(&NativeAccessibilityAction::Focus));
        assert!(
            slider
                .actions
                .contains(&NativeAccessibilityAction::SetValue)
        );
        assert!(
            slider
                .actions
                .contains(&NativeAccessibilityAction::Increment)
        );
        assert!(
            slider
                .actions
                .contains(&NativeAccessibilityAction::Decrement)
        );

        let combobox = &payload.nodes[1];
        assert!(
            combobox
                .actions
                .contains(&NativeAccessibilityAction::Expand)
        );
        assert!(
            !combobox
                .actions
                .contains(&NativeAccessibilityAction::Collapse)
        );

        let status = &payload.nodes[2];
        assert!(!status.focusable);
        assert!(status.actions.is_empty());
        assert_eq!(status.live, Some("polite"));
    }

    #[test]
    fn native_targets_preserve_tree_order_states_values_and_action_parity() {
        let mut tree = AccessibilityTree::new();
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("gain".into()),
            label: "Gain مستوى".into(),
            props: AriaProps::with_role(AriaRole::Slider)
                .state(AriaState::Disabled)
                .value_range(-6.0, -24.0, 12.0)
                .value_text("−6 dB"),
        });
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("details".into()),
            label: "פרטים Details".into(),
            props: AriaProps::with_role(AriaRole::Button).state(AriaState::Expanded(true)),
        });
        let snapshot = tree.to_bridge_snapshot();
        let targets = [
            NativeAccessibilityTarget::Macos,
            NativeAccessibilityTarget::Windows,
            NativeAccessibilityTarget::Linux,
            NativeAccessibilityTarget::Ios,
            NativeAccessibilityTarget::Android,
        ];
        let reference = snapshot
            .to_native_adapter_payload("reference", targets[0])
            .unwrap();
        for target in targets {
            let payload = snapshot
                .to_native_adapter_payload(target.as_str(), target)
                .unwrap();
            assert_eq!(
                payload.nodes,
                reference.nodes,
                "{} adapter drift",
                target.as_str()
            );
            assert_eq!(payload.action_labels(), reference.action_labels());
        }
    }

    #[test]
    fn native_adapter_payload_rejects_bad_release_inputs() {
        let mut tree = AccessibilityTree::new();
        tree.register(AccessibilityNode {
            element_id: ElementId::Name("icon-only".into()),
            label: "".into(),
            props: AriaProps::with_role(AriaRole::Button),
        });
        let snapshot = tree.to_bridge_snapshot();

        assert_eq!(
            snapshot
                .to_native_adapter_payload(" ", NativeAccessibilityTarget::Test)
                .expect_err("empty adapter id is invalid"),
            NativeAccessibilityAdapterError::EmptyAdapterId
        );

        let error = snapshot
            .to_native_adapter_payload("test-adapter", NativeAccessibilityTarget::Test)
            .expect_err("unnamed button blocks native adapter export");

        match error {
            NativeAccessibilityAdapterError::MissingAccessibleNames(nodes) => {
                assert_eq!(nodes.len(), 1);
                assert!(nodes[0].contains("icon-only"));
            }
            NativeAccessibilityAdapterError::EmptyAdapterId => {
                panic!("expected unnamed-node error");
            }
        }
    }

    #[test]
    fn accessibility_readiness_report_has_stable_contract() {
        let report = accessibility_readiness_report();

        assert_eq!(
            report.schema_version,
            ACCESSIBILITY_READINESS_SCHEMA_VERSION
        );
        assert_eq!(report.report_type, ACCESSIBILITY_READINESS_REPORT_TYPE);
        assert_eq!(report.reviewed_on, "2026-12-28");
        assert!(!report.entries.is_empty());
        assert!(!report.all_release_ready());
    }

    #[test]
    fn accessibility_readiness_report_has_unique_rows() {
        let mut ids = std::collections::BTreeSet::new();

        for entry in accessibility_readiness_entries() {
            assert!(
                ids.insert(entry.id),
                "duplicate accessibility readiness row {}",
                entry.id
            );
            assert!(!entry.surface.is_empty());
            assert!(!entry.status.as_str().is_empty());
            assert!(!entry.evidence.is_empty());
            assert!(!entry.release_requirement.is_empty());
        }
    }

    #[test]
    fn accessibility_readiness_report_separates_snapshot_from_native_gates() {
        let report = accessibility_readiness_report();
        let entries = accessibility_readiness_entries();

        assert!(entries.iter().any(|entry| {
            entry.id == "bridge-snapshot"
                && entry.status == AccessibilityReadinessStatus::ComponentTested
        }));
        assert!(entries.iter().any(|entry| {
            entry.id == "native-host-adapter"
                && entry.status == AccessibilityReadinessStatus::ComponentTested
        }));
        assert!(entries.iter().any(|entry| {
            entry.id == "cross-platform-screen-reader-qa"
                && entry.status == AccessibilityReadinessStatus::PlatformQaPending
        }));

        let blocking = report
            .blocking_entries()
            .map(|entry| entry.id)
            .collect::<Vec<_>>();
        assert!(!blocking.contains(&"aria-metadata"));
        assert!(!blocking.contains(&"bridge-snapshot"));
        assert!(!blocking.contains(&"native-host-adapter"));
        assert!(blocking.contains(&"cross-platform-screen-reader-qa"));
    }

    #[test]
    fn accessibility_readiness_markdown_names_remaining_screen_reader_blocker() {
        let markdown = accessibility_readiness_report().to_markdown_table();

        assert!(markdown.contains(ACCESSIBILITY_READINESS_REPORT_TYPE));
        assert!(markdown.contains("Platform-neutral bridge snapshot"));
        assert!(markdown.contains("Host/native adapter payload"));
        assert!(markdown.contains("component-tested"));
        assert!(markdown.contains("platform-qa-pending"));
        assert!(markdown.contains("VoiceOver"));
    }

    #[test]
    fn diff_reports_insert_delete_move_and_update_by_element_id() {
        let node = |id: &'static str, label: &'static str| AccessibilityNode {
            element_id: ElementId::Name(id.into()),
            label: label.into(),
            props: AriaProps::with_role(AriaRole::Button),
        };
        let old = vec![node("a", "A"), node("b", "B"), node("c", "C")];
        let new = vec![node("b", "B2"), node("d", "D"), node("a", "A")];

        assert!(!accessibility_node_key(&old[0]).is_empty());

        let patches = diff_accessibility_nodes(&old, &new);
        let key = |id: &str| format!("{:?}", ElementId::Name(id.into()));

        assert!(patches.contains(&CollectionPatch::Delete {
            key: key("c"),
            index: 2,
        }));
        assert!(patches.contains(&CollectionPatch::Insert {
            key: key("d"),
            index: 1,
        }));
        assert!(patches.contains(&CollectionPatch::Move {
            key: key("b"),
            from: 1,
            to: 0,
        }));
        assert!(patches.contains(&CollectionPatch::Update {
            key: key("b"),
            index: 0,
        }));
        assert!(diff_accessibility_nodes(&old, &old).is_empty());
    }

    #[test]
    fn apply_snapshot_applies_only_patches_and_keeps_order() {
        let node = |id: &'static str| AccessibilityNode {
            element_id: ElementId::Name(id.into()),
            label: id.into(),
            props: AriaProps::with_role(AriaRole::Button),
        };
        let mut tree = AccessibilityTree::new();
        let initial = tree.apply_snapshot(vec![node("first"), node("second")]);
        assert_eq!(tree.len(), 2);
        assert!(
            initial
                .iter()
                .any(|patch| matches!(patch, CollectionPatch::Insert { .. }))
        );

        // Identical snapshot: no patches, tree untouched.
        let noop = tree.apply_snapshot(vec![node("first"), node("second")]);
        assert!(noop.is_empty());
        assert_eq!(tree.len(), 2);

        // Reorder + content update + removal + insert in one snapshot.
        let updated = AccessibilityNode {
            element_id: ElementId::Name("second".into()),
            label: "Second!".into(),
            props: AriaProps::with_role(AriaRole::Button),
        };
        let patches = tree.apply_snapshot(vec![updated, node("third")]);
        assert!(
            patches
                .iter()
                .any(|patch| matches!(patch, CollectionPatch::Delete { .. }))
        );
        assert!(
            patches
                .iter()
                .any(|patch| matches!(patch, CollectionPatch::Insert { .. }))
        );

        assert_eq!(tree.len(), 2);
        assert!(tree.get(&ElementId::Name("first".into())).is_none());
        let ordered: Vec<_> = tree
            .nodes_in_order()
            .iter()
            .map(|node| node.label.as_ref().to_string())
            .collect();
        assert_eq!(ordered, vec!["Second!".to_string(), "third".to_string()]);
    }

    #[test]
    fn frame_lifecycle_removes_unmounted_nodes_and_preserves_order() {
        let node = |id: &'static str| AccessibilityNode {
            element_id: ElementId::Name(id.into()),
            label: id.into(),
            props: AriaProps::with_role(AriaRole::Button),
        };
        let mut tree = AccessibilityTree::new();

        tree.begin_frame();
        tree.register(node("first"));
        tree.register(node("second"));
        tree.end_frame();
        assert_eq!(tree.len(), 2);

        tree.begin_frame();
        tree.register(node("second"));
        tree.end_frame();

        assert_eq!(tree.len(), 1);
        assert!(tree.get(&ElementId::Name("first".into())).is_none());
        assert_eq!(tree.nodes_in_order()[0].label.as_ref(), "second");
    }

    #[gpui::test]
    fn entity_partitions_prunes_stale_and_evicted_ids(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext;

        let entity_frame = cx.new(|_| ()).entity_id();
        let entity_evict = cx.new(|_| ()).entity_id();
        let node = |id: &'static str| AccessibilityNode {
            element_id: ElementId::Name(id.into()),
            label: id.into(),
            props: AriaProps::with_role(AriaRole::Button),
        };

        let mut tree = AccessibilityTree::new();
        tree.begin_frame();
        tree.register_for_entity(entity_frame, node("keep"));
        tree.register_for_entity(entity_frame, node("stale"));
        tree.end_frame();
        assert_eq!(
            tree.entity_partitions.get(&entity_frame).map(Vec::len),
            Some(2)
        );

        tree.begin_frame();
        tree.register_for_entity(entity_frame, node("keep"));
        tree.end_frame();
        assert_eq!(
            tree.entity_partitions.get(&entity_frame).map(Vec::as_slice),
            Some(&[ElementId::Name("keep".into())][..])
        );

        tree.begin_frame();
        tree.end_frame();
        assert!(
            !tree.entity_partitions.contains_key(&entity_frame),
            "empty entity partition must be removed after end_frame"
        );

        let mut capped_tree = AccessibilityTree::new();
        capped_tree.register_for_entity(entity_evict, node("victim"));
        assert!(capped_tree.entity_partitions.contains_key(&entity_evict));

        for i in 0..super::MAX_ACCESSIBILITY_TREE_NODES {
            capped_tree.register(AccessibilityNode {
                element_id: ElementId::Name(format!("fill-{i}").into()),
                label: "fill".into(),
                props: AriaProps::with_role(AriaRole::Button),
            });
        }

        assert!(
            capped_tree.get(&ElementId::Name("victim".into())).is_none(),
            "oldest node must be evicted once capacity is exceeded"
        );
        assert!(
            !capped_tree.entity_partitions.contains_key(&entity_evict),
            "FIFO eviction must prune evicted IDs from entity_partitions"
        );
    }

    #[gpui::test]
    fn entity_frame_sweeps_unmounted_nodes_and_preserves_sibling_partitions(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::AppContext;

        let entity_a = cx.new(|_| ()).entity_id();
        let entity_b = cx.new(|_| ()).entity_id();
        let node = |id: &'static str| AccessibilityNode {
            element_id: ElementId::Name(id.into()),
            label: id.into(),
            props: AriaProps::with_role(AriaRole::Button),
        };

        let mut tree = AccessibilityTree::new();
        tree.begin_entity_frame(entity_a);
        tree.register_for_entity(entity_a, node("a-keep"));
        tree.register_for_entity(entity_a, node("a-stale"));
        tree.end_entity_frame(entity_a);

        tree.begin_entity_frame(entity_b);
        tree.register_for_entity(entity_b, node("b-retained"));
        tree.end_entity_frame(entity_b);

        assert_eq!(tree.len(), 3);

        // Steady-state frame for entity_a: prepare_register reports needs=false
        // and check_end_entity_frame reports no stale nodes.
        tree.begin_entity_frame(entity_a);
        assert!(!tree.prepare_register_for_entity(entity_a, &node("a-keep")));
        assert!(!tree.prepare_register_for_entity(entity_a, &node("a-stale")));
        assert_eq!(tree.check_end_entity_frame(entity_a), None);

        // Re-render entity_a without "a-stale": only "a-stale" is pruned;
        // sibling entity_b's partition remains untouched.
        tree.begin_entity_frame(entity_a);
        assert!(!tree.prepare_register_for_entity(entity_a, &node("a-keep")));
        tree.end_entity_frame(entity_a);

        assert!(tree.get(&ElementId::Name("a-keep".into())).is_some());
        assert!(tree.get(&ElementId::Name("a-stale".into())).is_none());
        assert!(tree.get(&ElementId::Name("b-retained".into())).is_some());
        assert_eq!(tree.len(), 2);

        // Clearing entity_b drops its partition immediately while keeping entity_a.
        tree.clear_entity(entity_b);
        assert!(tree.get(&ElementId::Name("b-retained".into())).is_none());
        assert!(tree.get(&ElementId::Name("a-keep".into())).is_some());
        assert_eq!(tree.len(), 1);
    }

    #[gpui::test]
    async fn accessibility_scope_sweeps_unmounted_and_skips_steady_state_global_mut(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::{AccessibilityExt, AccessibilityScope};
        use gpui::prelude::*;
        use gpui::{AppContext, Context, Entity, Render, VisualTestContext, Window, div};
        use std::cell::Cell;
        use std::rc::Rc;

        struct ChildHost;
        impl Render for ChildHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                AccessibilityScope::new(cx.entity_id(), div().id("child-root")).node(
                    AccessibilityNode {
                        element_id: ElementId::Name("retained-child-node".into()),
                        label: "Child".into(),
                        props: AriaProps::with_role(AriaRole::Button),
                    },
                )
            }
        }

        struct ParentHost {
            show_extra: bool,
            child: Option<Entity<ChildHost>>,
        }
        impl Render for ParentHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut root = div().id("parent-root");
                if let Some(child) = &self.child {
                    root = root.child(child.clone());
                }
                let mut scope =
                    AccessibilityScope::new(cx.entity_id(), root).node(AccessibilityNode {
                        element_id: ElementId::Name("keep-node".into()),
                        label: "Keep".into(),
                        props: AriaProps::with_role(AriaRole::Button),
                    });
                if self.show_extra {
                    scope = scope.node(AccessibilityNode {
                        element_id: ElementId::Name("extra-node".into()),
                        label: "Extra".into(),
                        props: AriaProps::with_role(AriaRole::Button),
                    });
                }
                scope
            }
        }

        let mutations = Rc::new(Cell::new(0usize));
        let child = cx.new(|cx| {
            let id = cx.entity_id();
            cx.on_release(move |_, cx| {
                cx.clear_accessible_entity(id);
            })
            .detach();
            ChildHost
        });
        let child_id = child.entity_id();

        let window = cx.add_window(|_, cx| {
            cx.set_global(AccessibilityTree::new());
            let mutations_observer = mutations.clone();
            cx.observe_global::<AccessibilityTree>(move |_, _| {
                mutations_observer.set(mutations_observer.get() + 1);
            })
            .detach();
            let id = cx.entity_id();
            cx.on_release(move |_, cx| {
                cx.clear_accessible_entity(id);
            })
            .detach();
            ParentHost {
                show_extra: true,
                child: Some(child),
            }
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();

        vcx.update(|_, app| {
            let tree = app.accessibility_tree().expect("AccessibilityTree global");
            assert!(tree.get(&ElementId::Name("keep-node".into())).is_some());
            assert!(tree.get(&ElementId::Name("extra-node".into())).is_some());
            assert!(
                tree.get(&ElementId::Name("retained-child-node".into()))
                    .is_some()
            );
            assert!(tree.has_entity_partition(child_id));
        });

        // Steady-state re-render with unchanged nodes must NOT trigger global_mut.
        mutations.set(0);
        window
            .update(&mut vcx, |_, _, cx| {
                cx.notify();
            })
            .expect("update parent");
        vcx.run_until_parked();
        assert_eq!(
            mutations.get(),
            0,
            "steady-state entity render must not trigger global_mut::<AccessibilityTree>()"
        );

        // Unmounting "extra-node" sweeps only "extra-node" while keeping
        // retained ChildHost's node intact.
        window
            .update(&mut vcx, |host, _, cx| {
                host.show_extra = false;
                cx.notify();
            })
            .expect("hide extra");
        vcx.run_until_parked();

        vcx.update(|_, app| {
            let tree = app.accessibility_tree().expect("AccessibilityTree global");
            assert!(tree.get(&ElementId::Name("keep-node".into())).is_some());
            assert!(tree.get(&ElementId::Name("extra-node".into())).is_none());
            assert!(
                tree.get(&ElementId::Name("retained-child-node".into()))
                    .is_some()
            );
        });

        // Dropping ChildHost clears its entity partition via on_release.
        // In GPUI test mode, the redraw that releases `rendered_frame`'s last
        // `Rebuild` reference runs inside `flush_effects`, so one empty app
        // update flushes `release_dropped_entities()`.
        window
            .update(&mut vcx, |host, _, cx| {
                host.child = None;
                cx.notify();
            })
            .expect("drop child");
        vcx.run_until_parked();
        vcx.update(|_, _| {});

        vcx.update(|_, app| {
            let tree = app.accessibility_tree().expect("AccessibilityTree global");
            assert!(tree.get(&ElementId::Name("keep-node".into())).is_some());
            assert!(
                tree.get(&ElementId::Name("retained-child-node".into()))
                    .is_none()
            );
            assert!(!tree.has_entity_partition(child_id));
        });
    }

    #[gpui::test]
    fn entity_scope_guard_pops_entity_stack_on_panic_unwind(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext;

        let entity_id = cx.new(|_| ()).entity_id();
        let tree = AccessibilityTree::new();
        tree.begin_entity_frame(entity_id);
        let guard = super::EntityScopeGuard {
            tracker: Some(std::rc::Rc::clone(&tree.tracker)),
            entity_id,
        };
        assert_eq!(tree.tracker.borrow().entity_stack.len(), 1);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = guard;
            panic!("simulated request_layout panic");
        }));
        assert!(result.is_err());
        assert!(
            tree.tracker.borrow().entity_stack.is_empty(),
            "EntityScopeGuard must pop entity_stack when unwinding from request_layout"
        );
    }
}
