//! Spec parsing cache for the Python IR showcase.
//!
//! Keeps `SurfaceSpec`/`LinesSpec`/`MeshSpec`/`SceneSpec` keyed by node id so
//! that rendering helpers do not re-parse the same `serde_json::Value` on every
//! frame.

use crate::cache::{hash_json_value, hash_optional_json_value};
use crate::{CameraSpec, InteractionMode, LinesSpec, MeshSpec, SceneSpec, SurfaceSpec};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

/// Current JSON schema version for Python-authored `Scene3D` spec payloads.
pub const SCENE3D_SPEC_SCHEMA_VERSION: u32 = 1;

/// Default maximum number of typed `Scene3D` specs retained by [`TypedSpecCache`].
pub const DEFAULT_TYPED_SPEC_CACHE_MAX_ENTRIES: usize = 128;

/// Deserialize `value` into `T` without taking ownership of the JSON value.
pub fn parse_spec<T>(value: &Value) -> Result<T, String>
where
    T: DeserializeOwned,
{
    validate_scene3d_spec_schema_version(value)?;
    T::deserialize(value).map_err(|error| error.to_string())
}

/// Return the schema version for a `Scene3D` spec payload.
///
/// Early v1 payloads omitted `schema_version`; those are treated as v1 for
/// compatibility. Unsupported future versions are rejected before deserializing
/// or reusing cached specs.
pub fn scene3d_spec_schema_version(value: &Value) -> Result<u32, String> {
    let Some(version) = value.get("schema_version") else {
        return Ok(SCENE3D_SPEC_SCHEMA_VERSION);
    };

    let Some(version) = version.as_u64() else {
        return Err("scene3d schema_version must be an integer".to_string());
    };

    u32::try_from(version).map_err(|_| "scene3d schema_version is too large".to_string())
}

/// Validate the schema version for a `Scene3D` spec payload.
pub fn validate_scene3d_spec_schema_version(value: &Value) -> Result<(), String> {
    let version = scene3d_spec_schema_version(value)?;
    if version != SCENE3D_SPEC_SCHEMA_VERSION {
        return Err(format!(
            "unsupported scene3d schema version {version}; supported version is {SCENE3D_SPEC_SCHEMA_VERSION}"
        ));
    }
    Ok(())
}

/// A typed 3D scene spec parsed from a JSON IR node.
#[derive(Debug, Clone)]
pub enum TypedSceneSpec {
    Surface(SurfaceSpec),
    Lines(LinesSpec),
    Mesh(MeshSpec),
    Scene(SceneSpec),
}

/// Split fingerprints separating geometry/material payload from interactive
/// camera/interaction state so camera-only updates avoid re-parsing geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SpecFingerprints {
    body: u64,
    camera: u64,
}

/// Cache for parsed 3D scene specs keyed by node id.
///
/// `SurfaceSpec`/`LinesSpec`/`MeshSpec`/`SceneSpec` are deserialized and
/// validated once per node; subsequent lookups return the cached value.
/// Camera-only updates patch only the camera/interactions fields in place
/// without re-deserializing retained geometry.
#[derive(Debug, Clone)]
pub struct TypedSpecCache {
    specs: HashMap<String, TypedSceneSpec>,
    /// Fingerprints are kept separately from typed values so a node id can be
    /// reused for a new payload without returning stale retained geometry,
    /// while camera-only changes update the retained spec in place.
    fingerprints: HashMap<String, SpecFingerprints>,
    lru: VecDeque<String>,
    max_entries: usize,
}

impl Default for TypedSpecCache {
    fn default() -> Self {
        Self {
            specs: HashMap::new(),
            fingerprints: HashMap::new(),
            lru: VecDeque::new(),
            max_entries: DEFAULT_TYPED_SPEC_CACHE_MAX_ENTRIES,
        }
    }
}

impl TypedSpecCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_max_entries(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.specs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }

    #[must_use]
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    #[must_use]
    pub fn contains_id(&self, id: &str) -> bool {
        self.specs.contains_key(id)
    }

    pub fn clear(&mut self) {
        self.specs.clear();
        self.fingerprints.clear();
        self.lru.clear();
    }

    fn touch(&mut self, id: &str) {
        if self.lru.back().map(String::as_str) == Some(id) {
            return;
        }
        self.lru.retain(|entry| entry != id);
        self.lru.push_back(id.to_string());
    }

    fn insert_spec(&mut self, id: String, spec: TypedSceneSpec, fingerprints: SpecFingerprints) {
        if !self.specs.contains_key(&id) {
            while self.specs.len() >= self.max_entries {
                let Some(evicted) = self.lru.pop_front() else {
                    break;
                };
                self.specs.remove(&evicted);
                self.fingerprints.remove(&evicted);
            }
        }

        self.specs.insert(id.clone(), spec);
        self.fingerprints.insert(id.clone(), fingerprints);
        self.touch(&id);
    }

    /// Parse or return a cached `SurfaceSpec` for the given node id.
    pub fn parse_surface(
        &mut self,
        id: impl Into<String>,
        value: &Value,
    ) -> Result<&SurfaceSpec, String> {
        validate_scene3d_spec_schema_version(value)?;
        let id = id.into();
        let fp = spec_fingerprints(value);
        if let Some(&cached_fp) = self.fingerprints.get(&id)
            && cached_fp.body == fp.body
        {
            if cached_fp.camera != fp.camera {
                let (camera, interactions) = parse_optional_camera_and_interactions(value)?;
                if let Some(TypedSceneSpec::Surface(spec)) = self.specs.get_mut(&id) {
                    spec.camera = camera;
                    spec.interactions = interactions;
                    self.fingerprints.insert(id.clone(), fp);
                }
            }
            self.touch(&id);
            return match self.specs.get(&id) {
                Some(TypedSceneSpec::Surface(spec)) => Ok(spec),
                Some(_) => Err(format!("node {id} is not a surface spec")),
                None => unreachable!("fingerprints and specs stay synchronized"),
            };
        }

        let spec = parse_spec::<SurfaceSpec>(value)?;
        spec.validate().map_err(|error| error.to_string())?;
        self.insert_spec(id.clone(), TypedSceneSpec::Surface(spec), fp);
        match self.specs.get(&id) {
            Some(TypedSceneSpec::Surface(spec)) => Ok(spec),
            Some(_) => Err(format!("node {id} is not a surface spec")),
            None => unreachable!("just inserted a SurfaceSpec"),
        }
    }

    /// Parse or return a cached `LinesSpec` for the given node id.
    pub fn parse_lines(
        &mut self,
        id: impl Into<String>,
        value: &Value,
    ) -> Result<&LinesSpec, String> {
        validate_scene3d_spec_schema_version(value)?;
        let id = id.into();
        let fp = spec_fingerprints(value);
        if let Some(&cached_fp) = self.fingerprints.get(&id)
            && cached_fp.body == fp.body
        {
            if cached_fp.camera != fp.camera {
                let (camera, interactions) = parse_optional_camera_and_interactions(value)?;
                if let Some(TypedSceneSpec::Lines(spec)) = self.specs.get_mut(&id) {
                    spec.camera = camera;
                    spec.interactions = interactions;
                    self.fingerprints.insert(id.clone(), fp);
                }
            }
            self.touch(&id);
            return match self.specs.get(&id) {
                Some(TypedSceneSpec::Lines(spec)) => Ok(spec),
                Some(_) => Err(format!("node {id} is not a lines spec")),
                None => unreachable!("fingerprints and specs stay synchronized"),
            };
        }

        let spec = parse_spec::<LinesSpec>(value)?;
        spec.validate().map_err(|error| error.to_string())?;
        self.insert_spec(id.clone(), TypedSceneSpec::Lines(spec), fp);
        match self.specs.get(&id) {
            Some(TypedSceneSpec::Lines(spec)) => Ok(spec),
            Some(_) => Err(format!("node {id} is not a lines spec")),
            None => unreachable!("just inserted a LinesSpec"),
        }
    }

    /// Parse or return a cached `MeshSpec` for the given node id.
    pub fn parse_mesh(
        &mut self,
        id: impl Into<String>,
        value: &Value,
    ) -> Result<&MeshSpec, String> {
        validate_scene3d_spec_schema_version(value)?;
        let id = id.into();
        let fp = spec_fingerprints(value);
        if self.fingerprints.get(&id).copied() == Some(fp) {
            self.touch(&id);
            return match self.specs.get(&id) {
                Some(TypedSceneSpec::Mesh(spec)) => Ok(spec),
                Some(_) => Err(format!("node {id} is not a mesh spec")),
                None => unreachable!("fingerprints and specs stay synchronized"),
            };
        }

        let spec = parse_spec::<MeshSpec>(value)?;
        spec.validate().map_err(|error| error.to_string())?;
        self.insert_spec(id.clone(), TypedSceneSpec::Mesh(spec), fp);
        match self.specs.get(&id) {
            Some(TypedSceneSpec::Mesh(spec)) => Ok(spec),
            Some(_) => Err(format!("node {id} is not a mesh spec")),
            None => unreachable!("just inserted a MeshSpec"),
        }
    }

    /// Parse or return a cached `SceneSpec` for the given node id.
    pub fn parse_scene(
        &mut self,
        id: impl Into<String>,
        value: &Value,
    ) -> Result<&SceneSpec, String> {
        validate_scene3d_spec_schema_version(value)?;
        let id = id.into();
        let fp = spec_fingerprints(value);
        if let Some(&cached_fp) = self.fingerprints.get(&id)
            && cached_fp.body == fp.body
        {
            if cached_fp.camera != fp.camera {
                let (camera, interactions) = parse_scene_camera_and_interactions(value)?;
                if let Some(TypedSceneSpec::Scene(spec)) = self.specs.get_mut(&id) {
                    spec.camera = camera;
                    spec.interactions = interactions;
                    self.fingerprints.insert(id.clone(), fp);
                }
            }
            self.touch(&id);
            return match self.specs.get(&id) {
                Some(TypedSceneSpec::Scene(spec)) => Ok(spec),
                Some(_) => Err(format!("node {id} is not a scene spec")),
                None => unreachable!("fingerprints and specs stay synchronized"),
            };
        }

        let spec = parse_spec::<SceneSpec>(value)?;
        spec.validate().map_err(|error| error.to_string())?;
        self.insert_spec(id.clone(), TypedSceneSpec::Scene(spec), fp);
        match self.specs.get(&id) {
            Some(TypedSceneSpec::Scene(spec)) => Ok(spec),
            Some(_) => Err(format!("node {id} is not a scene spec")),
            None => unreachable!("just inserted a SceneSpec"),
        }
    }
}

fn parse_optional_camera_and_interactions(
    value: &Value,
) -> Result<(Option<CameraSpec>, Vec<InteractionMode>), String> {
    let camera = match value.get("camera") {
        None | Some(Value::Null) => None,
        Some(camera_value) => {
            let camera = CameraSpec::deserialize(camera_value).map_err(|err| err.to_string())?;
            camera.validate().map_err(|err| err.to_string())?;
            Some(camera)
        }
    };
    let interactions = match value.get("interactions") {
        None => Vec::new(),
        Some(interactions_value) => Vec::<InteractionMode>::deserialize(interactions_value)
            .map_err(|err| err.to_string())?,
    };
    Ok((camera, interactions))
}

fn parse_scene_camera_and_interactions(
    value: &Value,
) -> Result<(CameraSpec, Vec<InteractionMode>), String> {
    let camera = match value.get("camera") {
        None => CameraSpec::default(),
        Some(camera_value) => {
            let camera = CameraSpec::deserialize(camera_value).map_err(|err| err.to_string())?;
            camera.validate().map_err(|err| err.to_string())?;
            camera
        }
    };
    let interactions = match value.get("interactions") {
        None => Vec::new(),
        Some(interactions_value) => Vec::<InteractionMode>::deserialize(interactions_value)
            .map_err(|err| err.to_string())?,
    };
    Ok((camera, interactions))
}

/// Compute independent body (geometry/material) and camera/interaction
/// fingerprints for a JSON spec payload without JSON re-serialization.
fn spec_fingerprints(value: &Value) -> SpecFingerprints {
    let Some(values) = value.as_object() else {
        return SpecFingerprints {
            body: content_fingerprint(value),
            camera: 0,
        };
    };

    let mut body = DefaultHasher::new();
    let mut prev: Option<&str> = None;
    let mut sorted = true;
    for key in values.keys() {
        if let Some(prev_key) = prev
            && key.as_str() < prev_key
        {
            sorted = false;
            break;
        }
        prev = Some(key.as_str());
    }
    if sorted {
        for (key, field_value) in values {
            if key == "camera" || key == "interactions" {
                continue;
            }
            key.hash(&mut body);
            hash_json_value(field_value, &mut body);
        }
    } else {
        let mut keys = values
            .keys()
            .filter(|key| key.as_str() != "camera" && key.as_str() != "interactions")
            .collect::<Vec<_>>();
        keys.sort_unstable();
        for key in keys {
            key.hash(&mut body);
            hash_json_value(&values[key], &mut body);
        }
    }

    let mut camera = DefaultHasher::new();
    hash_optional_json_value(values.get("camera"), &mut camera);
    hash_optional_json_value(values.get("interactions"), &mut camera);

    SpecFingerprints {
        body: body.finish(),
        camera: camera.finish(),
    }
}

/// Compute a deterministic content fingerprint for a JSON payload.
///
/// Object keys are sorted before hashing, so equivalent payloads with a
/// different insertion order still hit the cache. Arrays remain ordered.
fn content_fingerprint(value: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_json_value(value, &mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_surface_spec_parses_once() {
        let mut cache = TypedSpecCache::new();
        let value = serde_json::json!({
            "schema_version": SCENE3D_SPEC_SCHEMA_VERSION,
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });

        let first = cache
            .parse_surface("surface", &value)
            .expect("first parse")
            .clone();
        let second = cache
            .parse_surface("surface", &value)
            .expect("second parse")
            .clone();

        assert_eq!(first, second);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn scene3d_schema_version_defaults_to_v1_for_legacy_specs() {
        let value = serde_json::json!({
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });

        assert_eq!(
            scene3d_spec_schema_version(&value).unwrap(),
            SCENE3D_SPEC_SCHEMA_VERSION
        );
        validate_scene3d_spec_schema_version(&value).unwrap();
    }

    #[test]
    fn scene3d_schema_version_rejects_future_specs_before_cache_hit() {
        let mut cache = TypedSpecCache::new();
        let value = serde_json::json!({
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        cache.parse_surface("surface", &value).unwrap();

        let future = serde_json::json!({
            "schema_version": SCENE3D_SPEC_SCHEMA_VERSION + 1,
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });

        let error = cache.parse_surface("surface", &future).unwrap_err();
        assert!(error.contains("unsupported scene3d schema version"));
    }

    #[test]
    fn content_change_replaces_cached_value_for_same_node_id() {
        let mut cache = TypedSpecCache::new();
        let first = serde_json::json!({
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        let second = serde_json::json!({
            "id": "surface",
            "z": { "values": [9.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        assert_eq!(
            cache.parse_surface("surface", &first).unwrap().z.values[0],
            1.0
        );
        assert_eq!(
            cache.parse_surface("surface", &second).unwrap().z.values[0],
            9.0
        );
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn equivalent_object_order_reuses_content_cache() {
        let a = serde_json::json!({"id":"surface", "z":{"values":[1.0,2.0,3.0,4.0],"width":2,"height":2}});
        let b = serde_json::from_str::<Value>(
            r#"{"z":{"height":2,"width":2,"values":[1.0,2.0,3.0,4.0]},"id":"surface"}"#,
        )
        .unwrap();
        assert_eq!(content_fingerprint(&a), content_fingerprint(&b));
    }

    #[test]
    fn scene3d_schema_version_requires_integer() {
        let value = serde_json::json!({
            "schema_version": "1",
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });

        let error = validate_scene3d_spec_schema_version(&value).unwrap_err();
        assert!(error.contains("schema_version must be an integer"));
    }

    #[test]
    fn spec_cache_keeps_distinct_nodes_separate() {
        let mut cache = TypedSpecCache::new();
        let surface_a = serde_json::json!({
            "id": "a",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        let surface_b = serde_json::json!({
            "id": "b",
            "z": { "values": [5.0, 6.0, 7.0, 8.0], "width": 2, "height": 2 }
        });

        let a = cache
            .parse_surface("a", &surface_a)
            .expect("parse a")
            .clone();
        let b = cache
            .parse_surface("b", &surface_b)
            .expect("parse b")
            .clone();

        assert_ne!(a.id, b.id);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn spec_cache_exposes_default_capacity_policy() {
        let cache = TypedSpecCache::new();

        assert_eq!(cache.max_entries(), DEFAULT_TYPED_SPEC_CACHE_MAX_ENTRIES);
        assert!(cache.max_entries() > 1);
    }

    #[test]
    fn spec_cache_evictions_keep_large_scene_streams_bounded() {
        let mut cache = TypedSpecCache::with_max_entries(3);

        for index in 0..12 {
            let value = serde_json::json!({
                "id": format!("surface-{index}"),
                "z": {
                    "values": [f64::from(index), 1.0, 2.0, 3.0],
                    "width": 2,
                    "height": 2
                }
            });
            cache
                .parse_surface(format!("surface-{index}"), &value)
                .expect("parse streamed surface");
            assert!(
                cache.len() <= cache.max_entries(),
                "cache exceeded configured max entries"
            );
        }

        assert_eq!(cache.len(), 3);
        assert!(!cache.contains_id("surface-0"));
        assert!(!cache.contains_id("surface-8"));
        assert!(cache.contains_id("surface-9"));
        assert!(cache.contains_id("surface-10"));
        assert!(cache.contains_id("surface-11"));
    }

    #[test]
    fn spec_cache_eviction_preserves_recently_used_entry() {
        let mut cache = TypedSpecCache::with_max_entries(2);
        let surface_a = serde_json::json!({
            "id": "a",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        let surface_b = serde_json::json!({
            "id": "b",
            "z": { "values": [5.0, 6.0, 7.0, 8.0], "width": 2, "height": 2 }
        });
        let surface_c = serde_json::json!({
            "id": "c",
            "z": { "values": [9.0, 10.0, 11.0, 12.0], "width": 2, "height": 2 }
        });

        cache.parse_surface("a", &surface_a).unwrap();
        cache.parse_surface("b", &surface_b).unwrap();
        cache.parse_surface("a", &surface_a).unwrap();
        cache.parse_surface("c", &surface_c).unwrap();

        assert_eq!(cache.len(), 2);
        assert!(cache.contains_id("a"));
        assert!(!cache.contains_id("b"));
        assert!(cache.contains_id("c"));
    }

    #[test]
    fn spec_cache_clamps_zero_capacity_to_one_entry() {
        let mut cache = TypedSpecCache::with_max_entries(0);
        let surface_a = serde_json::json!({
            "id": "a",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        let surface_b = serde_json::json!({
            "id": "b",
            "z": { "values": [5.0, 6.0, 7.0, 8.0], "width": 2, "height": 2 }
        });

        assert_eq!(cache.max_entries(), 1);
        cache.parse_surface("a", &surface_a).unwrap();
        cache.parse_surface("b", &surface_b).unwrap();

        assert_eq!(cache.len(), 1);
        assert!(!cache.contains_id("a"));
        assert!(cache.contains_id("b"));
    }

    #[test]
    fn spec_cache_clear_resets_entries_and_eviction_order() {
        let mut cache = TypedSpecCache::with_max_entries(2);
        let surface = serde_json::json!({
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });

        cache.parse_surface("surface", &surface).unwrap();
        cache.clear();

        assert!(cache.is_empty());
        assert!(!cache.contains_id("surface"));
        cache.parse_surface("surface", &surface).unwrap();
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn lines_spec_is_cached_by_node_id() {
        let mut cache = TypedSpecCache::new();
        let value = serde_json::json!({
            "id": "lines",
            "strips": [{
                "id": "strip",
                "points": [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
                "color": { "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 },
                "width": 1.0
            }]
        });

        let first = cache
            .parse_lines("lines", &value)
            .expect("first parse")
            .clone();
        let second = cache
            .parse_lines("lines", &value)
            .expect("second parse")
            .clone();

        assert_eq!(first, second);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn mesh_and_scene_specs_are_cached_by_node_id() {
        let mut cache = TypedSpecCache::new();
        let mesh_value = serde_json::json!({
            "id": "mesh",
            "vertices": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            "indices": [0, 1, 2]
        });
        let scene_value = serde_json::json!({
            "id": "scene",
            "camera": {
                "kind": "orbit",
                "distance": 3.0,
                "azimuth_deg": 60.0,
                "elevation_deg": 25.0,
                "target": { "x": 0.0, "y": 0.0, "z": 0.0 },
                "fov_y_deg": 45.0,
                "near": 0.1,
                "far": 100.0
            },
            "children": [{
                "kind": "surface",
                "id": "child_surface",
                "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
            }]
        });

        let mesh_first = cache
            .parse_mesh("mesh", &mesh_value)
            .expect("mesh first")
            .clone();
        let mesh_second = cache
            .parse_mesh("mesh", &mesh_value)
            .expect("mesh second")
            .clone();
        let scene_first = cache
            .parse_scene("scene", &scene_value)
            .expect("scene first")
            .clone();
        let scene_second = cache
            .parse_scene("scene", &scene_value)
            .expect("scene second")
            .clone();

        assert_eq!(mesh_first, mesh_second);
        assert_eq!(scene_first, scene_second);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn parse_surface_reports_validation_errors() {
        let mut cache = TypedSpecCache::new();
        let bad = serde_json::json!({
            "id": "bad",
            "z": { "values": [1.0, 2.0], "width": 2, "height": 2 }
        });
        cache.parse_surface("bad", &bad).unwrap_err();
    }

    #[test]
    fn parse_methods_report_type_mismatch() {
        let mut cache = TypedSpecCache::new();
        let surface = serde_json::json!({
            "id": "shared",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
        });
        cache.parse_surface("shared", &surface).unwrap();
        cache.parse_lines("shared", &surface).unwrap_err();
    }

    #[test]
    fn camera_only_orbit_reuses_cached_geometry_without_reparsing() {
        let mut cache = TypedSpecCache::new();

        // Surface camera-only update
        let mut surface = serde_json::json!({
            "id": "surface",
            "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 },
            "camera": {
                "kind": "orbit",
                "distance": 3.0,
                "azimuth_deg": 45.0,
                "elevation_deg": 25.0,
                "target": { "x": 0.0, "y": 0.0, "z": 0.0 },
                "fov_y_deg": 45.0,
                "near": 0.1,
                "far": 100.0
            }
        });
        let z_ptr = cache
            .parse_surface("surface", &surface)
            .unwrap()
            .z
            .values
            .as_ptr();
        surface["camera"]["azimuth_deg"] = serde_json::json!(120.0);
        let updated_surface = cache.parse_surface("surface", &surface).unwrap();
        assert_eq!(
            updated_surface.z.values.as_ptr(),
            z_ptr,
            "camera-only orbit must reuse cached surface geometry allocation"
        );
        match updated_surface.camera.as_ref().expect("camera present") {
            CameraSpec::Orbit(orbit) => assert!((orbit.azimuth_deg - 120.0).abs() < 1e-6),
            other @ CameraSpec::Perspective(_) => panic!("expected orbit camera, got {other:?}"),
        }

        // Invalid camera update must fail without evicting retained surface
        surface["camera"]["distance"] = serde_json::json!(-5.0);
        cache.parse_surface("surface", &surface).unwrap_err();
        surface["camera"]["distance"] = serde_json::json!(3.0);
        assert_eq!(
            cache
                .parse_surface("surface", &surface)
                .unwrap()
                .z
                .values
                .as_ptr(),
            z_ptr
        );

        // Scene camera-only update
        let mut scene = serde_json::json!({
            "id": "scene",
            "camera": {
                "kind": "orbit",
                "distance": 3.0,
                "azimuth_deg": 30.0,
                "elevation_deg": 20.0,
                "target": { "x": 0.0, "y": 0.0, "z": 0.0 },
                "fov_y_deg": 45.0,
                "near": 0.1,
                "far": 100.0
            },
            "children": [{
                "kind": "surface",
                "id": "child_surface",
                "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
            }]
        });
        let children_ptr = cache
            .parse_scene("scene", &scene)
            .unwrap()
            .children
            .as_ptr();
        scene["camera"]["azimuth_deg"] = serde_json::json!(75.0);
        let updated_scene = cache.parse_scene("scene", &scene).unwrap();
        assert_eq!(
            updated_scene.children.as_ptr(),
            children_ptr,
            "camera-only orbit must reuse cached scene children allocation"
        );
        match &updated_scene.camera {
            CameraSpec::Orbit(orbit) => assert!((orbit.azimuth_deg - 75.0).abs() < 1e-6),
            other @ CameraSpec::Perspective(_) => panic!("expected orbit camera, got {other:?}"),
        }
    }

    #[test]
    fn lines_camera_update_interactions_and_type_mismatch_errors() {
        let mut cache = TypedSpecCache::new();
        let mut lines = serde_json::json!({
            "id": "lines",
            "strips": [{
                "id": "s1",
                "points": [{ "x": 0.0, "y": 0.0, "z": 0.0 }, { "x": 1.0, "y": 1.0, "z": 1.0 }]
            }],
            "camera": {
                "kind": "orbit",
                "distance": 4.0,
                "azimuth_deg": 10.0,
                "elevation_deg": 15.0,
                "target": { "x": 0.0, "y": 0.0, "z": 0.0 },
                "fov_y_deg": 45.0,
                "near": 0.1,
                "far": 100.0
            },
            "interactions": ["orbit"]
        });
        let pts_ptr = cache.parse_lines("lines", &lines).unwrap().strips[0]
            .points
            .as_ptr();

        // Camera and interactions update reuses cached lines geometry allocation.
        lines["camera"]["azimuth_deg"] = serde_json::json!(90.0);
        lines["interactions"] = serde_json::json!(["orbit", "zoom"]);
        let updated = cache.parse_lines("lines", &lines).unwrap();
        assert_eq!(updated.strips[0].points.as_ptr(), pts_ptr);
        assert_eq!(updated.interactions.len(), 2);

        // Removing camera clears optional camera on lines spec.
        lines["camera"] = serde_json::Value::Null;
        let cleared = cache.parse_lines("lines", &lines).unwrap();
        assert!(cleared.camera.is_none());

        // Type mismatch on cached id reports a clear error for each typed parser.
        cache.parse_surface("lines", &lines).unwrap_err();

        // Scene camera-only update with omitted camera falls back to default camera.
        let mut scene = serde_json::json!({
            "id": "scene_default_cam",
            "camera": {
                "kind": "orbit",
                "distance": 3.0,
                "azimuth_deg": 30.0,
                "elevation_deg": 20.0,
                "target": { "x": 0.0, "y": 0.0, "z": 0.0 },
                "fov_y_deg": 45.0,
                "near": 0.1,
                "far": 100.0
            },
            "children": [{
                "kind": "surface",
                "id": "child_s",
                "z": { "values": [1.0, 2.0, 3.0, 4.0], "width": 2, "height": 2 }
            }]
        });
        let _ = cache.parse_scene("scene_default_cam", &scene).unwrap();
        scene.as_object_mut().unwrap().remove("camera");
        scene["interactions"] = serde_json::json!(["pan"]);
        let updated_scene = cache.parse_scene("scene_default_cam", &scene).unwrap();
        assert_eq!(updated_scene.interactions.len(), 1);

        // Non-object JSON value exercises the non-object fingerprint path.
        let fp = spec_fingerprints(&serde_json::json!(42));
        assert_eq!(fp.camera, 0);
    }
}
