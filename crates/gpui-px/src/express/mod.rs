//! Extended Plotly Express-style chart builders replicating the full visualization
//! surface of `gpui-d3rs`.
//!
//! ## Submodules
//! - [`distributions`]: [`histogram`], [`violin`], [`ridgeline`]
//! - [`spatial2d`]: [`hexbin`], [`density_contour`], [`voronoi`]
//! - [`flow`]: [`sankey`], [`chord`], [`network`]
//! - [`hierarchy`]: [`sunburst`], [`icicle`], [`pack`], [`tree`], [`dendrogram`]
//! - [`polar_geo`]: [`polar`], [`radar`], [`choropleth`], [`scatter_geo`]
//! - [`three_d_facets`]: [`line3d`], [`scatter3d`], [`surface_isometric`], [`facet_grid`]

pub(crate) mod common;
pub mod distributions;
pub mod flow;
pub mod hierarchy;
pub mod polar_geo;
pub mod spatial2d;
pub mod three_d_facets;

pub use common::{EXPRESS_PALETTE, ExpressChart};
pub use distributions::{
    HistMode, HistNorm, HistogramBuilder, HistogramChart, RidgelineBuilder, RidgelineChart,
    ThresholdMethod, ViolinBuilder, ViolinChart, ViolinSide, histogram, ridgeline, violin,
};
pub use flow::{
    ChordBuilder, ChordChart, NetworkBuilder, NetworkChart, NodeAlignment, SankeyBuilder,
    SankeyChart, SankeyLinkColor, chord, network, sankey,
};
pub use hierarchy::{
    HierarchyInputNode, IcicleBuilder, IcicleChart, IcicleOrientation, PackBuilder, PackChart,
    SunburstBuilder, SunburstChart, TreeBuilder, TreeChart, TreeOrientation, dendrogram, icicle,
    pack, sunburst, tree,
};
pub use polar_geo::{
    ChoroplethBuilder, GeoChart, GeoFeature, GeoProjectionKind, PolarBuilder, PolarChart,
    ScatterGeoBuilder, choropleth, polar, radar, scatter_geo,
};
pub use spatial2d::{
    DensityContourBuilder, DensityContourChart, HexbinAggregation, HexbinBuilder, HexbinChart,
    HexbinGenerator, VoronoiBuilder, VoronoiChart, density_contour, hexbin, voronoi,
};
pub use three_d_facets::{
    FacetGrid, IsometricSurfaceBuilder, IsometricSurfaceChart, Plot3DBuilder, Plot3DChart,
    Projection3DKind, facet_grid, line3d, scatter3d, surface_isometric,
};
