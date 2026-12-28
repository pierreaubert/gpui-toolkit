//! Tests for the Python host's committed application state.

// Rust guideline compliant 2026-10-09

use super::python_table_rows::TableRows;
use super::{
    BoundedRequestSet, HostChromeMode, PresentationStore, PythonAppIr, PythonIrShowcase,
    compute_scene2d_layout_reserves, is_allowed_external_url,
};
use gpui_design::DesignSystem;
use gpui_python_runtime::mesh_frames::{MeshDtype, MeshFrame, MeshFrameKind};
use gpui_python_runtime::session::{Patch, PatchOp, PythonMessage, ResourceDescriptor};
use gpui_python_runtime::ui_ir::{AppChromeMode, UiNode};
use serde_json::json;
use std::collections::HashMap;
use std::rc::Rc;

fn first_table_rows(showcase: &mut PythonIrShowcase) -> Rc<TableRows> {
    let app = showcase.app.take().unwrap();
    let UiNode::Table(node) = &app.sections[0].content else {
        panic!("fixture must contain a table");
    };
    let rows = showcase.retained_table_rows(node, 0, node.rows.len().max(node.typed_rows.len()));
    showcase.app = Some(app);
    rows
}

#[::core::prelude::v1::test]
fn json_snapshot_tracks_committed_apps_and_rejected_patches() {
    let app: PythonAppIr = serde_json::from_value(json!({
        "title": "Test",
        "sections": [{
            "id": "main",
            "label": "Main",
            "content": {"kind": "table", "id": "table", "rows": [["initial"]]}
        }]
    }))
    .unwrap();
    let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
    showcase.current_section = "main".into();
    showcase.apply_snapshot_message(app);
    assert_eq!(
        showcase.app_value,
        showcase
            .app
            .as_ref()
            .map(|app| serde_json::to_value(app).unwrap())
    );

    showcase.apply_patch_message(Patch {
        revision: 1,
        request_id: None,
        ops: vec![PatchOp::Replace {
            id: "table".into(),
            node: json!({"kind": "table", "id": "table", "rows": [["updated"]]}),
        }],
    });
    assert_eq!(showcase.session_state.revision(), 1);
    let committed = showcase.app_value.clone();
    assert_eq!(
        committed,
        showcase
            .app
            .as_ref()
            .map(|app| serde_json::to_value(app).unwrap())
    );
    assert_eq!(
        committed.as_ref().unwrap()["sections"][0]["content"]["rows"][0][0],
        "updated"
    );

    showcase.apply_patch_message(Patch {
        revision: 2,
        request_id: None,
        ops: vec![PatchOp::Set {
            id: "table".into(),
            property: "unknown_property".into(),
            value: json!(true),
        }],
    });
    assert_eq!(showcase.session_state.revision(), 1);
    assert_eq!(showcase.app_value, committed);
    assert_eq!(
        showcase.app_value,
        showcase
            .app
            .as_ref()
            .map(|app| serde_json::to_value(app).unwrap())
    );
}

#[::core::prelude::v1::test]
fn table_rows_follow_successful_patches_and_snapshots() {
    let app: PythonAppIr = serde_json::from_value(json!({
        "title": "Test",
        "sections": [{
            "id": "main",
            "label": "Main",
            "content": {"kind": "table", "id": "table", "rows": [["initial"]]}
        }]
    }))
    .unwrap();
    let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
    showcase.current_section = "main".into();
    showcase.apply_snapshot_message(app.clone());
    let first = first_table_rows(&mut showcase);
    let next_frame = first_table_rows(&mut showcase);
    assert!(Rc::ptr_eq(&first, &next_frame));
    assert_eq!(
        first.row(0),
        Some(("row-0".into(), vec![json!("initial")], false))
    );

    showcase.apply_patch_message(Patch {
        revision: 1,
        request_id: None,
        ops: vec![PatchOp::Set {
            id: "table".into(),
            property: "rows".into(),
            value: json!([["patched"]]),
        }],
    });
    let patched = first_table_rows(&mut showcase);
    assert_eq!(
        patched.row(0),
        Some(("row-0".into(), vec![json!("patched")], false))
    );
    assert_eq!(
        first.row(0),
        Some(("row-0".into(), vec![json!("initial")], false))
    );

    showcase.apply_snapshot_message(app);
    let replaced = first_table_rows(&mut showcase);
    assert_eq!(
        replaced.row(0),
        Some(("row-0".into(), vec![json!("initial")], false))
    );
}

#[::core::prelude::v1::test]
fn selected_typed_row_changes_after_a_patch() {
    let app: PythonAppIr = serde_json::from_value(json!({
        "title": "Test",
        "sections": [{
            "id": "main",
            "label": "Main",
            "content": {
                "kind": "table", "id": "table", "selected_row": "a",
                "typed_rows": [
                    {"id": "a", "cells": ["first"]},
                    {"id": "b", "cells": ["second"]}
                ]
            }
        }]
    }))
    .unwrap();
    let mut showcase = PythonIrShowcase::new_empty(PresentationStore::open());
    showcase.current_section = "main".into();
    showcase.apply_snapshot_message(app);
    let initial = first_table_rows(&mut showcase);
    assert_eq!(initial.selected_index(), Some(0));
    assert!(initial.row(0).unwrap().2);

    showcase.apply_patch_message(Patch {
        revision: 1,
        request_id: None,
        ops: vec![PatchOp::Set {
            id: "table".into(),
            property: "selected_row".into(),
            value: json!("b"),
        }],
    });
    let updated = first_table_rows(&mut showcase);
    assert_eq!(updated.selected_index(), Some(1));
    assert!(!updated.row(0).unwrap().2);
    assert!(updated.row(1).unwrap().2);
}

#[::core::prelude::v1::test]
fn table_cell_cache_bounds_entries_and_updates_in_place() {
    let mut cache = super::TableCellCache::new(3);
    let first = cache.get_or_insert((0, 0), "alpha");
    assert_eq!(first.as_ref(), "alpha");
    let hit = cache.get_or_insert((0, 0), "alpha");
    assert_eq!(hit.as_ref(), "alpha");
    assert_eq!(cache.len(), 1);

    let updated = cache.get_or_insert((0, 0), "beta");
    assert_eq!(updated.as_ref(), "beta");
    assert_eq!(cache.len(), 1);

    cache.get_or_insert((0, 1), "c1");
    cache.get_or_insert((0, 2), "c2");
    cache.get_or_insert((0, 3), "c3");
    cache.get_or_insert((0, 4), "c4");
    assert_eq!(cache.len(), 3);
}

#[::core::prelude::v1::test]
fn bounded_superseded_request_set_evicts_oldest_entries() {
    let mut set = BoundedRequestSet::new(3);
    set.insert("r1".into());
    set.insert("r2".into());
    set.insert("r3".into());
    set.insert("r4".into());
    assert_eq!(set.len(), 3);
    assert!(!set.contains("r1"));
    assert!(set.contains("r2"));
    assert!(set.contains("r4"));
    assert!(set.remove("r2"));
    assert!(!set.remove("r2"));
    assert_eq!(set.len(), 2);
}

#[::core::prelude::v1::test]
fn open_url_validator_enforces_scheme_and_control_char_rules() {
    for allowed in [
        "http://example.com",
        "https://example.com/path?q=1",
        "HTTPS://EXAMPLE.COM/UPPER",
        "mailto:user@example.com",
    ] {
        assert!(
            is_allowed_external_url(allowed),
            "expected URL to be allowed: {allowed:?}"
        );
    }
    for rejected in [
        "",
        "http://",
        "https://",
        "mailto:",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ftp://example.com/file",
        "https://example.com/\nfoo",
        "https://example.com/\rfoo",
        "https://example.com/\0foo",
        "https://example.com/\x7ffoo",
        " https://example.com",
    ] {
        assert!(
            !is_allowed_external_url(rejected),
            "expected URL to be rejected: {rejected:?}"
        );
    }
}

#[::core::prelude::v1::test]
fn retained_table_rows_rebuilds_when_slice_bounds_change() {
    let app: PythonAppIr = serde_json::from_value(json!({
        "title": "Test",
        "sections": [{
            "id": "main",
            "label": "Main",
            "content": {
                "kind": "table",
                "id": "table",
                "rows": [["r0"], ["r1"], ["r2"]]
            }
        }]
    }))
    .unwrap();
    let mut showcase = PythonIrShowcase::new_empty(PresentationStore::in_memory());
    showcase.current_section = "main".into();
    showcase.apply_snapshot_message(app);

    let committed = showcase.app.take().unwrap();
    let UiNode::Table(node) = &committed.sections[0].content else {
        panic!("expected table node");
    };
    let slice_a = showcase.retained_table_rows(node, 0, 2);
    let slice_a_again = showcase.retained_table_rows(node, 0, 2);
    assert!(Rc::ptr_eq(&slice_a, &slice_a_again));
    assert_eq!(slice_a.row(0), Some(("row-0".into(), vec![json!("r0")], false)));

    let slice_b = showcase.retained_table_rows(node, 1, 2);
    assert!(!Rc::ptr_eq(&slice_a, &slice_b));
    assert_eq!(slice_b.row(0), Some(("row-1".into(), vec![json!("r1")], false)));
    showcase.app = Some(committed);
}

#[::core::prelude::v1::test]
fn apply_direct_message_propagates_mesh_and_drop_errors() {
    let mut showcase = PythonIrShowcase::new_empty(PresentationStore::in_memory());
    showcase.apply_direct_message(PythonMessage::MeshFrame(MeshFrame {
        resource_id: "mesh".into(),
        generation: 0,
        sequence: 0,
        chunk_count: 1,
        kind: MeshFrameKind::Geometry,
        dtype: MeshDtype::F32LE,
        shape: vec![3],
        checksum: 0,
        payload: vec![0; 12],
    }));
    assert!(
        showcase.load_error().is_some(),
        "invalid mesh frame must record load_error"
    );

    showcase.clear_load_error();
    showcase.apply_direct_message(PythonMessage::ResourceDescriptor(ResourceDescriptor {
        schema_version: 2,
        resource_id: "events".into(),
        generation: 2,
        resource_kind: "dataset".into(),
        schema_fingerprint: None,
        schema: vec![],
        column_types: HashMap::new(),
        shape: vec![],
        dtype: None,
        byte_length: None,
    }));
    assert!(showcase.load_error().is_none());

    showcase.apply_direct_message(PythonMessage::DropResource {
        resource_id: "events".into(),
        generation: 1,
    });
    assert!(
        showcase.load_error().is_some(),
        "stale drop_resource must record load_error"
    );
}

#[::core::prelude::v1::test]
fn standalone_host_chrome_omits_reserves_for_single_page_and_chrome_none() {
    let ds = DesignSystem::neutral();
    let single_auto: PythonAppIr = serde_json::from_value(json!({
        "title": "Single Auto",
        "sections": [{
            "id": "main",
            "label": "Main",
            "content": {"kind": "text", "text": "hello"}
        }]
    }))
    .unwrap();
    let single_reserves =
        compute_scene2d_layout_reserves(HostChromeMode::StandaloneHost, &single_auto, 1240.0, &ds);
    assert!(!single_reserves.show_navigation);
    assert_eq!(single_reserves.desktop_sidebar_reserve, 0.0);
    assert_eq!(single_reserves.navigation_reserve, 0.0);
    assert_eq!(single_reserves.section_heading_reserve, 0.0);

    let showcase_single =
        compute_scene2d_layout_reserves(HostChromeMode::Showcase, &single_auto, 1240.0, &ds);
    assert!(showcase_single.show_navigation);
    assert!(showcase_single.desktop_sidebar_reserve > 0.0);
    assert!(showcase_single.section_heading_reserve > 0.0);

    let multi_auto: PythonAppIr = serde_json::from_value(json!({
        "title": "Multi Auto",
        "sections": [
            {"id": "a", "label": "A", "content": {"kind": "text", "text": "A"}},
            {"id": "b", "label": "B", "content": {"kind": "text", "text": "B"}}
        ]
    }))
    .unwrap();
    let multi_reserves =
        compute_scene2d_layout_reserves(HostChromeMode::StandaloneHost, &multi_auto, 1240.0, &ds);
    assert!(multi_reserves.show_navigation);
    assert!(multi_reserves.desktop_sidebar_reserve > 0.0);

    let multi_compact =
        compute_scene2d_layout_reserves(HostChromeMode::StandaloneHost, &multi_auto, 600.0, &ds);
    assert!(multi_compact.show_navigation);
    assert!(multi_compact.compact_navigation);
    assert_eq!(multi_compact.desktop_sidebar_reserve, 0.0);
    assert!(multi_compact.navigation_reserve > 0.0);

    let mut multi_none = multi_auto;
    multi_none.chrome = Some(AppChromeMode::None);
    let none_reserves =
        compute_scene2d_layout_reserves(HostChromeMode::StandaloneHost, &multi_none, 1240.0, &ds);
    assert!(!none_reserves.show_navigation);
    assert_eq!(none_reserves.desktop_sidebar_reserve, 0.0);
    assert_eq!(none_reserves.navigation_reserve, 0.0);
    assert_eq!(none_reserves.section_heading_reserve, 0.0);

    let mut single_sidebar = single_auto;
    single_sidebar.chrome = Some(AppChromeMode::Sidebar);
    let forced_sidebar = compute_scene2d_layout_reserves(
        HostChromeMode::StandaloneHost,
        &single_sidebar,
        1240.0,
        &ds,
    );
    assert!(forced_sidebar.show_navigation);
    assert!(forced_sidebar.desktop_sidebar_reserve > 0.0);

    let embedded_reserves = compute_scene2d_layout_reserves(
        HostChromeMode::ChromelessEmbedded,
        &single_sidebar,
        1240.0,
        &ds,
    );
    assert!(!embedded_reserves.show_navigation);
    assert_eq!(embedded_reserves.desktop_sidebar_reserve, 0.0);
}

#[::core::prelude::v1::test]
fn untouched_table_rows_rc_is_preserved_across_patches_and_rollbacks() {
    fn table_rows_by_id(showcase: &mut PythonIrShowcase, table_id: &str) -> Rc<TableRows> {
        let app = showcase.app.take().unwrap();
        let Some(UiNode::Table(node)) = app.find_node(table_id) else {
            panic!("missing table {table_id:?}");
        };
        let rows =
            showcase.retained_table_rows(node, 0, node.rows.len().max(node.typed_rows.len()));
        showcase.app = Some(app);
        rows
    }

    let app: PythonAppIr = serde_json::from_value(json!({
        "title": "Multi-table Cache",
        "sections": [{
            "id": "main",
            "label": "Main",
            "content": {
                "kind": "vstack",
                "id": "root",
                "children": [
                    {"kind": "text", "id": "label", "text": "initial"},
                    {"kind": "table", "id": "t1", "rows": [["r1-a"]]},
                    {"kind": "table", "id": "t2", "rows": [["r2-a"]]}
                ]
            }
        }]
    }))
    .unwrap();
    let mut showcase = PythonIrShowcase::new_empty(PresentationStore::in_memory());
    showcase.current_section = "main".into();
    showcase.apply_snapshot_message(app);

    let t1_initial = table_rows_by_id(&mut showcase, "t1");
    let t2_initial = table_rows_by_id(&mut showcase, "t2");

    // Patching label + t1 must rebuild t1 while preserving t2's Rc cache.
    showcase.apply_patch_message(Patch {
        revision: 1,
        request_id: None,
        ops: vec![
            PatchOp::Set {
                id: "label".into(),
                property: "text".into(),
                value: json!("updated"),
            },
            PatchOp::Set {
                id: "t1".into(),
                property: "rows".into(),
                value: json!([["r1-b"]]),
            },
        ],
    });
    assert_eq!(showcase.session_state.revision(), 1);
    let t1_after_set = table_rows_by_id(&mut showcase, "t1");
    let t2_after_set = table_rows_by_id(&mut showcase, "t2");
    assert!(!Rc::ptr_eq(&t1_initial, &t1_after_set));
    assert!(
        Rc::ptr_eq(&t2_initial, &t2_after_set),
        "untouched named table t2 must keep its cached Rc<TableRows>"
    );
    assert_eq!(
        t1_after_set.row(0),
        Some(("row-0".into(), vec![json!("r1-b")], false))
    );

    // Inserting siblings into the enclosing vstack reallocates the Vec,
    // yet ID-keyed table t2 keeps its cached Rc<TableRows>.
    showcase.apply_patch_message(Patch {
        revision: 2,
        request_id: None,
        ops: vec![
            PatchOp::Remove { id: "t1".into() },
            PatchOp::Insert {
                parent_id: "root".into(),
                index: 1,
                node: json!({"kind": "table", "id": "t1", "rows": [["r1-c"]]}),
            },
        ],
    });
    assert_eq!(showcase.session_state.revision(), 2);
    let t1_after_replace = table_rows_by_id(&mut showcase, "t1");
    let t2_after_replace = table_rows_by_id(&mut showcase, "t2");
    assert!(!Rc::ptr_eq(&t1_after_set, &t1_after_replace));
    assert!(Rc::ptr_eq(&t2_initial, &t2_after_replace));
    assert_eq!(
        t1_after_replace.row(0),
        Some(("row-0".into(), vec![json!("r1-c")], false))
    );
    assert_eq!(
        showcase.app_value,
        showcase
            .app
            .as_ref()
            .map(|app| serde_json::to_value(app).unwrap())
    );

    // Failed patch touching t2 rolls back IR, app_value, and preserves t2's Rc.
    let committed_app = showcase.app.clone();
    let committed_value = showcase.app_value.clone();
    showcase.apply_patch_message(Patch {
        revision: 3,
        request_id: None,
        ops: vec![
            PatchOp::Set {
                id: "t2".into(),
                property: "rows".into(),
                value: json!([["should-rollback"]]),
            },
            PatchOp::Set {
                id: "missing".into(),
                property: "text".into(),
                value: json!("boom"),
            },
        ],
    });
    assert_eq!(showcase.session_state.revision(), 2);
    assert_eq!(showcase.app, committed_app);
    assert_eq!(showcase.app_value, committed_value);
    let t2_after_rollback = table_rows_by_id(&mut showcase, "t2");
    assert!(Rc::ptr_eq(&t2_initial, &t2_after_rollback));
}
