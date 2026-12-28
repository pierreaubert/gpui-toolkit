//! Integration tests for `AccessibilityScope`, `AccessibilityExt`, `TabsEntity`,
//! and `gpui-fast` retained entity partition lifecycles.

use gpui::prelude::*;
use gpui::{
    AppContext, Context, ElementId, Entity, Render, RenderOnce, TestAppContext, VisualTestContext,
    Window, div, px,
};
use gpui_design::DesignSystemState;
use gpui_ui_kit::accessibility::{
    AccessibilityExt, AccessibilityNode, AccessibilityScope, AccessibilityTree, AriaProps, AriaRole,
};
use gpui_ui_kit::i18n::I18nState;
use gpui_ui_kit::tabs::{TabItem, Tabs};
use gpui_ui_kit::theme::{ThemeState, ThemeVariant};
use std::cell::Cell;
use std::rc::Rc;

#[derive(gpui::IntoElement)]
struct EphemeralWidget {
    id: &'static str,
    label: &'static str,
}

impl RenderOnce for EphemeralWidget {
    fn render(self, _window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        cx.register_accessible(AccessibilityNode {
            element_id: ElementId::Name(self.id.into()),
            label: self.label.into(),
            props: AriaProps::with_role(AriaRole::Button),
        });
        div().id(self.id)
    }
}

struct CachedRetainedPanel {
    render_count: Rc<Cell<usize>>,
}

impl Render for CachedRetainedPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);
        AccessibilityScope::new(
            cx.entity_id(),
            div()
                .id("cached-panel-root")
                .size_full()
                .child(EphemeralWidget {
                    id: "cached-panel-action",
                    label: "Cached Action",
                }),
        )
    }
}

struct LifecycleRoot {
    active_tab: usize,
    cached_panel: Option<Entity<CachedRetainedPanel>>,
}

impl Render for LifecycleRoot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut container = div().id("lifecycle-root").w(px(640.0)).h(px(480.0)).child(
            Tabs::new("lifecycle-tabs")
                .aria_label("Navigation tabs")
                .tabs(vec![
                    TabItem::new("tab-0", "First"),
                    TabItem::new("tab-1", "Second"),
                ])
                .selected_index(self.active_tab),
        );

        if self.active_tab == 0 {
            container = container.child(EphemeralWidget {
                id: "tab-0-button",
                label: "Tab Zero Button",
            });
        } else {
            container = container.child(EphemeralWidget {
                id: "tab-1-button",
                label: "Tab One Button",
            });
        }

        if let Some(panel) = &self.cached_panel {
            container = container.child(
                panel
                    .clone()
                    .cached(gpui::StyleRefinement::default().w(px(200.0)).h(px(100.0))),
            );
        }

        AccessibilityScope::new(cx.entity_id(), container)
    }
}

#[gpui::test]
async fn retained_cached_child_keeps_nodes_while_parent_tab_switch_and_entity_drop_sweep(
    cx: &mut TestAppContext,
) {
    let cached_renders = Rc::new(Cell::new(0usize));
    let mutations = Rc::new(Cell::new(0usize));

    let cached_panel = cx.new(|cx| {
        let id = cx.entity_id();
        cx.on_release(move |_, cx| {
            cx.clear_accessible_entity(id);
        })
        .detach();
        CachedRetainedPanel {
            render_count: cached_renders.clone(),
        }
    });

    let window = cx.add_window(|_, cx| {
        cx.set_global(ThemeState::with_variant(ThemeVariant::Dark));
        cx.set_global(DesignSystemState::new());
        cx.set_global(I18nState::new());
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

        LifecycleRoot {
            active_tab: 0,
            cached_panel: Some(cached_panel),
        }
    });

    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    vcx.update(|_, app| {
        let tree = app.accessibility_tree().expect("AccessibilityTree global");
        assert!(
            tree.get(&ElementId::Name("lifecycle-tabs".into()))
                .is_some()
        );
        assert!(tree.get(&ElementId::Name("tab-0-button".into())).is_some());
        assert!(tree.get(&ElementId::Name("tab-1-button".into())).is_none());
        assert!(
            tree.get(&ElementId::Name("cached-panel-action".into()))
                .is_some()
        );
    });
    assert_eq!(cached_renders.get(), 1);

    // Steady-state parent redraw must not mutate AccessibilityTree.
    mutations.set(0);
    window
        .update(&mut vcx, |_, _, cx| cx.notify())
        .expect("steady-state notify");
    vcx.run_until_parked();
    assert_eq!(
        mutations.get(),
        0,
        "unchanged steady-state frame must skip global_mut::<AccessibilityTree>()"
    );

    // Switch tab: "tab-0-button" unmounts and sweeps, "tab-1-button" mounts,
    // and the unchanged `.cached()` panel is NOT re-rendered yet keeps its node.
    window
        .update(&mut vcx, |root, _, cx| {
            root.active_tab = 1;
            cx.notify();
        })
        .expect("switch tab");
    vcx.run_until_parked();

    assert_eq!(
        cached_renders.get(),
        1,
        "cached child view must stay retained across parent tab switch"
    );
    vcx.update(|_, app| {
        let tree = app.accessibility_tree().expect("AccessibilityTree global");
        assert!(tree.get(&ElementId::Name("tab-0-button".into())).is_none());
        assert!(tree.get(&ElementId::Name("tab-1-button".into())).is_some());
        assert!(
            tree.get(&ElementId::Name("cached-panel-action".into()))
                .is_some(),
            "cached child partition must remain intact when parent re-renders"
        );
        assert!(
            tree.get(&ElementId::Name("lifecycle-tabs".into()))
                .is_some()
        );
    });

    // Drop the cached panel entity: `on_release` sweeps "cached-panel-action".
    // In GPUI test mode, the redraw that releases `rendered_frame`'s last
    // `Rebuild` reference runs inside `flush_effects`, so one empty app
    // update flushes `release_dropped_entities()`.
    window
        .update(&mut vcx, |root, _, cx| {
            root.cached_panel = None;
            cx.notify();
        })
        .expect("drop cached panel");
    vcx.run_until_parked();
    vcx.update(|_, _| {});

    vcx.update(|_, app| {
        let tree = app.accessibility_tree().expect("AccessibilityTree global");
        assert!(
            tree.get(&ElementId::Name("cached-panel-action".into()))
                .is_none(),
            "releasing cached panel entity must sweep its accessibility node"
        );
        assert!(tree.get(&ElementId::Name("tab-1-button".into())).is_some());
    });
}
