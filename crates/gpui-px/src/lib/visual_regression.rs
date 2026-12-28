//! Visual regression capture inventory for gpui-px release QA.

use std::collections::{BTreeSet, HashSet};

/// Schema version for [`ChartVisualRegressionManifest`].
pub const CHART_VISUAL_REGRESSION_SCHEMA_VERSION: u32 = 1;

/// Stable report type identifier for [`ChartVisualRegressionManifest`].
pub const CHART_VISUAL_REGRESSION_REPORT_TYPE: &str = "gpui-px-visual-regression-manifest";

/// Theme/color scheme expected for a chart visual capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChartVisualColorScheme {
    Light,
    Dark,
    HighContrast,
}

impl ChartVisualColorScheme {
    /// Stable label used in capture ids and artifact paths.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::HighContrast => "high_contrast",
        }
    }
}

/// Viewport preset expected for a chart visual capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartVisualViewport {
    pub id: &'static str,
    pub label: &'static str,
    pub width: u32,
    pub height: u32,
    pub scale_factor: u32,
}

/// One chart story that should be captured by visual regression CI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartVisualStory {
    pub id: &'static str,
    pub label: &'static str,
    pub chart_family: &'static str,
    pub scenario: &'static str,
    pub release_focus: &'static str,
}

/// One deterministic chart screenshot capture expected by release QA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartVisualCapture {
    pub id: String,
    pub story_id: &'static str,
    pub story_label: &'static str,
    pub chart_family: &'static str,
    pub scenario: &'static str,
    pub viewport_id: &'static str,
    pub viewport_label: &'static str,
    pub width: u32,
    pub height: u32,
    pub scale_factor: u32,
    pub color_scheme: ChartVisualColorScheme,
    pub release_focus: &'static str,
    pub baseline_path: String,
    pub actual_path: String,
    pub diff_path: String,
}

/// Versioned chart screenshot manifest for visual regression tooling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartVisualRegressionManifest {
    pub schema_version: u32,
    pub report_type: &'static str,
    pub crate_name: &'static str,
    pub crate_version: &'static str,
    pub stories: &'static [ChartVisualStory],
    pub viewports: &'static [ChartVisualViewport],
    pub color_schemes: &'static [ChartVisualColorScheme],
    pub captures: Vec<ChartVisualCapture>,
}

impl ChartVisualRegressionManifest {
    /// Total number of generated captures.
    pub fn capture_count(&self) -> usize {
        self.captures.len()
    }

    /// Number of captures implied by stories, viewports, and color schemes.
    pub fn expected_capture_count(&self) -> usize {
        self.stories.len() * self.viewports.len() * self.color_schemes.len()
    }

    /// Return true when every generated capture id is unique.
    pub fn validate_unique_capture_ids(&self) -> bool {
        let mut ids = HashSet::new();
        self.captures
            .iter()
            .all(|capture| ids.insert(capture.id.as_str()))
    }

    /// Chart families covered by the manifest.
    pub fn chart_families(&self) -> BTreeSet<&'static str> {
        self.stories
            .iter()
            .map(|story| story.chart_family)
            .collect()
    }

    /// Return generated captures for a chart family.
    pub fn captures_for_family(&self, chart_family: &str) -> Vec<&ChartVisualCapture> {
        self.captures
            .iter()
            .filter(|capture| capture.chart_family == chart_family)
            .collect()
    }

    /// Render the manifest as Markdown for release artifacts.
    pub fn to_markdown_table(&self) -> String {
        let mut output = String::from("# gpui-px Visual Regression Manifest\n\n");
        output.push_str(&format!(
            "- schema_version: {}\n- report_type: `{}`\n- crate: `{}` {}\n- stories: {}\n- viewports: {}\n- color_schemes: {}\n- captures: {}\n\n",
            self.schema_version,
            self.report_type,
            self.crate_name,
            self.crate_version,
            self.stories.len(),
            self.viewports.len(),
            self.color_schemes.len(),
            self.capture_count(),
        ));
        output.push_str("| capture | chart family | scenario | viewport | scheme | baseline | actual | diff | focus |\n");
        output.push_str("| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
        for capture in &self.captures {
            output.push_str(&format!(
                "| `{}` | {} | {} | {} {}x{}@{}x | {} | `{}` | `{}` | `{}` | {} |\n",
                capture.id,
                capture.chart_family,
                capture.scenario,
                capture.viewport_label,
                capture.width,
                capture.height,
                capture.scale_factor,
                capture.color_scheme.as_str(),
                capture.baseline_path,
                capture.actual_path,
                capture.diff_path,
                capture.release_focus,
            ));
        }
        output
    }
}

/// Return the current chart visual regression capture manifest.
pub fn chart_visual_regression_manifest() -> ChartVisualRegressionManifest {
    let mut captures = Vec::with_capacity(
        CHART_VISUAL_STORIES.len()
            * CHART_VISUAL_VIEWPORTS.len()
            * CHART_VISUAL_COLOR_SCHEMES.len(),
    );

    for story in CHART_VISUAL_STORIES {
        for viewport in CHART_VISUAL_VIEWPORTS {
            for &scheme in CHART_VISUAL_COLOR_SCHEMES {
                let capture_id = format!("{}__{}__{}", story.id, viewport.id, scheme.as_str());
                captures.push(ChartVisualCapture {
                    id: capture_id,
                    story_id: story.id,
                    story_label: story.label,
                    chart_family: story.chart_family,
                    scenario: story.scenario,
                    viewport_id: viewport.id,
                    viewport_label: viewport.label,
                    width: viewport.width,
                    height: viewport.height,
                    scale_factor: viewport.scale_factor,
                    color_scheme: scheme,
                    release_focus: story.release_focus,
                    baseline_path: artifact_path("baseline", story.id, viewport.id, scheme),
                    actual_path: artifact_path("actual", story.id, viewport.id, scheme),
                    diff_path: artifact_path("diff", story.id, viewport.id, scheme),
                });
            }
        }
    }

    ChartVisualRegressionManifest {
        schema_version: CHART_VISUAL_REGRESSION_SCHEMA_VERSION,
        report_type: CHART_VISUAL_REGRESSION_REPORT_TYPE,
        crate_name: env!("CARGO_PKG_NAME"),
        crate_version: env!("CARGO_PKG_VERSION"),
        stories: CHART_VISUAL_STORIES,
        viewports: CHART_VISUAL_VIEWPORTS,
        color_schemes: CHART_VISUAL_COLOR_SCHEMES,
        captures,
    }
}

/// Return the static chart visual regression stories.
pub const fn chart_visual_stories() -> &'static [ChartVisualStory] {
    CHART_VISUAL_STORIES
}

pub const CHART_VISUAL_VIEWPORTS: &[ChartVisualViewport] = &[
    ChartVisualViewport {
        id: "dashboard-wide",
        label: "Dashboard wide",
        width: 1280,
        height: 760,
        scale_factor: 2,
    },
    ChartVisualViewport {
        id: "panel-compact",
        label: "Panel compact",
        width: 720,
        height: 520,
        scale_factor: 2,
    },
    ChartVisualViewport {
        id: "mobile-card",
        label: "Mobile card",
        width: 390,
        height: 640,
        scale_factor: 3,
    },
];

pub const CHART_VISUAL_COLOR_SCHEMES: &[ChartVisualColorScheme] = &[
    ChartVisualColorScheme::Light,
    ChartVisualColorScheme::Dark,
    ChartVisualColorScheme::HighContrast,
];

pub const CHART_VISUAL_STORIES: &[ChartVisualStory] = &[
    ChartVisualStory {
        id: "px.scatter",
        label: "Scatter plot",
        chart_family: "scatter",
        scenario: "multi-point correlation with visible outliers",
        release_focus: "point radius, opacity, axis labels, hover target density, and legend spacing",
    },
    ChartVisualStory {
        id: "px.line",
        label: "Line chart",
        chart_family: "line",
        scenario: "multi-series time or frequency response",
        release_focus: "stroke joins, point markers, hidden series, secondary axis, and legend state",
    },
    ChartVisualStory {
        id: "px.bar",
        label: "Bar chart",
        chart_family: "bar",
        scenario: "grouped categorical comparison",
        release_focus: "bar grouping, category label fit, zero line, border radius, and legend colors",
    },
    ChartVisualStory {
        id: "px.area",
        label: "Area chart",
        chart_family: "area",
        scenario: "filled trend with explicit baseline",
        release_focus: "closed area path, baseline position, fill opacity, and line contrast",
    },
    ChartVisualStory {
        id: "px.pie-donut",
        label: "Pie and donut",
        chart_family: "pie/donut",
        scenario: "sorted slices with labels and donut hole",
        release_focus: "slice arcs, label collision risk, legend colors, padding, and center hole",
    },
    ChartVisualStory {
        id: "px.heatmap",
        label: "Heatmap",
        chart_family: "heatmap",
        scenario: "matrix color scale with explicit ranges",
        release_focus: "cell alignment, color-scale continuity, axis ticks, and colorbar legibility",
    },
    ChartVisualStory {
        id: "px.boxplot",
        label: "Box plot",
        chart_family: "boxplot",
        scenario: "distribution with whiskers and outliers",
        release_focus: "quartile box, median line, whisker caps, outlier dots, and category spacing",
    },
    ChartVisualStory {
        id: "px.treemap",
        label: "Treemap",
        chart_family: "treemap",
        scenario: "hierarchical rectangular tiling",
        release_focus: "tiling stability, category colors, label clipping, and nested boundaries",
    },
    ChartVisualStory {
        id: "px.isoline",
        label: "Isoline",
        chart_family: "isoline",
        scenario: "contour-line scalar field",
        release_focus: "path smoothing, level spacing, stroke contrast, and axis scaling",
    },
    ChartVisualStory {
        id: "px.contour",
        label: "Contour",
        chart_family: "contour",
        scenario: "filled contour bands",
        release_focus: "band ordering, fill opacity, threshold labels, and color-scale continuity",
    },
    ChartVisualStory {
        id: "px.surface3d",
        label: "Surface 3D",
        chart_family: "optional surface3d",
        scenario: "projected 3D surface mesh",
        release_focus: "projection framing, wireframe visibility, colorbar, z-range, and fallback messaging",
    },
    ChartVisualStory {
        id: "px.mesh_plot",
        label: "Unstructured Mesh Plot",
        chart_family: "mesh_plot",
        scenario: "triangle mesh with scalar fill, contours, wireframe, and selection",
        release_focus: "equal aspect, masked values, contour tie-breaks, wireframe contrast, and toolbar sizing",
    },
    ChartVisualStory {
        id: "px.histogram",
        label: "Histogram",
        chart_family: "histogram",
        scenario: "binned distribution with density normalization",
        release_focus: "bin edges, bar spacing, axis ticks, and normalization labels",
    },
    ChartVisualStory {
        id: "px.violin",
        label: "Violin plot",
        chart_family: "violin",
        scenario: "mirrored kernel density violins across categories",
        release_focus: "smooth KDE lobes, inner quartile markers, and category spacing",
    },
    ChartVisualStory {
        id: "px.ridgeline",
        label: "Ridgeline plot",
        chart_family: "ridgeline",
        scenario: "overlapping stacked density curves",
        release_focus: "z-order overlap, fill opacity, baseline stroke, and y-labels",
    },
    ChartVisualStory {
        id: "px.hexbin",
        label: "Hexbin plot",
        chart_family: "hexbin",
        scenario: "hexagonal spatial aggregation with count color scale",
        release_focus: "hex tiling geometry, color ramp contrast, and radius scaling",
    },
    ChartVisualStory {
        id: "px.density_contour",
        label: "Density contour",
        chart_family: "density_contour",
        scenario: "2D KDE contour rings over scattered samples",
        release_focus: "kernel bandwidth smoothness, threshold levels, and stroke clarity",
    },
    ChartVisualStory {
        id: "px.voronoi",
        label: "Voronoi diagram",
        chart_family: "voronoi",
        scenario: "bounded polygonal tessellation with site seeds",
        release_focus: "clipped polygon boundaries, cell borders, and seed markers",
    },
    ChartVisualStory {
        id: "px.sankey",
        label: "Sankey diagram",
        chart_family: "sankey",
        scenario: "multi-stage flow ribbons with weighted nodes",
        release_focus: "ribbon bezier curves, node padding, label placement, and link alpha",
    },
    ChartVisualStory {
        id: "px.chord",
        label: "Chord diagram",
        chart_family: "chord",
        scenario: "circular inter-group flow ribbons",
        release_focus: "outer arc gaps, ribbon crossings, pad angle, and group colors",
    },
    ChartVisualStory {
        id: "px.network",
        label: "Force network",
        chart_family: "network",
        scenario: "node-link graph with force-directed layout",
        release_focus: "edge routing, node radius, label legibility, and viewport fit",
    },
    ChartVisualStory {
        id: "px.sunburst",
        label: "Sunburst",
        chart_family: "sunburst",
        scenario: "radial concentric hierarchy rings",
        release_focus: "arc sweep precision, ring radii, and hierarchical palette",
    },
    ChartVisualStory {
        id: "px.icicle",
        label: "Icicle",
        chart_family: "icicle",
        scenario: "orthogonal partitioned hierarchy bands",
        release_focus: "partition split alignment, border contrast, and text truncation",
    },
    ChartVisualStory {
        id: "px.pack",
        label: "Circle packing",
        chart_family: "pack",
        scenario: "nested tangent circle hierarchy",
        release_focus: "circle containment, nesting alpha, and minimum radius visibility",
    },
    ChartVisualStory {
        id: "px.tree",
        label: "Tidy tree",
        chart_family: "tree",
        scenario: "hierarchical node-link tree",
        release_focus: "branch curvature, sibling separation, and leaf label clearance",
    },
    ChartVisualStory {
        id: "px.dendrogram",
        label: "Dendrogram",
        chart_family: "dendrogram",
        scenario: "cluster tree with orthogonal elbow connectors",
        release_focus: "leaf alignment, elbow links, and depth scale",
    },
    ChartVisualStory {
        id: "px.polar",
        label: "Polar plot",
        chart_family: "polar",
        scenario: "angular-radial curve with concentric grid",
        release_focus: "polar grid rings, angle ticks, and curve closure",
    },
    ChartVisualStory {
        id: "px.radar",
        label: "Radar chart",
        chart_family: "radar",
        scenario: "multi-axis spider comparison across metrics",
        release_focus: "spoke symmetry, polygon fill alpha, and vertex labels",
    },
    ChartVisualStory {
        id: "px.choropleth",
        label: "Choropleth map",
        chart_family: "choropleth",
        scenario: "projected geographic regions shaded by metric",
        release_focus: "projection clipping, region borders, and color scale fidelity",
    },
    ChartVisualStory {
        id: "px.scatter_geo",
        label: "Scatter geo",
        chart_family: "scatter_geo",
        scenario: "projected spherical points with graticule",
        release_focus: "graticule curvature, marker sizing, and antimeridian bounds",
    },
    ChartVisualStory {
        id: "px.line3d",
        label: "3D line",
        chart_family: "line3d",
        scenario: "projected 3D parametric trajectory",
        release_focus: "3D projection axes, depth cueing, and polyline continuity",
    },
    ChartVisualStory {
        id: "px.scatter3d",
        label: "3D scatter",
        chart_family: "scatter3d",
        scenario: "projected 3D point cloud",
        release_focus: "depth sorting, marker scale, and bounding cube ticks",
    },
    ChartVisualStory {
        id: "px.surface_isometric",
        label: "Isometric surface",
        chart_family: "surface_isometric",
        scenario: "isometric gridded heightfield",
        release_focus: "painter's order, grid shading, and isometric aspect",
    },
    ChartVisualStory {
        id: "px.facet_grid",
        label: "Facet grid",
        chart_family: "facet_grid",
        scenario: "small-multiple matrix sharing axes",
        release_focus: "panel grid spacing, shared scales, and facet titles",
    },
    ChartVisualStory {
        id: "px.bode_plot",
        label: "Bode plot",
        chart_family: "bode_plot",
        scenario: "3-row magnitude, unwrapped phase, and group delay",
        release_focus: "synced log frequency axis, 1/f audibility overlay, and hairline cursor",
    },
    ChartVisualStory {
        id: "px.csd_waterfall",
        label: "CSD waterfall",
        chart_family: "csd_waterfall",
        scenario: "cumulative spectral decay time slices",
        release_focus: "perspective slice stacking, occlusion fill, and dB floor",
    },
    ChartVisualStory {
        id: "px.wavelet_decay",
        label: "Wavelet decay",
        chart_family: "wavelet_decay",
        scenario: "Morlet wavelet time-frequency scalogram",
        release_focus: "log frequency heatmap alignment and color scale range",
    },
    ChartVisualStory {
        id: "px.campbell_diagram",
        label: "Campbell diagram",
        chart_family: "campbell_diagram",
        scenario: "RPM vs frequency spectrogram with order lines",
        release_focus: "order-line overlay contrast, RPM ticks, and color scale",
    },
    ChartVisualStory {
        id: "px.directivity_sonogram",
        label: "Directivity sonogram",
        chart_family: "directivity_sonogram",
        scenario: "frequency vs angle polar/contour dispersion",
        release_focus: "beamwidth contour lines, symmetric angle ticks, and colorbar",
    },
    ChartVisualStory {
        id: "px.multi_tier_overlay",
        label: "Multi-tier overlay",
        chart_family: "multi_tier_overlay",
        scenario: "Tier S/R/C comparison with delta-dB corridor",
        release_focus: "corridor fill bounds, multi-curve dash/color distinction, and subplot alignment",
    },
];

fn artifact_path(
    kind: &str,
    story_id: &str,
    viewport_id: &str,
    color_scheme: ChartVisualColorScheme,
) -> String {
    format!(
        "artifacts/gpui-px/visual/{kind}/{story_id}/{viewport_id}/{}.png",
        color_scheme.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_visual_regression_manifest_has_stable_contract() {
        let manifest = chart_visual_regression_manifest();

        assert_eq!(
            manifest.schema_version,
            CHART_VISUAL_REGRESSION_SCHEMA_VERSION
        );
        assert_eq!(manifest.report_type, CHART_VISUAL_REGRESSION_REPORT_TYPE);
        assert_eq!(manifest.crate_name, "gpui-px");
        assert_eq!(manifest.capture_count(), manifest.expected_capture_count());
        assert_eq!(manifest.stories.len(), 40);
        assert_eq!(manifest.viewports.len(), 3);
        assert_eq!(manifest.color_schemes.len(), 3);
        assert_eq!(manifest.capture_count(), 360);
        assert!(manifest.validate_unique_capture_ids());
    }

    #[test]
    fn chart_visual_regression_manifest_covers_chart_families() {
        let manifest = chart_visual_regression_manifest();
        let families = manifest.chart_families();

        for family in [
            "scatter",
            "line",
            "bar",
            "area",
            "pie/donut",
            "heatmap",
            "boxplot",
            "treemap",
            "isoline",
            "contour",
            "optional surface3d",
            "mesh_plot",
            "histogram",
            "violin",
            "ridgeline",
            "hexbin",
            "density_contour",
            "voronoi",
            "sankey",
            "chord",
            "network",
            "sunburst",
            "icicle",
            "pack",
            "tree",
            "dendrogram",
            "polar",
            "radar",
            "choropleth",
            "scatter_geo",
            "line3d",
            "scatter3d",
            "surface_isometric",
            "facet_grid",
            "bode_plot",
            "csd_waterfall",
            "wavelet_decay",
            "campbell_diagram",
            "directivity_sonogram",
            "multi_tier_overlay",
        ] {
            assert!(families.contains(family), "missing {family}");
            assert_eq!(
                manifest.captures_for_family(family).len(),
                manifest.viewports.len() * manifest.color_schemes.len(),
                "missing captures for {family}",
            );
        }
    }

    #[test]
    fn chart_visual_regression_manifest_uses_stable_artifact_paths() {
        let manifest = chart_visual_regression_manifest();
        let capture = manifest
            .captures
            .iter()
            .find(|capture| capture.id == "px.heatmap__mobile-card__high_contrast")
            .expect("heatmap mobile high-contrast capture should exist");

        assert_eq!(
            capture.baseline_path,
            "artifacts/gpui-px/visual/baseline/px.heatmap/mobile-card/high_contrast.png"
        );
        assert_eq!(
            capture.actual_path,
            "artifacts/gpui-px/visual/actual/px.heatmap/mobile-card/high_contrast.png"
        );
        assert_eq!(
            capture.diff_path,
            "artifacts/gpui-px/visual/diff/px.heatmap/mobile-card/high_contrast.png"
        );
    }

    #[test]
    fn chart_visual_regression_manifest_markdown_is_release_attachable() {
        let markdown = chart_visual_regression_manifest().to_markdown_table();

        assert!(markdown.contains(CHART_VISUAL_REGRESSION_REPORT_TYPE));
        assert!(markdown.contains("px.scatter__dashboard-wide__dark"));
        assert!(markdown.contains("optional surface3d"));
        assert!(markdown.contains("artifacts/gpui-px/visual/diff"));
        assert!(markdown.contains("high_contrast"));
    }
}
