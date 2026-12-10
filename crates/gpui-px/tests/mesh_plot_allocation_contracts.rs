//! Allocation and retained-state contracts for `MeshPlot` hot paths.

use d3rs::mesh::{
    CoordinateAxis, ScalarAssociation, ScalarField, TriGridIndex, TriangleMesh, project_2d,
};
use gpui_profiler::{AllocProbe, AllocationBudget};
use gpui_px::mesh_plot::{MeshPlotPick, MeshPlotState, pick_2d};
use std::hint::black_box;
use std::sync::Arc;

#[cfg(feature = "gpu-3d")]
use d3rs::gpu3d::Camera3D;
#[cfg(feature = "gpu-3d")]
use d3rs::mesh::{MeshBvh, RevolveSpec, revolve, revolve_field};
#[cfg(feature = "gpu-3d")]
use gpui_px::mesh_plot::picking3d::{pick_3d_with_bvh, pick_revolved_3d_with_bvh};

fn skip_instrumented_runs() -> bool {
    std::env::var_os("CARGO_LLVM_COV").is_some()
}

// All allocation probes must run through the single test below. The profiler
// observes the process-wide allocator, so separate libtest workers can add
// their own thread-start allocations after a helper resets its baseline.
fn hover_replacement_after_warmup_is_allocation_free() {
    if skip_instrumented_runs() {
        return;
    }
    let mut state = MeshPlotState::new(0.0, 1.0, 0.0, 1.0);
    let pick = MeshPlotPick {
        plot_id: Arc::from("plot"),
        mesh_id: Arc::from("mesh"),
        cell_index: 3,
        cell_id: Some(42),
        nearest_vertex_index: Some(1),
        vertex_id: Some(7),
        world_position: [0.25, 0.5, 0.0],
        displayed_value: Some(2.5),
        field_id: Some(Arc::from("field")),
    };
    state.set_hover(Some(pick.clone()));
    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        state.set_hover(Some(pick.clone()));
        black_box(state.hover.as_ref());
    }
    // The profiler/runtime lazily initializes up to four tiny bookkeeping
    // allocations in this integration process; the 1,000 hover replacements
    // themselves must remain flat beyond that bounded constant.
    AllocationBudget::new("mesh-plot-hover-replace-1000x", 4, 512)
        .assert_contains(probe.sample("mesh-plot-hover-replace-1000x"));
}

fn navigation_after_warmup_does_not_grow_zoom_history_or_allocate() {
    if skip_instrumented_runs() {
        return;
    }

    let mut state = MeshPlotState::new(0.0, 1.0, 0.0, 1.0);
    state.set_viewport_without_history(0.1, 0.9, 0.1, 0.9);
    assert_eq!(state.interaction.zoom_level(), 0);

    let mut probe = AllocProbe::new();
    probe.reset();
    for index in 0..1_000 {
        let offset = f64::from(index % 10) * 0.001;
        state.set_viewport_without_history(0.1 + offset, 0.9 + offset, 0.1, 0.9);
        black_box(state.interaction.x_domain());
    }

    AllocationBudget::zero("mesh-plot-navigation-after-warmup")
        .assert_contains(probe.sample("mesh-plot-navigation-after-warmup"));
    assert_eq!(state.interaction.zoom_level(), 0);
}

fn alternating_field_updates_reuse_retained_capacity_and_preserve_state() {
    if skip_instrumented_runs() {
        return;
    }

    const VALUES: usize = 100_000;
    let values_a = vec![0.25f32; VALUES];
    let values_b = vec![0.75f32; VALUES];
    let mut state = MeshPlotState::new(0.0, 1.0, 0.0, 1.0);
    state.reserve_field_capacity(VALUES);
    state.replace_field_values(1, &values_a);
    let retained_len = state.field_values().len();
    assert_eq!(retained_len, VALUES);
    let geometry_revision = state.geometry_revision;
    let viewport = state.interaction.x_domain();

    // Exercise both retained payloads through a complete replacement cycle
    // before measuring. This absorbs allocator-specific first-use effects
    // while the measured path below must remain allocation-free.
    for revision in 2..=1_001 {
        let values = if revision % 2 == 0 {
            &values_b
        } else {
            &values_a
        };
        state.replace_field_values(revision, values);
    }

    let mut probe = AllocProbe::new();
    probe.reset();
    for revision in 1_002..=2_001 {
        let values = if revision % 2 == 0 {
            &values_b
        } else {
            &values_a
        };
        state.replace_field_values(revision, values);
        black_box(state.field_values());
    }

    AllocationBudget::zero("mesh-plot-field-replace-1000x")
        .assert_contains(probe.sample("mesh-plot-field-replace-1000x"));
    assert_eq!(state.field_values().len(), retained_len);
    assert_eq!(state.geometry_revision, geometry_revision);
    assert_eq!(state.interaction.x_domain(), viewport);
    assert!(state.selection.is_none());
}

fn field_replacement_preserves_zoom_and_a_real_selection() {
    let mesh = TriangleMesh {
        id: "square".into(),
        positions: Arc::from([
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]),
        triangles: Arc::from([[0, 1, 2], [0, 2, 3]]),
        vertex_ids: None,
        cell_ids: None,
    };
    let positions = mesh
        .positions
        .iter()
        .map(|&point| project_2d(CoordinateAxis::X, CoordinateAxis::Y, point))
        .collect::<Vec<_>>();
    let index = TriGridIndex::build(&positions, &mesh.triangles);
    let field = ScalarField {
        id: "pressure".into(),
        label: "Pressure".into(),
        unit: None,
        values: Arc::from([0.0, 1.0, 2.0, 1.0]),
        association: ScalarAssociation::Vertex,
        valid: None,
    };
    let pick = pick_2d(
        &mesh,
        Some(&field),
        &index,
        CoordinateAxis::X,
        CoordinateAxis::Y,
        [0.4, 0.3],
        "plot",
    )
    .unwrap();

    let mut state = MeshPlotState::new(0.0, 1.0, 0.0, 1.0);
    state.interaction.zoom_around_pixel(40.0, 30.0, 1.5);
    state.selection = Some(pick);
    let viewport = (state.interaction.x_domain(), state.interaction.y_domain());
    let geometry_revision = state.geometry_revision;
    state.replace_field_values(2, &[4.0, 5.0, 6.0, 7.0]);

    assert_eq!(state.geometry_revision, geometry_revision);
    assert_eq!(
        (state.interaction.x_domain(), state.interaction.y_domain()),
        viewport
    );
    assert!(state.selection.is_some());
}

#[cfg(feature = "gpu-3d")]
fn retained_3d_picking_reuses_the_bvh_and_stable_plot_id_without_allocating() {
    if skip_instrumented_runs() {
        return;
    }
    let mesh = TriangleMesh {
        id: "surface".into(),
        positions: Arc::from([
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ]),
        triangles: Arc::from([[0, 1, 2], [0, 2, 3]]),
        vertex_ids: None,
        cell_ids: None,
    };
    let field = ScalarField {
        id: "height".into(),
        label: "Height".into(),
        unit: None,
        values: Arc::from([0.0, 1.0, 2.0, 1.0]),
        association: ScalarAssociation::Vertex,
        valid: None,
    };
    let bvh = MeshBvh::try_build(&mesh).expect("valid fixture mesh");
    let camera = Camera3D::default().with_position(glam::Vec3::new(0.0, 0.0, 3.0));
    let plot_id: Arc<str> = Arc::from("retained-plot");
    assert!(
        pick_3d_with_bvh(
            &mesh,
            Some(&field),
            &bvh,
            &camera,
            [50.0, 50.0],
            [100.0, 100.0],
            plot_id.clone(),
        )
        .is_some()
    );
    // Settle debug/runtime one-time state before measuring the steady-state
    // retained picker contract.
    for _ in 0..1_000 {
        black_box(bvh.ray_cast([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]));
    }

    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        black_box(bvh.ray_cast([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]));
    }
    AllocationBudget::zero("mesh-plot-retained-3d-bvh-query-1000x")
        .assert_contains(probe.sample("mesh-plot-retained-3d-bvh-query-1000x"));

    probe.reset();
    for _ in 0..1_000 {
        black_box(pick_3d_with_bvh(
            &mesh,
            Some(&field),
            &bvh,
            &camera,
            [50.0, 50.0],
            [100.0, 100.0],
            plot_id.clone(),
        ));
    }
    AllocationBudget::zero("mesh-plot-retained-3d-pick-1000x")
        .assert_contains(probe.sample("mesh-plot-retained-3d-pick-1000x"));
}

#[cfg(feature = "gpu-3d")]
fn retained_revolved_picking_reuses_derived_geometry_and_source_ids_without_allocating() {
    if skip_instrumented_runs() {
        return;
    }
    let profile = TriangleMesh {
        id: "profile".into(),
        positions: Arc::from([[0.0, 0.0, -1.0], [1.0, 0.0, -1.0], [1.0, 0.0, 1.0]]),
        triangles: Arc::from([[0, 1, 2]]),
        vertex_ids: Some(Arc::from([10, 20, 30])),
        cell_ids: Some(Arc::from([40])),
    };
    let source_field = ScalarField {
        id: "pressure".into(),
        label: "Pressure".into(),
        unit: None,
        values: Arc::from([0.0, 1.0, 2.0]),
        association: ScalarAssociation::Vertex,
        valid: None,
    };
    let revolved = revolve(&profile, &RevolveSpec::default()).expect("valid profile");
    let derived_field = ScalarField {
        values: revolve_field(&source_field, &revolved).into(),
        ..source_field.clone()
    };
    let bvh = MeshBvh::try_build(&revolved.mesh).expect("valid revolved mesh");
    let camera = Camera3D::default().with_position(glam::Vec3::new(0.0, 0.0, 3.0));
    let plot_id: Arc<str> = Arc::from("retained-revolve");
    let pick = pick_revolved_3d_with_bvh(
        &profile,
        &revolved,
        Some(&derived_field),
        &bvh,
        Some(source_field.id.clone()),
        &camera,
        [50.0, 50.0],
        [100.0, 100.0],
        plot_id.clone(),
    )
    .expect("center ray intersects the retained revolution surface");
    assert_eq!(pick.cell_id, Some(40));
    assert!(matches!(pick.vertex_id, Some(10 | 20 | 30)));

    for _ in 0..1_000 {
        black_box(pick_revolved_3d_with_bvh(
            &profile,
            &revolved,
            Some(&derived_field),
            &bvh,
            Some(source_field.id.clone()),
            &camera,
            [50.0, 50.0],
            [100.0, 100.0],
            plot_id.clone(),
        ));
    }
    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..1_000 {
        black_box(pick_revolved_3d_with_bvh(
            &profile,
            &revolved,
            Some(&derived_field),
            &bvh,
            Some(source_field.id.clone()),
            &camera,
            [50.0, 50.0],
            [100.0, 100.0],
            plot_id.clone(),
        ));
    }
    AllocationBudget::zero("mesh-plot-retained-revolved-pick-1000x")
        .assert_contains(probe.sample("mesh-plot-retained-revolved-pick-1000x"));
}

#[test]
fn mesh_plot_hot_paths_keep_their_retained_allocation_contracts() {
    hover_replacement_after_warmup_is_allocation_free();
    navigation_after_warmup_does_not_grow_zoom_history_or_allocate();
    alternating_field_updates_reuse_retained_capacity_and_preserve_state();
    field_replacement_preserves_zoom_and_a_real_selection();

    #[cfg(feature = "gpu-3d")]
    retained_3d_picking_reuses_the_bvh_and_stable_plot_id_without_allocating();
    #[cfg(feature = "gpu-3d")]
    retained_revolved_picking_reuses_derived_geometry_and_source_ids_without_allocating();
}
