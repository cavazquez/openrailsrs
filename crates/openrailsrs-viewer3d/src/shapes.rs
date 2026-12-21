//! MSTS ASCII `.s` shapes → Bevy meshes (order 6) + `.ace` textures (order 7).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::coordinates::{
    rebase_points_to_bone_local, rebase_vectors_to_bone_local,
    static_parent_hierarchy_chain_transform_cab,
};
use crate::viewer_log;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use openrailsrs_ace::{AceFile, read_ace};
pub use openrailsrs_bevy_scenery::shapes::mesh::{
    MeshBuffers, ShapeMatrixRef, append_primitive_mesh_buffers, mesh_buffers_bounds,
};
pub use openrailsrs_bevy_scenery::shapes::{
    DARK_TEXTURE_LUMA_THRESHOLD, LoadedShape, LoadedShapePart, MSTS_Z_BIAS_CLAMP,
    MeshVertexColorMode, MeshVertexColorStats, SCENERY_TEXTURE_ALBEDO_BOOST,
    SCENERY_TEXTURE_TARGET_LUMA, ShapeMaterialDebugCtx, ShapePbrSidecar, ace_mean_luma,
    alpha_mode_from_prim_state, apply_msts_vertex_tint, apply_shape_debug_material_overrides,
    apply_standard_normal_map, apply_train_debug_material_overrides, apply_train_exterior_culling,
    apply_z_buf_mode, blend_alpha_passes_from_ace_bits, brighten_cab_ace_rgba,
    brighten_dark_ace_rgba, build_mesh_from_shape, build_mesh_from_shape_at_distance,
    build_mesh_from_shape_lod, build_mesh_parts_from_shape,
    build_mesh_parts_from_shape_at_distance, build_mesh_parts_from_shape_at_distance_with_options,
    build_mesh_parts_from_shape_lod, cab_ace_brighten_enabled, cab_albedo_tint,
    cab_interior_albedo_boost, cab_or_scenery_material_with_texture_ex, clamp_msts_z_bias_for_bevy,
    closest_lod_level, debug_materials_enabled, debug_shape_stats_enabled,
    ensure_tangents_for_normal_mapping, finalize_scenery_material, legacy_standard_scenery_enabled,
    light_mat_idx_for_prim_state, load_shape_pbr_sidecar, lod_level_for_distance,
    log_shape_material_debug, mesh_aabb, mesh_has_uvs, mesh_position_count,
    mesh_triangle_list_valid, mesh_uv_aabb, mesh_uv_degenerate, mesh_vertex_color_stats,
    msts_shape_to_train_rotation, or_lighting_enabled, primary_texture_filename,
    resolve_or_lighting, scenery_albedo_tint, scenery_base_tint, scenery_material_tint_for_ace,
    scenery_materials_lit, scenery_uses_or_wgsl_shaders, set_train_shape_debug_scope,
    shader_name_for_prim_state, shader_uses_vertex_color_multiply, shape_alpha_mode,
    shape_point_to_bevy, shape_uv_to_bevy, sort_index_depth_nudge, texture_for_prim_state,
    train_exterior_material_with_texture_ex, train_shape_debug_scope, world_mesh_options_for_shape,
};
use openrailsrs_bevy_scenery::shapes::{ShapeDescriptor, night_subobj_part_visible};
pub use openrailsrs_bevy_scenery::textures::{DdsAlpha, ace_to_image, dds_alpha_type};
use openrailsrs_bevy_scenery::textures::{TextureEnvironment, TextureFlags, shape_texture_flags};
use openrailsrs_formats::{DistanceLevel, ShapeFile, Vec3 as ShapeVec3};

/// MSTS `ROUTES/<name>/` when the repo only ships a slim `examples/<name>/` overlay.
pub fn resolve_msts_route_dir(route_dir: &Path) -> Option<PathBuf> {
    let stem = route_dir.file_name()?.to_str()?;
    let content = msts_content_root()?;
    let mut candidates = vec![
        content.join(stem).join("ROUTES").join(stem),
        content.join("ROUTES").join(stem),
    ];
    if let Ok(entries) = std::fs::read_dir(&content) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(stem)
            {
                let pack = entry.path();
                candidates.push(pack.join("ROUTES").join(stem));
                if let Ok(route_entries) = std::fs::read_dir(pack.join("ROUTES")) {
                    for route in route_entries.flatten() {
                        if route
                            .file_name()
                            .to_string_lossy()
                            .eq_ignore_ascii_case(stem)
                        {
                            candidates.push(route.path());
                        }
                    }
                }
            }
        }
    }
    for candidate in candidates {
        if !candidate.is_dir() {
            continue;
        }
        let has_tsection = [
            "OpenRails/tsection.dat",
            "openrails/tsection.dat",
            "tsection.dat",
        ]
        .iter()
        .any(|rel| candidate.join(rel).is_file());
        if has_tsection || candidate.join("WORLD").is_dir() || candidate.join("world").is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn track_db_search_dirs(route_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![route_dir.to_path_buf()];
    if let Some(msts_route) = resolve_msts_route_dir(route_dir)
        && msts_route != route_dir
    {
        dirs.push(msts_route);
    }
    dirs
}

fn load_track_db(route_dir: &Path) -> Option<openrailsrs_formats::TrackDbFile> {
    for dir in track_db_search_dirs(route_dir) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tdb"))
            {
                continue;
            }
            if let Ok(mut tdb) = openrailsrs_formats::TrackDbFile::from_path(&path) {
                let tit = path.with_extension("tit");
                if tit.is_file() {
                    let _ = tdb.merge_tit_speed_posts(&tit);
                }
                return Some(tdb);
            }
        }
    }
    None
}

fn load_road_db(route_dir: &Path) -> Option<openrailsrs_formats::TrackDbFile> {
    for dir in track_db_search_dirs(route_dir) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("rdb"))
            {
                continue;
            }
            if let Ok(rdb) = openrailsrs_formats::TrackDbFile::from_path(&path) {
                return Some(rdb);
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug)]
struct TdbSectionAnchor {
    bevy_x: f32,
    bevy_z: f32,
    heading_deg: f64,
}

fn heading_from_vector_geometry(geometry: openrailsrs_formats::TrackVectorGeometry) -> Option<f64> {
    let (x0, _, z0) = geometry.start.bevy_position();
    let (x1, _, z1) = geometry.end.bevy_position();
    let dx = x1 - x0;
    let dz = z1 - z0;
    if dx * dx + dz * dz < 0.01 {
        return None;
    }
    Some((dx as f64).atan2(dz as f64).to_degrees())
}

fn build_tdb_section_index(
    tdb: &openrailsrs_formats::TrackDbFile,
) -> HashMap<u32, Vec<TdbSectionAnchor>> {
    let mut geometry_by_node: HashMap<u32, openrailsrs_formats::TrackVectorGeometry> =
        HashMap::new();
    for node in &tdb.nodes {
        if let openrailsrs_formats::TrackNodeKind::Vector {
            geometry: Some(geom),
            ..
        } = &node.kind
        {
            geometry_by_node.insert(node.id, *geom);
        }
    }

    let mut out: HashMap<u32, Vec<TdbSectionAnchor>> = HashMap::new();
    for (shape_idx, entries) in tdb.index_vector_sections_by_shape() {
        let mut anchors = Vec::new();
        for entry in entries {
            // This is the WORLD shape's frame, whose local vertices have
            // already had Z reflected. Native AY therefore changes sign.
            // A geometric direction is instead a +Z-forward frame and needs
            // the half turn before it can replace the shape's rotation.
            let heading = entry.record.heading_deg().map(|a| -a).or_else(|| {
                geometry_by_node
                    .get(&entry.node_id)
                    .copied()
                    .and_then(heading_from_vector_geometry)
                    .map(|a| a + 180.0)
            });
            let Some(heading_deg) = heading else {
                continue;
            };
            let (bevy_x, _, bevy_z) = entry.record.start.bevy_position();
            anchors.push(TdbSectionAnchor {
                bevy_x,
                bevy_z,
                heading_deg,
            });
        }
        if !anchors.is_empty() {
            out.insert(shape_idx, anchors);
        }
    }
    out
}

/// Route directory for resolving `SHAPES/` and `TEXTURES/` assets.
#[derive(Resource, Clone)]
pub struct RouteAssets {
    pub route_dir: PathBuf,
    /// Catálogo compartido (#49): shapes/texturas/tsection con precedencia ruta > pack > GLOBAL.
    catalog: openrailsrs_bevy_scenery::MstsRouteCatalog,
    track_db: Option<openrailsrs_formats::TrackDbFile>,
    /// Road database (`.rdb`) — same schema as TDB; used for CarSpawner endpoints (#32).
    road_db: Option<std::sync::Arc<openrailsrs_formats::TrackDbFile>>,
    worker_tsection: std::sync::Arc<openrailsrs_formats::TSectionCatalog>,
    carspawn: openrailsrs_formats::CarSpawnerCatalog,
    sigcfg: openrailsrs_formats::SigCfgFile,
    tdb_sections_by_shape: HashMap<u32, Vec<TdbSectionAnchor>>,
    pub bank_index: HashMap<
        u32,
        Vec<(
            std::sync::Arc<openrailsrs_bevy_scenery::spawn::tdb_track::TrackVectorPath>,
            (f64, f64),
        )>,
    >,
    pub banked_paths:
        HashMap<u32, std::sync::Arc<openrailsrs_bevy_scenery::spawn::tdb_track::TrackVectorPath>>,
}

impl RouteAssets {
    pub fn new(route_dir: impl Into<PathBuf>) -> Self {
        let route_dir = route_dir.into();
        let msts_root = msts_content_root().unwrap_or_else(|| route_dir.clone());
        let catalog = openrailsrs_bevy_scenery::MstsRouteCatalog::build(&route_dir, &msts_root);
        if !catalog.tsection.shapes.is_empty() {
            let junction_clearance = catalog
                .tsection
                .shapes
                .iter()
                .filter(|(id, shape)| {
                    shape.is_junction() && catalog.tsection.clearance_dist_m(**id).is_some()
                })
                .count();
            crate::viewer_log!(
                "openrailsrs-viewer3d: tsection — {} shape(s), {} section(s), {} junction(s) with ClearanceDist",
                catalog.tsection.shapes.len(),
                catalog.tsection.sections.len(),
                junction_clearance
            );
        }
        crate::viewer_log!(
            "openrailsrs-viewer3d: route catalog — {} shape(s), {} texture(s)",
            catalog.shape_count(),
            catalog.texture_count()
        );
        let (track_db, tdb_sections_by_shape) = load_track_db(&route_dir)
            .map(|tdb| {
                let indexed_shapes = tdb.index_vector_sections_by_shape().len();
                let junctions = tdb.junction_nodes().count();
                let anchors = build_tdb_section_index(&tdb);
                let anchor_count: usize = anchors.values().map(|v| v.len()).sum();
                crate::viewer_log!(
                    "openrailsrs-viewer3d: tdb — {} node(s), {} junction(s), {} vector section(s) with heading ({indexed_shapes} shape(s))",
                    tdb.nodes.len(),
                    junctions,
                    anchor_count,
                );
                (Some(tdb), anchors)
            })
            .unwrap_or((None, HashMap::new()));
        let road_db = load_road_db(&route_dir).inspect(|rdb| {
            let posed = rdb.items.iter().filter(|i| i.world.is_some()).count();
            crate::viewer_log!(
                "openrailsrs-viewer3d: rdb — {} node(s), {} item(s) ({} with TrItemRData)",
                rdb.nodes.len(),
                rdb.items.len(),
                posed
            );
        });
        let carspawn =
            openrailsrs_formats::CarSpawnerCatalog::load_for_route(&route_dir).unwrap_or_default();
        if !carspawn.lists.is_empty() {
            let models: usize = carspawn.lists.iter().map(|l| l.items.len()).sum();
            crate::viewer_log!(
                "openrailsrs-viewer3d: carspawn — {} list(s), {} model(s)",
                carspawn.lists.len(),
                models
            );
        }
        let sigcfg =
            openrailsrs_formats::SigCfgFile::load_for_route(&route_dir).unwrap_or_default();
        if !sigcfg.signal_shapes.is_empty() {
            crate::viewer_log!(
                "openrailsrs-viewer3d: sigcfg — {} shape(s), {} type(s), {} light colour(s)",
                sigcfg.signal_shapes.len(),
                sigcfg.signal_types.len(),
                sigcfg.lights_tab.len()
            );
        }
        let cant = openrailsrs_formats::RouteFile::from_route_dir(&route_dir)
            .map(|r| r.cant)
            .unwrap_or_default();
        let banking = std::env::var("OPENRAILSRS_SUPERELEVATION")
            .map(|v| v != "0")
            .unwrap_or_else(|_| {
                crate::player_settings::PlayerSettings::load(
                    &crate::player_settings::player_data_dir().join("settings.json"),
                )
                .map(|s| s.automatic_cant)
                .unwrap_or(true)
            });
        let banked_paths: HashMap<
            u32,
            std::sync::Arc<openrailsrs_bevy_scenery::spawn::tdb_track::TrackVectorPath>,
        > = track_db
            .as_ref()
            .map(|tdb| {
                let speed_index =
                    openrailsrs_bevy_scenery::spawn::tdb_track::NativeCantSpeedIndex::new(
                        tdb,
                        &catalog.tsection,
                    );
                tdb.nodes
                    .iter()
                    .filter_map(|node| {
                        let path =
                            openrailsrs_bevy_scenery::spawn::tdb_track::TrackVectorPath::new(
                                node,
                                Some(&catalog.tsection),
                            )?;
                        let path = if banking {
                            let speeds = speed_index.limits_for_node(tdb, node.id, path.length_m());
                            path.with_automatic_cant_speeds(node, &catalog.tsection, &cant, &speeds)
                        } else {
                            path
                        };
                        Some((node.id, std::sync::Arc::new(path)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut bank_index: HashMap<u32, Vec<_>> = HashMap::new();
        if let Some(tdb) = &track_db {
            for node in &tdb.nodes {
                let Some(path) = banked_paths.get(&node.id) else {
                    continue;
                };
                let openrailsrs_formats::TrackNodeKind::Vector { sections, .. } = &node.kind else {
                    continue;
                };
                for (i, section) in sections.iter().enumerate() {
                    if let Some(start) = path.section_start_m(i) {
                        let end = path.section_start_m(i + 1).unwrap_or(path.length_m());
                        bank_index
                            .entry(section.shape_index)
                            .or_default()
                            .push((path.clone(), (start, end)));
                    }
                }
            }
        }
        let worker_tsection = std::sync::Arc::new(catalog.tsection.clone());
        Self {
            route_dir,
            catalog,
            track_db,
            road_db: road_db.map(std::sync::Arc::new),
            worker_tsection,
            carspawn,
            sigcfg,
            tdb_sections_by_shape,
            banked_paths,
            bank_index,
        }
    }

    pub fn catalog(&self) -> &openrailsrs_bevy_scenery::MstsRouteCatalog {
        &self.catalog
    }

    pub fn track_db(&self) -> Option<&openrailsrs_formats::TrackDbFile> {
        self.track_db.as_ref()
    }

    pub fn road_db(&self) -> Option<&openrailsrs_formats::TrackDbFile> {
        self.road_db.as_deref()
    }

    /// Read-only ownership for background scenery jobs, without copying RDB.
    pub fn shared_road_db(&self) -> Option<std::sync::Arc<openrailsrs_formats::TrackDbFile>> {
        self.road_db.clone()
    }

    pub fn shared_tsection(&self) -> std::sync::Arc<openrailsrs_formats::TSectionCatalog> {
        self.worker_tsection.clone()
    }

    pub fn carspawn(&self) -> &openrailsrs_formats::CarSpawnerCatalog {
        &self.carspawn
    }

    pub fn sigcfg(&self) -> &openrailsrs_formats::SigCfgFile {
        &self.sigcfg
    }

    pub fn tsection(&self) -> &openrailsrs_formats::TSectionCatalog {
        &self.catalog.tsection
    }

    /// Refine TrackObj yaw from `.tdb` `TrVectorSection` when a nearby anchor matches `SectionIdx`.
    pub fn refine_trackobj_rotation(
        &self,
        section_idx: Option<u32>,
        position: Vec3,
        rotation: Quat,
    ) -> Quat {
        let Some(shape_idx) = section_idx else {
            return rotation;
        };
        let Some(entries) = self.tdb_sections_by_shape.get(&shape_idx) else {
            return rotation;
        };
        const MAX_DIST_M: f32 = 25.0;
        let max_dist_sq = MAX_DIST_M * MAX_DIST_M;
        let mut best: Option<(f32, f64)> = None;
        for entry in entries {
            let dx = entry.bevy_x - position.x;
            let dz = entry.bevy_z - position.z;
            let dist_sq = dx * dx + dz * dz;
            if dist_sq <= max_dist_sq
                && best
                    .map(|(best_dist, _)| dist_sq < best_dist)
                    .unwrap_or(true)
            {
                best = Some((dist_sq, entry.heading_deg));
            }
        }
        let Some((_, heading_deg)) = best else {
            return rotation;
        };
        let (yaw, pitch, roll) = rotation.to_euler(EulerRot::YXZ);
        let tdb_yaw = heading_deg.to_radians() as f32;
        if (yaw - tdb_yaw).abs() < 0.01 {
            return rotation;
        }
        Quat::from_euler(EulerRot::YXZ, tdb_yaw, pitch, roll)
    }

    /// Resolve a shape filename using a pre-built index (case-insensitive).
    pub fn resolve_shape(&self, file_name: &str) -> Option<PathBuf> {
        self.catalog.resolve_shape(file_name)
    }

    /// Resolve scenery shapes; `TrackObj` / `Hazard` prefer route-pack `GLOBAL/SHAPES/`.
    pub fn resolve_world_shape(&self, kind: &str, file_name: &str) -> Option<PathBuf> {
        self.catalog.resolve_world_shape(kind, file_name)
    }

    /// Resolve `TrackObj` mesh path using `.w` `FileName` and/or `SectionIdx` → `tsection.dat`.
    pub fn resolve_trackobj_shape(
        &self,
        file_name: Option<&str>,
        section_idx: Option<u32>,
    ) -> Option<PathBuf> {
        self.catalog.resolve_trackobj_shape(file_name, section_idx)
    }

    /// Resolve a texture via the shared catalog index (honours scenery night env #142).
    pub fn resolve_texture(&self, dirs: &[&Path], file_name: &str) -> Option<PathBuf> {
        self.catalog.resolve_texture(
            dirs,
            file_name,
            &scenery_texture_environment(TextureFlags::from_raw(TextureFlags::NONE)),
            TextureFlags::from_raw(TextureFlags::NONE),
        )
    }
}

/// `OPENRAILSRS_SCENERY_NIGHT=1` forces night texture selection (#142).
pub fn scenery_night_forced() -> bool {
    matches!(
        std::env::var("OPENRAILSRS_SCENERY_NIGHT")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("1") | Some("true") | Some("on")
    )
}

/// `OPENRAILSRS_CAMERA_UNDERGROUND=1` — tunnel camera for Underground night rules (#142).
pub fn camera_underground_forced() -> bool {
    matches!(
        std::env::var("OPENRAILSRS_CAMERA_UNDERGROUND")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("1") | Some("true") | Some("on")
    )
}

// CPU texture resolution also runs on background loading workers, outside ECS.
// One viewer owns one scene; atomics publish the selected season and route sun
// without mutating process environment variables while worker threads run.
static SCENERY_SEASON: AtomicU32 = AtomicU32::new(1);
static SCENERY_SUN_Y: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static SCENERY_SNOW: AtomicU32 = AtomicU32::new(0);

pub fn set_scenery_snow(snow: bool) {
    SCENERY_SNOW.store(u32::from(snow), Ordering::Relaxed);
}

pub fn set_scenery_season(season: &str) {
    use openrailsrs_bevy_scenery::textures::Season;
    SCENERY_SEASON.store(Season::parse(season) as u32, Ordering::Relaxed);
    SCENERY_SUN_Y.store(1.0_f32.to_bits(), Ordering::Relaxed);
}

pub fn set_scenery_sun_y(sun_y: f32) {
    if sun_y.is_finite() {
        SCENERY_SUN_Y.store(sun_y.to_bits(), Ordering::Relaxed);
    }
}

/// Active scenery [`TextureEnvironment`] for WORLD/train textures (#142).
pub fn scenery_texture_environment(flags: TextureFlags) -> TextureEnvironment {
    use openrailsrs_bevy_scenery::textures::{Season, use_night_texture};
    let season = match SCENERY_SEASON.load(Ordering::Relaxed) {
        0 => Season::Spring,
        2 => Season::Autumn,
        3 => Season::Winter,
        _ => Season::Summer,
    };
    let night = if scenery_night_forced() {
        true
    } else {
        use_night_texture(
            flags,
            f32::from_bits(SCENERY_SUN_Y.load(Ordering::Relaxed)),
            camera_underground_forced(),
        )
    };
    TextureEnvironment {
        season,
        snow_weather: SCENERY_SNOW.load(Ordering::Relaxed) != 0
            && flags.intersects(
                TextureFlags::SNOW
                    | TextureFlags::SNOW_TRACK
                    | TextureFlags::SPRING_SNOW
                    | TextureFlags::AUTUMN_SNOW
                    | TextureFlags::WINTER_SNOW,
            ),
        night,
    }
}

/// Whether scenery is currently in daytime for night-subobj visibility (#95/#142).
pub fn scenery_is_day(flags: TextureFlags) -> bool {
    !scenery_night_forced()
        && f32::from_bits(SCENERY_SUN_Y.load(Ordering::Relaxed)) >= 0.0
        && !scenery_texture_environment(flags).night
}

/// Bevy asset handles for one renderable shape part.
#[derive(Clone, Debug)]
pub struct ShapePartAsset {
    pub prim_state_idx: i32,
    pub sub_object_idx: u32,
    /// Open Rails `SortIndex` (first file-order primitive in this part) (#102).
    pub sort_index: u32,
    pub cab_matrix_idx: Option<usize>,
    pub mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
    /// Open Rails cab shader (`or_cab.wesl`); preferred in cab spawn when set.
    pub or_cab_material: Option<Handle<crate::or_cab_material::OrCabMaterial>>,
    pub has_texture: bool,
    pub is_transparent: bool,
    /// Diagnostic metadata (cab / shape load).
    pub texture_name: Option<String>,
    pub shader_name: Option<String>,
    pub light_mat_idx: Option<i32>,
    /// MSTS uniform vertex tint when all verts share one colour (TexDiff).
    pub solid_color: Option<[f32; 3]>,
    pub lever_pivot_at_mesh_center: bool,
    pub lever_local_axis: Option<Vec3>,
    pub bounds_center: Option<Vec3>,
}

/// Bevy asset handles for a shape, including a combined mesh for fitting/bounds.
#[derive(Clone, Debug)]
pub struct ShapeRenderAsset {
    pub combined_mesh: Handle<Mesh>,
    pub parts: Vec<ShapePartAsset>,
    pub has_texture: bool,
    /// `.sd` `ESD_SubObj`: sub-object 1 is night-only geometry (#95).
    pub has_night_subobj: bool,
    /// `.sd` `ESD_Alternative_Texture` (+ trainset Underground) (#142).
    pub texture_flags: TextureFlags,
}

fn aabb_corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(min.x, max.y, max.z),
        Vec3::new(max.x, max.y, max.z),
    ]
}

/// Local transform for a vehicle `.s` mesh: authored shape origin at `offset_m`, unit scale.
///
/// Open Rails does **not** scale vehicle meshes to match `Size` / `length_m`, and does **not**
/// re-anchor meshes by AABB `min.z` / `min.y`. Those Size values control coupler spacing /
/// consist offsets only; mesh proportions and the shape origin stay as authored (plus any
/// Matrix3x3 baked into the shape hierarchy). Exterior and 3D cab share this frame so
/// `ORTS3DCabHeadPos` stays in the same local space as the body mesh.
pub fn vehicle_shape_local_transform(
    mesh: &Mesh,
    offset_m: f32,
    length_m: f32,
    flipped: bool,
) -> Transform {
    cab_shape_placement_transform(mesh, offset_m, length_m, flipped)
}

/// Shared exterior / 3D-cab vehicle frame: MSTS→train rotation, authored origin at `offset_m`.
///
/// The `mesh` argument is accepted for call-site symmetry but does **not** shift the frame
/// (no AABB front/ground compensation). `length_m` likewise does not affect mesh scale.
/// `flipped` applies `.con` Flip as +Y 180° after the MSTS→train basis (#130).
pub fn cab_shape_placement_transform(
    mesh: &Mesh,
    offset_m: f32,
    _length_m: f32,
    flipped: bool,
) -> Transform {
    let _ = mesh;
    vehicle_authored_frame_transform(offset_m, flipped)
}

/// Train-local vehicle frame with authored shape origin at `offset_m` (Open Rails parity).
///
/// When `flipped`, compose `Quat::from_rotation_y(π)` so local forward is reversed without
/// changing consist order / offsets (#130).
pub fn vehicle_authored_frame_transform(offset_m: f32, flipped: bool) -> Transform {
    let mut rotation = msts_shape_to_train_rotation();
    if flipped {
        rotation *= Quat::from_rotation_y(std::f32::consts::PI);
    }
    Transform {
        translation: Vec3::new(offset_m, 0.0, 0.0),
        rotation,
        scale: Vec3::ONE,
    }
}

/// Cab frame transform plus exterior child scale (always `1.0`; no length-fit).
///
/// Kept for call-site symmetry with the former length-fit path; exterior parts spawn at
/// unit scale under the frame.
pub fn vehicle_cab_frame_and_exterior_scale(
    mesh: &Mesh,
    offset_m: f32,
    length_m: f32,
    flipped: bool,
) -> (Transform, f32) {
    (
        cab_shape_placement_transform(mesh, offset_m, length_m, flipped),
        1.0,
    )
}

/// Union AABB of several meshes in their local space.
pub fn union_meshes_aabb(meshes: &[&Mesh]) -> Option<(Vec3, Vec3)> {
    let mut min_all = Vec3::splat(f32::INFINITY);
    let mut max_all = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for mesh in meshes {
        let Some((mn, mx)) = mesh_aabb(mesh) else {
            continue;
        };
        min_all = min_all.min(mn);
        max_all = max_all.max(mx);
        any = true;
    }
    any.then_some((min_all, max_all))
}

/// True when `point` lies inside an axis-aligned box (inclusive).
pub fn point_in_aabb(point: Vec3, min: Vec3, max: Vec3) -> bool {
    point.x >= min.x
        && point.x <= max.x
        && point.y >= min.y
        && point.y <= max.y
        && point.z >= min.z
        && point.z <= max.z
}

/// MSTS shape-file coordinates (`.s` points, `.eng` ORTS3DCabHeadPos) → Bevy mesh space.
/// Delegates to [`crate::coordinates::msts_shape_vec3_to_bevy`].
pub use crate::coordinates::msts_shape_vec3_to_bevy;

/// `ORTS3DCabHeadPos` inside the cab shape AABB (MSTS shape metres, unit scale).
pub fn orts_head_inside_cab_aabb(head_msts: Vec3, cab_meshes: &[&Mesh]) -> bool {
    let Some((min, max)) = union_meshes_aabb(cab_meshes) else {
        return false;
    };
    point_in_aabb(msts_shape_vec3_to_bevy(head_msts), min, max)
}

/// Same check after applying the lead-vehicle cab frame (train-local metres).
pub fn orts_head_inside_cab_train_space(
    head_msts: Vec3,
    exterior_mesh: &Mesh,
    cab_meshes: &[&Mesh],
    offset_m: f32,
    length_m: f32,
) -> bool {
    let frame = cab_shape_placement_transform(exterior_mesh, offset_m, length_m, false);
    let head_shape = msts_shape_vec3_to_bevy(head_msts);
    let head_train = frame.transform_point(head_shape);
    let Some((min, max)) = union_meshes_aabb(cab_meshes) else {
        return false;
    };
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for corner in aabb_corners(min, max) {
        let p = frame.transform_point(corner);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    point_in_aabb(head_train, mn, mx)
}

fn push_unique_path(candidates: &mut Vec<PathBuf>, path: PathBuf) {
    if path.is_dir() && !candidates.iter().any(|p| p == &path) {
        candidates.push(path);
    }
}

/// Open Rails `Content/` trainset folders for a vehicle (e.g. `RF_Blue_Pullman`).
pub fn or_content_trainset_roots(route_dir: &Path, trainset_name: &str) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(content) = route_dir.parent().and_then(Path::parent) {
        let candidate = content.join("TRAINS/TRAINSET").join(trainset_name);
        if let Some(path) = openrailsrs_formats::resolve_path_case_insensitive(&candidate) {
            push_unique_path(&mut roots, path);
        }
    }
    let Some(content) = msts_content_root() else {
        return roots;
    };
    let route_names = route_dir
        .file_name()
        .into_iter()
        .map(|n| n.to_string_lossy().into_owned())
        .chain([String::from("Chiltern")]);
    for route_name in route_names {
        for trains_sub in [
            "TRAINS/TRAINSET",
            "trains/trainset",
            "trains/TRAINSET",
            "Trains/Trainset",
        ] {
            push_unique_path(
                &mut roots,
                content
                    .join(&route_name)
                    .join(trains_sub)
                    .join(trainset_name),
            );
        }
    }
    for trains_sub in ["TRAINS/TRAINSET", "trains/trainset", "trains/TRAINSET"] {
        push_unique_path(&mut roots, content.join(trains_sub).join(trainset_name));
    }
    roots
}

/// Trainset folder name (`RF_Blue_Pullman`) from the first shape search hit.
pub fn trainset_name_from_shape_search(shape_dirs: &[&Path], shape_file: &str) -> Option<String> {
    for dir in shape_dirs {
        if resolve_shape_path(dir, shape_file).is_some() {
            return dir.file_name().map(|n| n.to_string_lossy().into_owned());
        }
    }
    None
}

/// Resolve a vehicle `.s`, preferring Open Rails Content over scenario stubs.
pub fn resolve_vehicle_shape_path(
    shape_dirs: &[&Path],
    shape_file: &str,
    route_dir: &Path,
) -> Option<PathBuf> {
    if let Some(name) = trainset_name_from_shape_search(shape_dirs, shape_file) {
        for root in or_content_trainset_roots(route_dir, &name) {
            if let Some(path) = resolve_shape_path(&root, shape_file) {
                return Some(path);
            }
        }
    }
    resolve_shape_path_in_dirs(shape_dirs, shape_file)
}

/// Cab interior: one part per (`sub_object`, `prim_state`); lever bones omit leaf from bake (#171).
///
/// Lever vertices: parent-chain bake → rebase to bone-local; entity `Transform` applies the
/// full leaf→root hierarchy exactly once (`static_hierarchy_chain_transform_cab` / anim).
///
/// Bindings follow authored `prim_state → vtx_state.imatrix` only (#146 / #172). Parts whose
/// matrix is in `lever_matrices` (CVF levers + MultiState) bake with omit-leaf + bone-local
/// rebase; MAIN desk geometry stays static.
pub fn build_mesh_parts_from_shape_lod_cab(
    shape: &ShapeFile,
    level: &DistanceLevel,
    lever_matrices: &HashSet<usize>,
) -> Vec<LoadedShapePart> {
    let default_normal = shape.normals.first().copied().unwrap_or(ShapeVec3 {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    });

    // Match OR `SortIndex = ++totalPrimitiveIndex` / WORLD path (#102 / #166): advance once
    // per file-order primitive even when the mesh is empty and skipped.
    let mut next_sort = 0u32;
    let mut parts = Vec::new();
    for (sub_idx, sub) in level.sub_objects.iter().enumerate() {
        for prim in sub.primitives.iter() {
            let sort_index = next_sort;
            next_sort += 1;
            let mut bounds_buffers = MeshBuffers::default();
            append_primitive_mesh_buffers(
                shape,
                level,
                sub,
                prim,
                default_normal,
                &mut bounds_buffers,
                None,
                false,
            );
            let (bounds_center, bounds_half_extent) = mesh_buffers_bounds(&bounds_buffers);
            let cab_matrix_idx =
                cab_matrix_for_prim(shape, sub_idx, sub, prim.prim_state_idx, lever_matrices);
            let matrix_needs_rebase =
                cab_matrix_idx.is_some_and(|idx| lever_matrices.contains(&idx));

            let mut buffers = MeshBuffers::default();
            // Authored chain start from vtx_state; omit leaf only for CVF-driven bones.
            let bake_start = cab_matrix_idx.map(|i| i as i32);
            append_primitive_mesh_buffers(
                shape,
                level,
                sub,
                prim,
                default_normal,
                &mut buffers,
                bake_start,
                matrix_needs_rebase, // omit leaf when this prim is a CVF-driven bone
            );
            let prim_state_idx = prim.prim_state_idx;
            let texture_file = texture_for_prim_state(shape, prim_state_idx);
            // UV orientation is canonical via `shape_uv_to_bevy` (OR authored u,v) — no
            // per-texture UV180 allowlist (#165).
            // Needle/overlay quads are authored coplanar with the dial face → z-fight
            // stripes at glancing angles. Nudge them along the normal toward the driver.
            if cab_instrument_needle_needs_offset(texture_file.as_deref(), &buffers.uvs) {
                offset_mesh_along_avg_normal(&mut buffers.positions, &buffers.normals, 0.0015);
            }
            if matrix_needs_rebase && let Some(idx) = cab_matrix_idx {
                // Omit-leaf bake left parent∘…∘root(v); undo parents → bone-local.
                let parent_bone = static_parent_hierarchy_chain_transform_cab(shape, idx);
                rebase_points_to_bone_local(&mut buffers.positions, parent_bone);
                rebase_vectors_to_bone_local(&mut buffers.normals, parent_bone);
            }
            let (mesh, solid_color) = match buffers.into_mesh_with_color() {
                Some(v) => v,
                None => continue,
            };
            let (alpha_test_mode, z_bias_raw, z_buf_mode) = shape
                .prim_states
                .get(prim_state_idx.max(0) as usize)
                .map(|ps| {
                    (
                        ps.alpha_test_mode,
                        ps.z_bias.map(|z| z as f32),
                        ps.z_buf_mode,
                    )
                })
                .unwrap_or((-1, None, -1));
            let z_bias = Some(clamp_msts_z_bias_for_bevy(z_bias_raw, None));
            parts.push(LoadedShapePart {
                prim_state_idx,
                sub_object_idx: sub_idx as u32,
                sort_index,
                cab_matrix_idx,
                mesh,
                texture_file,
                shader_name: shader_name_for_prim_state(shape, prim_state_idx),
                solid_color,
                alpha_test_mode,
                z_bias,
                z_buf_mode,
                light_mat_idx: light_mat_idx_for_prim_state(shape, prim_state_idx),
                tex_addr_mode: shape.tex_addr_mode_for_prim_state(prim_state_idx),
                mip_map_lod_bias: Some(shape.mip_map_lod_bias_for_prim_state(prim_state_idx)),
                bounds_center: Some(bounds_center),
                bounds_half_extent: Some(bounds_half_extent),
                lever_pivot_at_mesh_center: false,
                lever_local_axis: None,
            });
        }
    }

    parts
}

fn cab_uv_span(uvs: &[Vec2]) -> Option<(f32, f32)> {
    if uvs.is_empty() {
        return None;
    }
    let (mut min_u, mut max_u) = (f32::MAX, f32::MIN);
    let (mut min_v, mut max_v) = (f32::MAX, f32::MIN);
    for uv in uvs {
        min_u = min_u.min(uv.x);
        max_u = max_u.max(uv.x);
        min_v = min_v.min(uv.y);
        max_v = max_v.max(uv.y);
    }
    Some((max_u - min_u, max_v - min_v))
}

/// Small UV islands on Instruments*.ace (needles / overlays), not the full dial face.
fn cab_instrument_needle_needs_offset(texture: Option<&str>, uvs: &[Vec2]) -> bool {
    let Some(name) = texture else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if !lower.contains("instrument") {
        return false;
    }
    cab_uv_span(uvs).is_some_and(|(du, dv)| du <= 0.5 || dv <= 0.5)
}

fn offset_mesh_along_avg_normal(positions: &mut [Vec3], normals: &[Vec3], meters: f32) {
    if positions.is_empty() || normals.is_empty() {
        return;
    }
    let mut sum = Vec3::ZERO;
    for n in normals {
        sum += *n;
    }
    let dir = sum.normalize_or_zero();
    if dir.length_squared() < 1e-8 {
        return;
    }
    let delta = dir * meters;
    for p in positions.iter_mut() {
        *p += delta;
    }
}

/// CVF matrix for one cab primitive — **authored** hierarchy only (#146 / #172).
///
/// Bind only when `vtx_state.matrix_idx` names a CVF-driven bone (≠ MAIN/0).
/// Never promote MAIN desk geometry by texture, proximity, or AABB heuristics.
pub fn cab_matrix_for_prim(
    shape: &ShapeFile,
    _sub_idx: usize,
    _sub: &openrailsrs_formats::SubObject,
    prim_state_idx: i32,
    lever_matrices: &HashSet<usize>,
) -> Option<usize> {
    let idx = crate::cab_cvf::matrix_idx_for_prim_state(shape, prim_state_idx)?;
    if idx != 0 && lever_matrices.contains(&idx) {
        Some(idx)
    } else {
        None
    }
}

pub fn matrix_pivot_bevy(shape: &ShapeFile, matrix_idx: usize) -> Option<Vec3> {
    shape.matrices.get(matrix_idx).map(|m| {
        let r = &m.matrix.rows[3];
        openrailsrs_bevy_scenery::shapes::shape_point_to_bevy(openrailsrs_formats::Vec3 {
            x: r[0],
            y: r[1],
            z: r[2],
        })
    })
}

/// ACE → GPU image with dark-atlas normalization for world / train scenery.
///
/// Preserves the ACE mip chain (same as cab / render3d) so anisotropic filtering
/// can kill ballast/track moiré at glancing angles.
pub fn ace_to_scenery_image(ace: &AceFile) -> (Image, bool) {
    let (rgba, brightened) = brighten_dark_ace_rgba(&ace.mip0);
    let image = if brightened {
        scenery_ace_brightened_to_image(ace, &rgba, None, None)
    } else {
        openrailsrs_bevy_scenery::textures::ace_to_image_with_sampler(ace, None, None)
    };
    (image, brightened)
}

/// Cab ACE with pixel brighten applied to every mip level (opt-in `CAB_BRIGHTEN`).
fn cab_ace_brightened_to_image(
    ace: &AceFile,
    bright_mip0: &[u8],
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
) -> Image {
    ace_brightened_mips_to_image(
        ace,
        bright_mip0,
        tex_addr_mode,
        mip_map_lod_bias,
        brighten_cab_ace_rgba,
    )
}

/// Preserve native cab mipmaps and the optional debug albedo lift.
pub(crate) fn cab_ace_to_image(ace: &AceFile) -> (Image, bool) {
    let (rgba, brightened) = brighten_cab_ace_rgba(&ace.mip0);
    let image = if brightened {
        cab_ace_brightened_to_image(ace, &rgba, None, None)
    } else {
        openrailsrs_bevy_scenery::textures::ace_to_image_with_sampler(ace, None, None)
    };
    (image, brightened)
}

/// Scenery ACE with dark-atlas brighten on every mip (keeps anisotropic mip chain).
fn scenery_ace_brightened_to_image(
    ace: &AceFile,
    bright_mip0: &[u8],
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
) -> Image {
    ace_brightened_mips_to_image(
        ace,
        bright_mip0,
        tex_addr_mode,
        mip_map_lod_bias,
        brighten_dark_ace_rgba,
    )
}

fn ace_brightened_mips_to_image(
    ace: &AceFile,
    bright_mip0: &[u8],
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
    brighten: fn(&[u8]) -> (Vec<u8>, bool),
) -> Image {
    let mut data = Vec::new();
    let mut mip_count = 1u32;
    if ace.mips.is_empty() {
        data.extend_from_slice(bright_mip0);
    } else {
        mip_count = ace.mips.len() as u32;
        for (i, mip) in ace.mips.iter().enumerate() {
            if i == 0 {
                data.extend_from_slice(bright_mip0);
            } else {
                let (rgba, _) = brighten(&mip.rgba);
                data.extend_from_slice(&rgba);
            }
        }
    }
    // See `ace_to_image_with_sampler`: concatenated mips bypass `Image::new` size assert.
    let mut image = Image::new_uninit(
        Extent3d {
            width: ace.width,
            height: ace.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.data = Some(data);
    if mip_count > 1 {
        image.texture_descriptor.mip_level_count = mip_count;
    }
    openrailsrs_bevy_scenery::textures::apply_msts_texture_sampler(
        &mut image,
        tex_addr_mode,
        mip_map_lod_bias,
    );
    image
}

fn texture_cache_addr_key(tex_addr_mode: Option<i32>) -> i32 {
    texture_cache_sampler_key(tex_addr_mode, None)
}

/// Pack address mode + quantized mip bias into the image cache key (#108).
pub(crate) fn texture_cache_sampler_key(
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
) -> i32 {
    let addr = tex_addr_mode.unwrap_or(1).clamp(0, 15);
    let bias_cents = (mip_map_lod_bias.unwrap_or(-3.0) * 100.0).round() as i32;
    addr + bias_cents.saturating_mul(16)
}

/// Decode a DDS file from raw bytes into a Bevy GPU image (keeps block compression).
pub fn decode_dds_to_image(bytes: &[u8]) -> Result<Image, String> {
    decode_dds_to_image_with_addr(bytes, None)
}

pub fn decode_dds_to_image_with_addr(
    bytes: &[u8],
    tex_addr_mode: Option<i32>,
) -> Result<Image, String> {
    decode_dds_to_image_with_sampler(bytes, tex_addr_mode, None)
}

pub fn decode_dds_to_image_with_sampler(
    bytes: &[u8],
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
) -> Result<Image, String> {
    openrailsrs_bevy_scenery::textures::decode_dds_to_image_with_sampler(
        bytes,
        tex_addr_mode,
        mip_map_lod_bias,
    )
}

/// Decode DDS mip0 to uncompressed RGBA8 (reliable alpha blend in custom shaders).
pub fn decode_dds_to_rgba_image(bytes: &[u8]) -> Result<Image, String> {
    decode_dds_to_rgba_image_with_addr(bytes, None)
}

pub fn decode_dds_to_rgba_image_with_addr(
    bytes: &[u8],
    tex_addr_mode: Option<i32>,
) -> Result<Image, String> {
    decode_dds_to_rgba_image_with_sampler(bytes, tex_addr_mode, None)
}

pub fn decode_dds_to_rgba_image_with_sampler(
    bytes: &[u8],
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
) -> Result<Image, String> {
    use image::ImageFormat;
    let dyn_img =
        image::load_from_memory_with_format(bytes, ImageFormat::Dds).map_err(|e| e.to_string())?;
    let rgba = dyn_img.to_rgba8();
    let mut image = Image::new(
        Extent3d {
            width: rgba.width(),
            height: rgba.height(),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba.into_raw(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    openrailsrs_bevy_scenery::textures::apply_msts_texture_sampler(
        &mut image,
        tex_addr_mode,
        mip_map_lod_bias,
    );
    Ok(image)
}

/// Optional MSTS install root (`Content/`) for `GLOBAL/SHAPES` lookup.
pub fn msts_content_root() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("OPENRAILSRS_MSTS_CONTENT") {
        let path = PathBuf::from(env);
        if path.is_dir() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME")?;
    for rel in [
        "Documentos/Open Rails/Content",
        "Documents/Open Rails/Content",
    ] {
        let path = PathBuf::from(&home).join(rel);
        if path.is_dir() {
            return Some(path);
        }
    }
    None
}

/// All candidate MSTS/OR `Content/` roots (`OPENRAILSRS_MSTS_CONTENT` first, then default installs).
pub fn msts_content_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push = |path: PathBuf| {
        if path.is_dir() && !roots.iter().any(|r| r == &path) {
            roots.push(path);
        }
    };
    if let Ok(env) = std::env::var("OPENRAILSRS_MSTS_CONTENT") {
        push(PathBuf::from(env));
    }
    if let Some(home) = std::env::var_os("HOME") {
        for rel in [
            "Documentos/Open Rails/Content",
            "Documents/Open Rails/Content",
        ] {
            push(PathBuf::from(&home).join(rel));
        }
    }
    roots
}

fn msts_root_for_route(route_dir: &Path) -> PathBuf {
    msts_content_root().unwrap_or_else(|| route_dir.to_path_buf())
}

/// All `GLOBAL/` asset roots under MSTS Content (OR uses per-route-pack trees like `Chiltern/GLOBAL/`).
pub fn global_assets_dirs(route_dir: &Path) -> Vec<PathBuf> {
    let content = msts_root_for_route(route_dir);
    openrailsrs_bevy_scenery::textures::global_assets_dirs(route_dir, &content)
}

/// Route directory plus route-pack and root `GLOBAL` trees from [`msts_content_root`].
///
/// Orden: **ruta → pack → GLOBAL** (sin `sort`, para preservar precedencia).
pub fn shape_search_dirs(route_dir: &Path) -> Vec<PathBuf> {
    openrailsrs_bevy_scenery::textures::shape_search_dirs(
        route_dir,
        &msts_root_for_route(route_dir),
    )
}

/// First `GLOBAL/` root, if any (legacy helper).
pub fn global_assets_dir() -> Option<PathBuf> {
    msts_content_root()
        .map(|root| root.join("GLOBAL"))
        .filter(|p| p.is_dir())
}

/// Directories to search for `.ace` textures given a resolved shape path.
pub fn texture_search_dirs_for_shape(shape_path: &Path, route_dir: &Path) -> Vec<PathBuf> {
    openrailsrs_bevy_scenery::textures::texture_search_dirs_for_shape(
        shape_path,
        route_dir,
        &msts_root_for_route(route_dir),
    )
}

/// Texture search dirs for CVF sprites / cab panel ACE.
///
/// Restricted to the trainset cab folders so a missing `cab.ace` does not
/// silently resolve to another loco under Content/ (#152 follow-up).
pub fn cvf_texture_search_dirs(cvf_or_shape_path: &Path, _route_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(cab_dir) = cvf_or_shape_path.parent() {
        if cab_dir.is_dir() {
            dirs.push(cab_dir.to_path_buf());
        }
        if let Some(trainset) = cab_dir.parent() {
            if trainset.is_dir() {
                dirs.push(trainset.to_path_buf());
            }
            for name in ["CabView", "Cabview", "CABVIEW", "Cabview3d", "CABVIEW3D"] {
                let sibling = trainset.join(name);
                if sibling.is_dir() {
                    dirs.push(sibling);
                }
            }
        }
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Resolve a CVF `Graphic` path (`hornlever.ace`, `../../KIHA31/CabView/foo.ace`, …).
pub fn resolve_cvf_graphic_path(
    search_dirs: &[&Path],
    cab_dir: &Path,
    graphic: &str,
) -> Option<PathBuf> {
    let g = graphic.trim().trim_matches('"');
    if g.is_empty() {
        return None;
    }
    let normalized = g.replace('\\', "/");
    if normalized.contains("..") {
        let mut path = cab_dir.to_path_buf();
        for part in normalized.split('/') {
            match part {
                ".." => {
                    path.pop();
                }
                "." | "" => {}
                other => path.push(other),
            }
        }
        if path.is_file() {
            return Some(path);
        }
        if let Some(resolved) = openrailsrs_formats::resolve_path_case_insensitive(&path)
            && resolved.is_file()
        {
            return Some(resolved);
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Some(found) = resolve_cab_day_texture_path(search_dirs, name)
        {
            return Some(found);
        }
    }
    resolve_cab_day_texture_path(search_dirs, g)
}

// Cab lighting chooses its variation explicitly. A day lookup must remain
// daytime even when the outdoor scenery is currently selecting NIGHT.
fn resolve_cab_day_texture_path(dirs: &[&Path], name: &str) -> Option<PathBuf> {
    openrailsrs_bevy_scenery::textures::resolve_texture_path_in_dirs(
        dirs,
        name,
        &TextureEnvironment::summer_day(),
        TextureFlags::from_raw(TextureFlags::NONE),
    )
}

/// Prefer the original NIGHT/CABLIGHT variation next to the authored day ACE.
pub fn resolve_cvf_graphic_path_night(
    search_dirs: &[&Path],
    cab_dir: &Path,
    graphic: &str,
    night: bool,
) -> Option<PathBuf> {
    resolve_cvf_graphic_path_lighting(search_dirs, cab_dir, graphic, night, false)
}

/// OR uses CABLIGHT in darkness when the cab light is on. Without that
/// directory it uses the day texture; an absent file within CABLIGHT falls
/// back to NIGHT. Daytime always retains the day texture.
pub fn resolve_cvf_graphic_path_lighting(
    search_dirs: &[&Path],
    cab_dir: &Path,
    graphic: &str,
    night: bool,
    cab_light: bool,
) -> Option<PathBuf> {
    let day = resolve_cvf_graphic_path(search_dirs, cab_dir, graphic);
    if !night {
        return day;
    }
    let normalized = graphic.trim().trim_matches('"').replace('\\', "/");
    let name = Path::new(&normalized).file_name()?;
    let mut dirs: Vec<&Path> = day.as_ref().and_then(|p| p.parent()).into_iter().collect();
    dirs.extend_from_slice(search_dirs);
    let variant = |folder: &str| {
        dirs.iter().find_map(|dir| {
            openrailsrs_formats::resolve_path_case_insensitive(&dir.join(folder).join(name))
                .filter(|p| p.is_file())
        })
    };
    if cab_light {
        if let Some(light) = variant("CABLIGHT") {
            return Some(light);
        }
        let has_light_dir = dirs.iter().any(|dir| {
            openrailsrs_formats::resolve_path_case_insensitive(&dir.join("CABLIGHT"))
                .is_some_and(|p| p.is_dir())
        });
        if !has_light_dir {
            return day;
        }
    }
    variant("NIGHT").or(day)
}

/// `OPENRAILSRS_CAB_NIGHT=1` forces night ACE lookup (OR dark / underground).
pub fn cab_night_textures_enabled() -> bool {
    match std::env::var("OPENRAILSRS_CAB_NIGHT") {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => f32::from_bits(SCENERY_SUN_Y.load(Ordering::Relaxed)) < 0.0,
    }
}

/// Basename of a `.w` `FileName` (strips `SHAPES\\foo.s` / `foo.s`).
pub fn shape_file_basename(file_name: &str) -> &str {
    openrailsrs_bevy_scenery::textures::shape_file_basename(file_name)
}

/// Resolve `SHAPES/foo.s` under the route directory (case-insensitive on Linux).
pub fn resolve_shape_path(route_dir: &Path, file_name: &str) -> Option<PathBuf> {
    openrailsrs_bevy_scenery::textures::resolve_shape_path(route_dir, file_name)
}

/// Search several asset roots (route dir, scenario dir, …) for a shape file.
pub fn resolve_shape_path_in_dirs(dirs: &[&Path], file_name: &str) -> Option<PathBuf> {
    openrailsrs_bevy_scenery::textures::resolve_shape_path_in_dirs(dirs, file_name)
}

/// Resolve using a pre-built index first, then fall back to per-directory search.
pub fn resolve_shape_path_with_index(
    index: &HashMap<String, PathBuf>,
    dirs: &[&Path],
    file_name: &str,
) -> Option<PathBuf> {
    openrailsrs_bevy_scenery::textures::resolve_shape_path_with_index(index, dirs, file_name)
}

/// Resolve `TEXTURES/foo.ace` under one asset root directory.
pub fn resolve_texture_path(route_dir: &Path, file_name: &str) -> Option<PathBuf> {
    resolve_texture_path_with_flags(
        route_dir,
        file_name,
        TextureFlags::from_raw(TextureFlags::NONE),
    )
}

/// Resolve with shape `.sd` flags (Night/Underground) (#142).
pub fn resolve_texture_path_with_flags(
    route_dir: &Path,
    file_name: &str,
    flags: TextureFlags,
) -> Option<PathBuf> {
    let env = scenery_texture_environment(flags);
    let flags = if env.night {
        flags.with(TextureFlags::NIGHT)
    } else {
        flags
    };
    openrailsrs_bevy_scenery::textures::resolve_texture_path(route_dir, file_name, &env, flags)
}

/// Search several asset roots for `TEXTURES/foo.ace`, returning the first match.
///
/// Use this instead of `resolve_texture_path` when a shape may live in a
/// directory other than the route root (e.g. a trainset folder).
pub fn resolve_texture_path_in_dirs(dirs: &[&Path], file_name: &str) -> Option<PathBuf> {
    resolve_texture_path_in_dirs_with_flags(
        dirs,
        file_name,
        TextureFlags::from_raw(TextureFlags::NONE),
    )
}

/// Like [`resolve_texture_path_in_dirs`] with Night/Underground flags (#142).
pub fn resolve_texture_path_in_dirs_with_flags(
    dirs: &[&Path],
    file_name: &str,
    flags: TextureFlags,
) -> Option<PathBuf> {
    let env = scenery_texture_environment(flags);
    // Night folder search requires the Night bit (`texture_path_candidates`).
    let flags = if env.night {
        flags.with(TextureFlags::NIGHT)
    } else {
        flags
    };
    openrailsrs_bevy_scenery::textures::resolve_texture_path_in_dirs(dirs, file_name, &env, flags)
}

/// Root folder for a vehicle / cab shape's textures (viewer train/cab layout).
///
/// MSTS/Open Rails trainsets appear in both layouts:
/// - `<trainset>/SHAPES/car.s` with textures in `<trainset>/TEXTURES/`
/// - `<trainset>/car.s` with textures directly in `<trainset>/`
/// - `<trainset>/Cabview3d/cab.s` → trainset root (cab-specific; not in bevy-scenery)
///
/// Open Rails passes this as `ReferencePath` on `SharedShape`; exterior textures
/// resolve as `{ReferencePath}\{imageName}`, **not** from route `TEXTURES/`.
pub fn vehicle_texture_root_for_shape_path(shape_path: &Path) -> Option<&Path> {
    let parent = shape_path.parent()?;
    if parent
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("SHAPES")
                || name.eq_ignore_ascii_case("CABVIEW3D")
                || name.eq_ignore_ascii_case("CABVIEW")
                || name.eq_ignore_ascii_case("CabView")
        })
    {
        parent.parent()
    } else {
        Some(parent)
    }
}

/// Texture search order for rolling-stock shapes (live train, replay markers).
///
/// Matches Open Rails `SharedShape.ReferencePath` + `GLOBAL` fallback — wagon folder
/// first, route `TEXTURES/` only as last resort (OR never uses route for ReferencePath).
pub fn vehicle_texture_search_dirs(shape_path: &Path, route_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(root) = vehicle_texture_root_for_shape_path(shape_path) {
        dirs.push(root.to_path_buf());
    }
    for global in global_assets_dirs(route_dir) {
        if !dirs.iter().any(|d| d.as_path() == global.as_path()) {
            dirs.push(global);
        }
    }
    if !dirs.iter().any(|d| d.as_path() == route_dir) {
        dirs.push(route_dir.to_path_buf());
    }
    dirs
}

/// Load and decode an `.ace` file into a Bevy image (mip 0 only).
pub fn load_ace_image(route_dir: &Path, file_name: &str) -> Option<Image> {
    load_ace_image_with_flags(
        route_dir,
        file_name,
        TextureFlags::from_raw(TextureFlags::NONE),
    )
}

pub fn load_ace_image_with_flags(
    route_dir: &Path,
    file_name: &str,
    flags: TextureFlags,
) -> Option<Image> {
    let path = resolve_texture_path_with_flags(route_dir, file_name, flags)?;
    if scenery_materials_lit()
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dds") || e.eq_ignore_ascii_case("ktx2"))
    {
        return openrailsrs_bevy_scenery::texture_cache::load(
            &path,
            openrailsrs_bevy_scenery::gpu_textures::device_texture_formats(),
            None,
            None,
        )
        .ok()
        .map(|loaded| loaded.image);
    }
    let ace = read_ace(&path).ok()?;
    Some(ace_to_scenery_image(&ace).0)
}

/// Load a shape and prepare Bevy mesh/material handles for each `prim_state` part.
///
/// `texture_dirs` is searched in order for `TEXTURES/<name>.ace`.  Pass at
/// least `&[route_dir]`; for trainset shapes also include the trainset root so
/// that textures stored alongside the rolling stock are found.
#[allow(clippy::too_many_arguments)]
pub fn load_shape_render_asset_from_path(
    shape_path: &Path,
    texture_dirs: &[&Path],
    camera_distance_m: Option<f32>,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    fallback_color: Color,
    train_exterior: bool,
) -> Option<ShapeRenderAsset> {
    load_shape_render_asset_and_file_from_path(
        shape_path,
        texture_dirs,
        camera_distance_m,
        meshes,
        images,
        materials,
        texture_cache,
        fallback_color,
        train_exterior,
    )
    .map(|(asset, _)| asset)
}

/// Like [`load_shape_render_asset_from_path`] but also returns the parsed [`ShapeFile`]
/// for rolling-stock exterior animation (#40) without a second disk parse.
#[allow(clippy::too_many_arguments)]
pub fn load_shape_render_asset_and_file_from_path(
    shape_path: &Path,
    texture_dirs: &[&Path],
    camera_distance_m: Option<f32>,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    fallback_color: Color,
    train_exterior: bool,
) -> Option<(ShapeRenderAsset, ShapeFile)> {
    if train_exterior {
        set_train_shape_debug_scope(true);
    }
    let (shape, loaded) = load_shape_file_and_loaded(shape_path, camera_distance_m)?;
    let pbr = load_shape_pbr_sidecar(shape_path);
    let result = shape_render_asset_from_loaded(
        loaded,
        texture_dirs,
        meshes,
        images,
        materials,
        None,
        texture_cache,
        fallback_color,
        None,
        false,
        train_exterior,
        pbr.as_ref(),
        texture_flags_for_shape(shape_path),
    );
    if train_exterior {
        set_train_shape_debug_scope(false);
    }
    Some((result, shape))
}

/// Cab `CABVIEW3D` shapes: lit PBR + cab alpha/brighten (Bevy forward path; not unlit).
#[allow(clippy::too_many_arguments)]
pub fn load_cab_interior_render_asset_from_path(
    shape_path: &Path,
    texture_dirs: &[&Path],
    camera_distance_m: Option<f32>,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    or_materials: &mut Assets<crate::or_cab_material::OrCabMaterial>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    fallback_color: Color,
    lever_matrices: &HashSet<usize>,
) -> Option<ShapeRenderAsset> {
    let loaded = load_cab_shape_from_path(shape_path, camera_distance_m, lever_matrices)?;
    // Cab interior uses OrCabMaterial / no PBR normal-map path (#44).
    Some(shape_render_asset_from_loaded(
        loaded,
        texture_dirs,
        meshes,
        images,
        materials,
        Some(or_materials),
        texture_cache,
        fallback_color,
        Some(true),
        true,
        false,
        None,
        TextureFlags::from_raw(TextureFlags::NIGHT),
    ))
}

/// Turn parsed shape geometry into Bevy asset handles (main thread — touches `Assets`).
#[allow(clippy::too_many_arguments)]
pub fn shape_render_asset_from_loaded(
    loaded: LoadedShape,
    texture_dirs: &[&Path],
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    or_materials: Option<&mut Assets<crate::or_cab_material::OrCabMaterial>>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    fallback_color: Color,
    lit_override: Option<bool>,
    cab_interior: bool,
    train_exterior: bool,
    pbr: Option<&ShapePbrSidecar>,
    texture_flags: TextureFlags,
) -> ShapeRenderAsset {
    shape_render_asset_from_loaded_with_ace_cache(
        loaded,
        texture_dirs,
        meshes,
        images,
        materials,
        or_materials,
        texture_cache,
        &HashMap::new(),
        fallback_color,
        lit_override,
        cab_interior,
        train_exterior,
        pbr,
        texture_flags,
    )
}

/// Like [`shape_render_asset_from_loaded`] but uses a pre-decoded ACE cache (from parallel prefetch).
#[allow(clippy::too_many_arguments)]
pub fn shape_render_asset_from_loaded_with_ace_cache(
    mut loaded: LoadedShape,
    texture_dirs: &[&Path],
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    mut or_materials: Option<&mut Assets<crate::or_cab_material::OrCabMaterial>>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    ace_cache: &dyn ShapeTextureSource,
    fallback_color: Color,
    lit_override: Option<bool>,
    cab_interior: bool,
    train_exterior: bool,
    pbr: Option<&ShapePbrSidecar>,
    texture_flags: TextureFlags,
) -> ShapeRenderAsset {
    let triangle_count_total: usize = loaded
        .parts
        .iter()
        .map(|p| mesh_position_count(&p.mesh) / 3)
        .sum();
    // A combined bounds mesh is never drawn when individual authored parts
    // exist. Keep a CPU bounds proxy instead of uploading the whole object
    // twice; part meshes retain every original vertex and material.
    let combined_mesh = if loaded.parts.is_empty() {
        crate::shared_geometry::add(meshes, loaded.mesh)
    } else {
        let bounds = loaded
            .mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|a| a.as_float3());
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        if let Some(points) = bounds {
            for point in points {
                let p = Vec3::from_array(*point);
                min = min.min(p);
                max = max.max(p);
            }
        }
        let corners = (0..8)
            .map(|i| {
                [
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                ]
            })
            .collect::<Vec<_>>();
        let mut mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::PointList,
            bevy::asset::RenderAssetUsages::MAIN_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, corners);
        meshes.add(mesh)
    };

    let mut has_any_texture = false;
    let mut parts = Vec::with_capacity(loaded.parts.len().max(1));
    if loaded.parts.is_empty() {
        let (material, or_cab_material, has_texture, is_transparent, _) =
            material_for_shape_texture(
                texture_dirs,
                loaded.texture_file.as_deref(),
                None,
                -1, // no prim_state for combined fallback
                None,
                -1,
                images,
                materials,
                or_materials.as_deref_mut(),
                texture_cache,
                ace_cache,
                fallback_color,
                lit_override,
                None,
                cab_interior,
                train_exterior,
                None,
                None,
                None,
                texture_flags,
            );
        has_any_texture |= has_texture;
        parts.push(ShapePartAsset {
            prim_state_idx: -1,
            sub_object_idx: u32::MAX,
            sort_index: 0,
            cab_matrix_idx: None,
            mesh: combined_mesh.clone(),
            material,
            or_cab_material,
            has_texture,
            is_transparent,
            texture_name: loaded.texture_file.clone(),
            shader_name: None,
            light_mat_idx: None,
            solid_color: None,
            lever_pivot_at_mesh_center: false,
            lever_local_axis: None,
            bounds_center: None,
        });
    }
    for part in &mut loaded.parts {
        let tri_count = mesh_position_count(&part.mesh) / 3;
        let z_bias = part
            .z_bias
            .map(|z| z + sort_index_depth_nudge(part.sort_index));
        let (material, or_cab_material, has_texture, is_transparent, dual_blend) =
            material_for_shape_texture(
                texture_dirs,
                part.texture_file.as_deref(),
                part.shader_name.as_deref(),
                part.alpha_test_mode,
                z_bias,
                part.z_buf_mode,
                images,
                materials,
                or_materials.as_deref_mut(),
                texture_cache,
                ace_cache,
                fallback_color,
                lit_override,
                part.solid_color,
                cab_interior,
                train_exterior,
                part.light_mat_idx,
                part.tex_addr_mode,
                part.mip_map_lod_bias,
                texture_flags,
            );
        let mut mesh = if debug_shape_stats_enabled() {
            // The diagnostic prints the source mesh sizes at the end.
            part.mesh.clone()
        } else {
            // This function owns the prepared object. Moving each part into
            // Assets avoids copying every vertex/index again on the UI thread.
            let empty = Mesh::new(part.mesh.primitive_topology(), part.mesh.asset_usage);
            std::mem::replace(&mut part.mesh, empty)
        };
        // StandardMaterial + sidecar only (skip OrCab / no albedo) — #44.
        if or_cab_material.is_none()
            && !cab_interior
            && let (Some(sidecar), Some(albedo)) = (pbr, part.texture_file.as_deref())
            && let Some(nm_name) = sidecar.normal_map_for_albedo(albedo)
            && ensure_tangents_for_normal_mapping(&mut mesh)
            && let Some(nm_handle) = load_normal_map_image_handle(
                texture_dirs,
                nm_name,
                images,
                texture_cache,
                ace_cache,
                part.tex_addr_mode,
            )
            && let Some(mut mat) = materials.get_mut(&material)
        {
            apply_standard_normal_map(&mut mat, nm_handle, sidecar.flip_normal_map_y);
        }
        if debug_materials_enabled()
            && let Some(mat) = materials.get(&material)
        {
            log_shape_material_debug(
                &ShapeMaterialDebugCtx {
                    shape_name: None,
                    prim_state_idx: part.prim_state_idx,
                    prim_state_name: None,
                    shader_name: part.shader_name.clone(),
                    texture_name: part.texture_file.clone(),
                },
                mat.alpha_mode,
                part.z_bias,
                mat.depth_bias,
                part.z_buf_mode,
                part.alpha_test_mode,
                tri_count,
            );
        }
        has_any_texture |= has_texture;
        let mesh_handle = crate::shared_geometry::add(meshes, mesh);
        parts.push(ShapePartAsset {
            prim_state_idx: part.prim_state_idx,
            sub_object_idx: part.sub_object_idx,
            sort_index: part.sort_index,
            cab_matrix_idx: part.cab_matrix_idx,
            mesh: mesh_handle.clone(),
            material: material.clone(),
            or_cab_material,
            has_texture,
            is_transparent,
            texture_name: part.texture_file.clone(),
            shader_name: part.shader_name.clone(),
            light_mat_idx: part.light_mat_idx,
            solid_color: part.solid_color,
            lever_pivot_at_mesh_center: part.lever_pivot_at_mesh_center,
            lever_local_axis: part.lever_local_axis,
            bounds_center: part.bounds_center,
        });
        // OR BlendATexDiff second pass: soft alpha with depth read (#101).
        if dual_blend && let Some(base) = materials.get(&material) {
            let blend_mat = openrailsrs_bevy_scenery::shapes::scenery_blend_followup(base);
            let blend_handle = materials.add(blend_mat);
            parts.push(ShapePartAsset {
                prim_state_idx: part.prim_state_idx,
                sub_object_idx: part.sub_object_idx,
                sort_index: part.sort_index,
                cab_matrix_idx: part.cab_matrix_idx,
                mesh: mesh_handle,
                material: blend_handle,
                or_cab_material: None,
                has_texture,
                is_transparent: true,
                texture_name: part.texture_file.clone(),
                shader_name: part.shader_name.clone(),
                light_mat_idx: part.light_mat_idx,
                solid_color: part.solid_color,
                lever_pivot_at_mesh_center: part.lever_pivot_at_mesh_center,
                lever_local_axis: part.lever_local_axis,
                bounds_center: part.bounds_center,
            });
        }
    }

    let asset = ShapeRenderAsset {
        combined_mesh,
        parts,
        has_texture: has_any_texture,
        has_night_subobj: false,
        texture_flags: TextureFlags::from_raw(TextureFlags::NONE),
    };
    if debug_shape_stats_enabled() {
        log_shape_render_stats(&loaded.parts, triangle_count_total, &asset, materials);
    }
    asset
}

fn log_shape_render_stats(
    source_parts: &[LoadedShapePart],
    triangle_count: usize,
    asset: &ShapeRenderAsset,
    materials: &Assets<StandardMaterial>,
) {
    let mut opaque = 0usize;
    let mut blend = 0usize;
    let mut mask = 0usize;
    let mut suspicious_z = 0usize;
    for part in &asset.parts {
        if let Some(mat) = materials.get(&part.material) {
            match mat.alpha_mode {
                AlphaMode::Opaque => opaque += 1,
                AlphaMode::Blend
                | AlphaMode::Add
                | AlphaMode::Premultiplied
                | AlphaMode::Multiply
                | AlphaMode::AlphaToCoverage => blend += 1,
                AlphaMode::Mask(_) => mask += 1,
            }
            if mat.depth_bias.abs() > MSTS_Z_BIAS_CLAMP {
                suspicious_z += 1;
            }
        }
    }
    viewer_log!(
        "openrailsrs-viewer3d: shape-stats parts={} triangles={} textures={} \
         alpha opaque={opaque} blend={blend} mask={mask} suspicious_z_bias={suspicious_z} \
         mesh_valid={}",
        asset.parts.len(),
        triangle_count,
        asset.parts.iter().filter(|p| p.has_texture).count(),
        source_parts
            .iter()
            .all(|p| mesh_triangle_list_valid(&p.mesh))
    );
}

/// Resolve on-disk paths for every ACE referenced by a parsed shape.
pub fn collect_loaded_shape_texture_paths(
    loaded: &LoadedShape,
    texture_dirs: &[&Path],
) -> Vec<PathBuf> {
    collect_loaded_shape_texture_paths_with_flags(loaded, texture_dirs, TextureFlags::from_raw(0))
}

pub fn collect_loaded_shape_texture_paths_with_flags(
    loaded: &LoadedShape,
    texture_dirs: &[&Path],
    flags: TextureFlags,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut names = Vec::new();
    if let Some(name) = loaded.texture_file.as_deref() {
        names.push(name);
    }
    for part in &loaded.parts {
        if let Some(name) = part.texture_file.as_deref() {
            names.push(name);
        }
    }
    for name in names {
        if let Some(path) = resolve_texture_path_in_dirs_with_flags(texture_dirs, name, flags) {
            paths.push(path);
        }
    }
    paths
}

/// Append normal-map ACE/DDS paths from an optional PBR sidecar (#44).
pub fn collect_pbr_normal_map_texture_paths(
    pbr: Option<&ShapePbrSidecar>,
    texture_dirs: &[&Path],
) -> Vec<PathBuf> {
    let Some(sidecar) = pbr else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for name in sidecar.normal_map_filenames() {
        if let Some(path) = resolve_texture_path_in_dirs(texture_dirs, name) {
            paths.push(path);
        }
    }
    paths
}

/// Load a normal-map texture as a linear (`Rgba8Unorm`) image handle for PBR (#44).
fn load_normal_map_image_handle(
    texture_dirs: &[&Path],
    file_name: &str,
    images: &mut Assets<Image>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    ace_cache: &dyn ShapeTextureSource,
    tex_addr_mode: Option<i32>,
) -> Option<Handle<Image>> {
    let tex_path = resolved_texture_path(
        ace_cache,
        texture_dirs,
        file_name,
        TextureFlags::from_raw(TextureFlags::NONE),
    )?;
    // Distinct cache key from albedo sRGB entries (negative addr key).
    let addr_key = -(texture_cache_addr_key(tex_addr_mode)
        .saturating_abs()
        .max(1));
    if let Some(h) = texture_cache.get(&(tex_path.clone(), addr_key)) {
        return Some(h.clone());
    }
    let is_dds = tex_path.extension().map(|e| e.to_ascii_lowercase())
        == Some(std::ffi::OsString::from("dds"));
    let image = if let Some(prepared) = ace_cache.prepared(&tex_path) {
        // Cache pixels/blocks are lossless source data, without albedo brighten.
        // Reuse them for linear normal maps rather than reading DDS/ACE on ECS.
        let mut image = prepared.image.clone();
        image.texture_descriptor.format = image.texture_descriptor.format.remove_srgb_suffix();
        openrailsrs_bevy_scenery::textures::apply_tex_addr_mode(&mut image, tex_addr_mode);
        image
    } else if is_dds {
        let bytes = std::fs::read(&tex_path).ok()?;
        let mut img = decode_dds_to_image_with_addr(&bytes, tex_addr_mode).ok()?;
        // Normal maps are linear, including compressed BC formats.
        img.texture_descriptor.format = img.texture_descriptor.format.remove_srgb_suffix();
        img
    } else {
        let ace = if let Some(ace) = ace_cache.get(&tex_path) {
            ace.clone()
        } else {
            read_ace(&tex_path).ok()?
        };
        // No albedo brighten — raw mip0 as linear.
        let mut image = Image::new(
            Extent3d {
                width: ace.width,
                height: ace.height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            ace.mip0.clone(),
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::default(),
        );
        openrailsrs_bevy_scenery::textures::apply_tex_addr_mode(&mut image, tex_addr_mode);
        image
    };
    let handle = images.add(image);
    texture_cache.insert((tex_path, addr_key), handle.clone());
    Some(handle)
}

#[allow(clippy::too_many_arguments)]
fn finish_shape_textured_part(
    handle: Handle<Image>,
    rgba_for_luma: &[u8],
    tint: Color,
    alpha_mode: AlphaMode,
    is_transparent: bool,
    z_bias: f32,
    z_buf_mode: i32,
    lit: bool,
    shader_name: Option<&str>,
    texture_name: &str,
    solid_color: Option<[f32; 3]>,
    cab_interior: bool,
    train_exterior: bool,
    or_materials: Option<&mut Assets<crate::or_cab_material::OrCabMaterial>>,
    materials: &mut Assets<StandardMaterial>,
    light_mat_idx: Option<i32>,
) -> (
    Handle<StandardMaterial>,
    Option<Handle<crate::or_cab_material::OrCabMaterial>>,
    bool,
    bool,
) {
    // Note: dual-pass follow-up is decided by the caller (#101).
    let z_bias = clamp_msts_z_bias_for_bevy(Some(z_bias), None);
    let use_or_cab =
        cab_interior && crate::or_cab_material::or_cab_shaders_enabled() && or_materials.is_some();
    if use_or_cab {
        let or_materials = or_materials.expect("checked is_some");
        let or_mat = crate::or_cab_material::create_or_cab_material_ex(
            or_materials,
            handle.clone(),
            tint,
            alpha_mode,
            shader_name,
            light_mat_idx,
            z_bias,
            z_buf_mode,
        );
        let mut placeholder = StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            double_sided: true,
            cull_mode: None,
            alpha_mode,
            depth_bias: z_bias,
            fog_enabled: false,
            ..default()
        };
        apply_z_buf_mode(&mut placeholder, z_buf_mode);
        apply_train_debug_material_overrides(&mut placeholder);
        let placeholder = materials.add(placeholder);
        return (placeholder, Some(or_mat), true, is_transparent);
    }
    let mut mat = if train_exterior && !cab_interior {
        train_exterior_material_with_texture_ex(
            tint,
            handle,
            rgba_for_luma,
            alpha_mode,
            z_bias,
            lit,
            shader_name,
            light_mat_idx,
            texture_name,
            solid_color,
        )
    } else {
        cab_or_scenery_material_with_texture_ex(
            tint,
            handle,
            rgba_for_luma,
            alpha_mode,
            z_bias,
            lit,
            shader_name,
            light_mat_idx,
            texture_name,
            solid_color,
            cab_interior,
        )
    };
    apply_z_buf_mode(&mut mat, z_buf_mode);
    apply_train_debug_material_overrides(&mut mat);
    let material = materials.add(mat);
    (material, None, true, is_transparent)
}

/// DDS scenery alpha: AceAlphaBits stub + BlendATex* dual-pass (#101 / #136).
fn scenery_dds_alpha_passes(
    dds_path: &Path,
    texture_file: &str,
    shader_name: Option<&str>,
    alpha_test_mode: i32,
) -> Vec<openrailsrs_bevy_scenery::shapes::BlendAlphaPass> {
    // Full/unknown alpha ≈ 8-bit AceAlphaBits for GetBlending (same as cab DDS).
    let has_alpha = matches!(dds_alpha_type(dds_path), Some(DdsAlpha::Full) | None);
    blend_alpha_passes_from_ace_bits(
        if has_alpha { 8 } else { 0 },
        false,
        texture_file,
        shader_name,
        alpha_test_mode,
    )
}

fn scenery_alpha_passes(
    alpha: openrailsrs_bevy_scenery::texture_cache::TextureAlpha,
    texture: &str,
    shader: Option<&str>,
    alpha_test: i32,
    allow_cutout: bool,
) -> Vec<openrailsrs_bevy_scenery::shapes::BlendAlphaPass> {
    if allow_cutout
        && alpha_test == 1
        && alpha.cutout_only
        && shader.is_some_and(openrailsrs_bevy_scenery::shapes::shape_shader_requests_blend)
    {
        return vec![openrailsrs_bevy_scenery::shapes::BlendAlphaPass {
            alpha_mode: AlphaMode::Mask(openrailsrs_or_shader::OR_MSTS_ALPHA_TEST_CUTOFF),
            depth_write_pass: true,
        }];
    }
    blend_alpha_passes_from_ace_bits(alpha.bits, alpha.mask, texture, shader, alpha_test)
}

/// Texture input prepared on workers. Native cab processing can borrow the ACE;
/// scenery can publish a ready image without repeating disk I/O/decompression.
pub trait ShapeTextureSource {
    fn get(&self, path: &Path) -> Option<&AceFile>;
    /// Outer None means this source has no matching preparation context. An
    /// inner None is a known missing file in this generation, not a disk query.
    fn resolved_path(
        &self,
        _dirs: &[&Path],
        _name: &str,
        _flags: TextureFlags,
    ) -> Option<Option<PathBuf>> {
        None
    }
    fn cab_brightened(&self, _path: &Path) -> Option<bool> {
        None
    }
    fn prepared(
        &self,
        _path: &Path,
    ) -> Option<&openrailsrs_bevy_scenery::texture_cache::CachedTexture> {
        None
    }
    fn alpha(&self, path: &Path) -> Option<openrailsrs_bevy_scenery::texture_cache::TextureAlpha> {
        self.prepared(path).map(|texture| texture.alpha)
    }
}

#[derive(Clone)]
struct PreparedResolution {
    directories: Vec<PathBuf>,
    flags: TextureFlags,
    environment: TextureEnvironment,
    path: Option<PathBuf>,
}

/// Resolver results belong to a single preparation generation. Directory order,
/// exact author name and seasonal flags are part of the key; a new environment
/// never reuses a previous positive or negative result.
#[derive(Default)]
pub struct PreparedTexturePaths {
    entries: HashMap<String, Vec<PreparedResolution>>,
    count: usize,
}
impl PreparedTexturePaths {
    const MAX_ENTRIES: usize = 32_768;

    pub fn prepare(&mut self, dirs: &[&Path], name: &str, flags: TextureFlags) {
        let environment = scenery_texture_environment(flags);
        self.prepare_in(dirs, name, flags, environment);
    }

    fn prepare_in(
        &mut self,
        dirs: &[&Path],
        name: &str,
        flags: TextureFlags,
        environment: TextureEnvironment,
    ) {
        if self.lookup_in(dirs, name, flags, environment).is_some()
            || self.count >= Self::MAX_ENTRIES
        {
            return;
        }
        let effective_flags = if environment.night {
            flags.with(TextureFlags::NIGHT)
        } else {
            flags
        };
        let path = openrailsrs_bevy_scenery::textures::resolve_texture_path_in_dirs(
            dirs,
            name,
            &environment,
            effective_flags,
        );
        self.entries
            .entry(name.to_owned())
            .or_default()
            .push(PreparedResolution {
                directories: dirs.iter().map(|p| p.to_path_buf()).collect(),
                flags,
                environment,
                path,
            });
        self.count += 1;
    }

    fn lookup_in(
        &self,
        dirs: &[&Path],
        name: &str,
        flags: TextureFlags,
        environment: TextureEnvironment,
    ) -> Option<Option<PathBuf>> {
        self.entries.get(name)?.iter().find_map(|entry| {
            (entry.flags == flags
                && entry.environment == environment
                && entry.directories.len() == dirs.len()
                && entry
                    .directories
                    .iter()
                    .zip(dirs)
                    .all(|(a, b)| a.as_path() == *b))
            .then(|| entry.path.clone())
        })
    }

    pub fn lookup(
        &self,
        dirs: &[&Path],
        name: &str,
        flags: TextureFlags,
    ) -> Option<Option<PathBuf>> {
        self.lookup_in(dirs, name, flags, scenery_texture_environment(flags))
    }

    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.entries
            .values()
            .flatten()
            .filter_map(|entry| entry.path.as_ref())
    }

    pub fn environment_current(&self) -> bool {
        self.entries
            .values()
            .flatten()
            .all(|entry| entry.environment == scenery_texture_environment(entry.flags))
    }

    pub fn extend(&mut self, other: Self) {
        for (name, entries) in other.entries {
            for entry in entries {
                let refs: Vec<_> = entry.directories.iter().map(PathBuf::as_path).collect();
                if self.count >= Self::MAX_ENTRIES {
                    return;
                }
                if self
                    .lookup_in(&refs, &name, entry.flags, entry.environment)
                    .is_none()
                {
                    self.entries.entry(name.clone()).or_default().push(entry);
                    self.count += 1;
                }
            }
        }
    }
}

/// Only metadata is collected here. All resolution and pixel decoding stays on
/// the preparation worker; publication can reuse both without rescanning dirs.
pub fn prepare_shape_texture_paths(
    loaded: &LoadedShape,
    lods: &[Option<LoadedShape>],
    dirs: &[&Path],
    flags: TextureFlags,
    pbr: Option<&ShapePbrSidecar>,
) -> PreparedTexturePaths {
    let mut paths = PreparedTexturePaths::default();
    for shape in std::iter::once(loaded).chain(lods.iter().flatten()) {
        for name in shape
            .texture_file
            .iter()
            .chain(shape.parts.iter().filter_map(|p| p.texture_file.as_ref()))
        {
            paths.prepare(dirs, name, flags);
        }
    }
    if let Some(pbr) = pbr {
        for name in pbr.normal_map_filenames() {
            paths.prepare(dirs, name, TextureFlags::from_raw(TextureFlags::NONE));
        }
    }
    paths
}

fn resolved_texture_path(
    source: &dyn ShapeTextureSource,
    dirs: &[&Path],
    name: &str,
    flags: TextureFlags,
) -> Option<PathBuf> {
    source
        .resolved_path(dirs, name, flags)
        .unwrap_or_else(|| resolve_texture_path_in_dirs_with_flags(dirs, name, flags))
}

impl ShapeTextureSource for HashMap<PathBuf, AceFile> {
    fn get(&self, path: &Path) -> Option<&AceFile> {
        HashMap::get(self, path)
    }
}

/// CPU pixels live only until the foreground has published its shared handles.
#[derive(Default)]
pub struct PrefetchedTextures {
    pub aces: HashMap<PathBuf, AceFile>,
    pub cab_brightness: HashMap<PathBuf, bool>,
    pub loaded: HashSet<PathBuf>,
    pub prepared: HashMap<PathBuf, openrailsrs_bevy_scenery::texture_cache::CachedTexture>,
    pub alpha: HashMap<PathBuf, openrailsrs_bevy_scenery::texture_cache::TextureAlpha>,
    pub resolved: PreparedTexturePaths,
}

impl ShapeTextureSource for PrefetchedTextures {
    fn resolved_path(
        &self,
        dirs: &[&Path],
        name: &str,
        flags: TextureFlags,
    ) -> Option<Option<PathBuf>> {
        self.resolved.lookup(dirs, name, flags)
    }
    fn cab_brightened(&self, path: &Path) -> Option<bool> {
        self.cab_brightness.get(path).copied()
    }
    fn get(&self, path: &Path) -> Option<&AceFile> {
        self.aces.get(path)
    }
    fn prepared(
        &self,
        path: &Path,
    ) -> Option<&openrailsrs_bevy_scenery::texture_cache::CachedTexture> {
        self.prepared.get(path)
    }
    fn alpha(&self, path: &Path) -> Option<openrailsrs_bevy_scenery::texture_cache::TextureAlpha> {
        self.alpha.get(path).copied()
    }
}

impl PrefetchedTextures {
    pub fn extend(&mut self, other: Self) {
        self.aces.extend(other.aces);
        self.cab_brightness.extend(other.cab_brightness);
        self.loaded.extend(other.loaded);
        self.prepared.extend(other.prepared);
        self.alpha.extend(other.alpha);
        self.resolved.extend(other.resolved);
    }
    pub fn clear_pixels(&mut self) {
        self.aces.clear();
        self.prepared.clear();
    }
}

/// Decode original/derivative textures on workers before inserting Bevy assets.
pub fn prefetch_ace_textures(paths: &[PathBuf]) -> PrefetchedTextures {
    use rayon::prelude::*;
    let results: Vec<_> = paths
        .par_iter()
        .map(|path| {
            // Cache generation/decompression runs on workers, before spawning.
            // Cab ACE keeps its pixel processing; the other assets reuse KTX2.
            let cab = path.components().any(|p| {
                p.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("cab")
            });
            if scenery_materials_lit()
                && !cab
                && let Ok(texture) = openrailsrs_bevy_scenery::texture_cache::load(
                    path,
                    openrailsrs_bevy_scenery::gpu_textures::device_texture_formats(),
                    None,
                    None,
                )
            {
                return (path.clone(), Some(texture), None);
            }
            (path.clone(), None, read_ace(path).ok())
        })
        .collect();
    let mut prefetched = PrefetchedTextures::default();
    for (path, texture, ace) in results {
        if let Some(texture) = texture {
            prefetched.loaded.insert(path.clone());
            prefetched.alpha.insert(path.clone(), texture.alpha);
            prefetched.prepared.insert(path, texture);
        } else if let Some(ace) = ace {
            prefetched.loaded.insert(path.clone());
            prefetched
                .cab_brightness
                .insert(path.clone(), brighten_cab_ace_rgba(&ace.mip0).1);
            prefetched.aces.insert(path, ace);
        }
    }
    prefetched
}

/// Publish each sampler variant once. A cached handle + alpha metadata never
/// re-reads the source; GPU-only images may already have released their pixels.
#[allow(clippy::too_many_arguments)]
fn prepared_texture_binding(
    path: &Path,
    source: &dyn ShapeTextureSource,
    images: &mut Assets<Image>,
    handles: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    addr: Option<i32>,
    bias: Option<f32>,
    retain_pixels: bool,
) -> Option<(
    Handle<Image>,
    openrailsrs_bevy_scenery::texture_cache::TextureAlpha,
)> {
    let key = (path.to_path_buf(), texture_cache_sampler_key(addr, bias));
    if let Some(handle) = handles.get(&key)
        && let Some(alpha) = source.alpha(path)
    {
        return Some((handle.clone(), alpha));
    }
    let (mut image, alpha) = if let Some(texture) = source.prepared(path) {
        (texture.image.clone(), texture.alpha)
    } else {
        let texture = openrailsrs_bevy_scenery::texture_cache::load(
            path,
            openrailsrs_bevy_scenery::gpu_textures::device_texture_formats(),
            addr,
            bias,
        )
        .ok()?;
        (texture.image, texture.alpha)
    };
    openrailsrs_bevy_scenery::textures::apply_msts_texture_sampler(&mut image, addr, bias);
    if !retain_pixels {
        image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    }
    let handle = handles
        .entry(key)
        .or_insert_with(|| images.add(image))
        .clone();
    Some((handle, alpha))
}

#[allow(clippy::too_many_arguments)]
fn material_for_shape_texture(
    texture_dirs: &[&Path],
    texture_file: Option<&str>,
    shader_name: Option<&str>,
    alpha_test_mode: i32,
    z_bias: Option<f32>,
    z_buf_mode: i32,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    or_materials: Option<&mut Assets<crate::or_cab_material::OrCabMaterial>>,
    texture_cache: &mut HashMap<(PathBuf, i32), Handle<Image>>,
    ace_cache: &dyn ShapeTextureSource,
    fallback_color: Color,
    lit_override: Option<bool>,
    solid_color: Option<[f32; 3]>,
    cab_interior: bool,
    train_exterior: bool,
    light_mat_idx: Option<i32>,
    tex_addr_mode: Option<i32>,
    mip_map_lod_bias: Option<f32>,
    texture_flags: TextureFlags,
) -> (
    Handle<StandardMaterial>,
    Option<Handle<crate::or_cab_material::OrCabMaterial>>,
    bool,
    bool,
    // dual_blend: spawn a second Blend draw (OR BlendATexDiff dual-pass #101).
    bool,
) {
    let lit = lit_override.unwrap_or_else(scenery_materials_lit);
    let addr_key = texture_cache_sampler_key(tex_addr_mode, mip_map_lod_bias);
    if let Some(tex_name) = texture_file {
        match resolved_texture_path(ace_cache, texture_dirs, tex_name, texture_flags) {
            None => {}
            Some(tex_path) => {
                // Warm starts reuse lossless derivatives before decoding an ACE.
                // Cab ACE brightness/instrument processing keeps its native path.
                if cab_interior
                    && crate::or_cab_material::or_cab_shaders_enabled()
                    && let Some(brightened) = ace_cache.cab_brightened(&tex_path)
                    && let Some(handle) = texture_cache.get(&(tex_path.clone(), addr_key))
                    && let Some(ace) = ace_cache.get(&tex_path)
                {
                    let alpha_mode =
                        cab_shape_alpha_mode(ace, tex_name, shader_name, alpha_test_mode);
                    let transparent = !matches!(alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_));
                    let tint = apply_msts_vertex_tint(
                        cab_albedo_tint(brightened),
                        solid_color,
                        shader_name,
                    );
                    let (m, o, ht, it) = finish_shape_textured_part(
                        handle.clone(),
                        &[],
                        tint,
                        alpha_mode,
                        transparent,
                        z_bias.unwrap_or(0.0),
                        z_buf_mode,
                        lit,
                        shader_name,
                        tex_name,
                        solid_color,
                        true,
                        false,
                        or_materials,
                        materials,
                        light_mat_idx,
                    );
                    return (m, o, ht, it, false);
                }
                let is_ktx2 = tex_path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ktx2"));
                if (lit && !cab_interior || is_ktx2)
                    && (is_ktx2 || ace_cache.get(&tex_path).is_none())
                    && let Some((handle, alpha)) = prepared_texture_binding(
                        &tex_path,
                        ace_cache,
                        images,
                        texture_cache,
                        tex_addr_mode,
                        mip_map_lod_bias,
                        cab_interior || train_exterior,
                    )
                {
                    let passes = scenery_alpha_passes(
                        alpha,
                        tex_name,
                        shader_name,
                        alpha_test_mode,
                        !cab_interior && !train_exterior,
                    );
                    let alpha_mode = passes[0].alpha_mode;
                    let dual_blend = !cab_interior && passes.len() > 1;
                    let transparent =
                        dual_blend || !matches!(alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_));
                    let tint = apply_msts_vertex_tint(
                        if cab_interior {
                            Color::WHITE
                        } else {
                            scenery_base_tint(lit)
                        },
                        solid_color,
                        shader_name,
                    );
                    let (m, o, ht, it) = finish_shape_textured_part(
                        handle,
                        &[],
                        tint,
                        alpha_mode,
                        transparent,
                        z_bias.unwrap_or(0.),
                        z_buf_mode,
                        lit,
                        shader_name,
                        tex_name,
                        solid_color,
                        cab_interior,
                        train_exterior,
                        or_materials,
                        materials,
                        light_mat_idx,
                    );
                    return (m, o, ht, it, dual_blend);
                }
                let is_dds = tex_path.extension().map(|e| e.to_ascii_lowercase())
                    == Some(std::ffi::OsString::from("dds"));
                if is_dds && let Ok(bytes) = std::fs::read(&tex_path) {
                    let (alpha_mode, dual_blend) = if cab_interior {
                        (
                            cab_dds_alpha_mode(&tex_path, tex_name, shader_name, alpha_test_mode),
                            false,
                        )
                    } else {
                        let passes = scenery_dds_alpha_passes(
                            &tex_path,
                            tex_name,
                            shader_name,
                            alpha_test_mode,
                        );
                        (passes[0].alpha_mode, passes.len() > 1)
                    };
                    let use_rgba =
                        cab_interior && matches!(alpha_mode, AlphaMode::Blend | AlphaMode::Add);
                    let image = if use_rgba {
                        decode_dds_to_rgba_image_with_sampler(
                            &bytes,
                            tex_addr_mode,
                            mip_map_lod_bias,
                        )
                    } else {
                        decode_dds_to_image_with_sampler(&bytes, tex_addr_mode, mip_map_lod_bias)
                    };
                    if let Ok(mut image) = image {
                        // Static scenery never reads pixels after GPU upload. Let
                        // Bevy release its CPU copy while keeping the texture handle.
                        // Cab/vehicle images retain pixels for instruments and variants.
                        if !cab_interior && !train_exterior {
                            image.asset_usage = RenderAssetUsages::RENDER_WORLD;
                        }
                        let handle = texture_cache
                            .entry((tex_path.clone(), addr_key))
                            .or_insert_with(|| images.add(image))
                            .clone();
                        let is_transparent = dual_blend
                            || !matches!(alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_));
                        let tint = apply_msts_vertex_tint(
                            if cab_interior {
                                Color::WHITE
                            } else {
                                scenery_base_tint(lit)
                            },
                            solid_color,
                            shader_name,
                        );
                        let (m, o, ht, it) = finish_shape_textured_part(
                            handle,
                            &[],
                            tint,
                            alpha_mode,
                            is_transparent,
                            z_bias.unwrap_or(0.0),
                            z_buf_mode,
                            lit,
                            shader_name,
                            tex_name,
                            solid_color,
                            cab_interior,
                            train_exterior,
                            or_materials,
                            materials,
                            light_mat_idx,
                        );
                        return (m, o, ht, it, dual_blend);
                    }
                }

                let ace = if let Some(ace) = ace_cache.get(&tex_path) {
                    Some(std::borrow::Cow::Borrowed(ace))
                } else {
                    match read_ace(&tex_path) {
                        Ok(ace) => Some(std::borrow::Cow::Owned(ace)),
                        Err(e) => {
                            viewer_log!(
                                "openrailsrs-viewer3d: ACE decode error for {}: {e}",
                                tex_path.display()
                            );
                            None
                        }
                    }
                };
                if let Some(ace) = ace {
                    let (alpha_mode, dual_blend) = if cab_interior {
                        (
                            cab_shape_alpha_mode(&ace, tex_name, shader_name, alpha_test_mode),
                            false,
                        )
                    } else {
                        let passes = scenery_alpha_passes(
                            openrailsrs_bevy_scenery::texture_cache::TextureAlpha::from_ace(&ace),
                            tex_name,
                            shader_name,
                            alpha_test_mode,
                            !train_exterior,
                        );
                        (passes[0].alpha_mode, passes.len() > 1)
                    };
                    let is_transparent =
                        dual_blend || !matches!(alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_));
                    let (image, rgba, pixel_brightened) = if cab_interior {
                        // Full ACE mip chain so anisotropic filtering works on dial faces
                        // at glancing angles (mip0-only looked soft/pixelated).
                        let (mip0, brightened) = brighten_cab_ace_rgba(&ace.mip0);
                        let image = if brightened {
                            cab_ace_brightened_to_image(
                                &ace,
                                &mip0,
                                tex_addr_mode,
                                mip_map_lod_bias,
                            )
                        } else {
                            openrailsrs_bevy_scenery::textures::ace_to_image_with_sampler(
                                &ace,
                                tex_addr_mode,
                                mip_map_lod_bias,
                            )
                        };
                        (image, mip0, brightened)
                    } else {
                        // Keep ACE mips (render3d / cab path). mip0-only + aniso = track moiré.
                        // Native OR samples the authored albedo. Normalizing a
                        // dark atlas in the lit path clips brick reds and turns
                        // foliage neon; normalization belongs to legacy unlit.
                        let (rgba, pixel_brightened) = if lit {
                            (ace.mip0.clone(), false)
                        } else {
                            brighten_dark_ace_rgba(&ace.mip0)
                        };
                        let image = if pixel_brightened {
                            scenery_ace_brightened_to_image(
                                &ace,
                                &rgba,
                                tex_addr_mode,
                                mip_map_lod_bias,
                            )
                        } else {
                            openrailsrs_bevy_scenery::gpu_textures::ace_to_gpu_image_with_sampler(
                                &ace,
                                tex_addr_mode,
                                mip_map_lod_bias,
                            )
                        };
                        (image, rgba, pixel_brightened)
                    };
                    let tint = if cab_interior {
                        apply_msts_vertex_tint(
                            cab_albedo_tint(pixel_brightened),
                            solid_color,
                            shader_name,
                        )
                    } else {
                        scenery_albedo_tint(pixel_brightened, lit)
                    };
                    let mut image = image;
                    if !cab_interior && !train_exterior {
                        image.asset_usage = RenderAssetUsages::RENDER_WORLD;
                    }
                    let handle = texture_cache
                        .entry((tex_path, addr_key))
                        .or_insert_with(|| images.add(image))
                        .clone();
                    let (m, o, ht, it) = finish_shape_textured_part(
                        handle,
                        &rgba,
                        tint,
                        alpha_mode,
                        is_transparent,
                        z_bias.unwrap_or(0.0),
                        z_buf_mode,
                        lit,
                        shader_name,
                        tex_name,
                        solid_color,
                        cab_interior,
                        train_exterior,
                        or_materials,
                        materials,
                        light_mat_idx,
                    );
                    return (m, o, ht, it, dual_blend);
                }
            }
        }
    }

    // Untextured fallback: the emissive lift fakes brightness for the unlit path only.
    let fallback_emissive = if lit {
        LinearRgba::BLACK
    } else {
        LinearRgba::from(fallback_color) * 0.35
    };
    let mut fallback_mat = StandardMaterial {
        base_color: fallback_color,
        emissive: fallback_emissive,
        perceptual_roughness: 0.75,
        metallic: 0.1,
        double_sided: true,
        depth_bias: z_bias.unwrap_or(0.0),
        ..default()
    };
    apply_z_buf_mode(&mut fallback_mat, z_buf_mode);
    if train_exterior && !cab_interior {
        apply_train_exterior_culling(&mut fallback_mat);
    }
    apply_train_debug_material_overrides(&mut fallback_mat);
    let material = materials.add(finalize_scenery_material(fallback_mat, lit));
    (material, None, false, false, false)
}

/// Alpha mode for CABVIEW3D interiors (paridad `openrailsrs-render3d` / OR `TexDiff`).
///
/// MSTS cab `.ace` often carry an alpha channel without meaning cutout; defaulting to
/// `Mask` leaves only edge pixels visible (black silhouettes on a flat background).
fn cab_shape_alpha_mode(
    ace: &AceFile,
    texture_file: &str,
    shader_name: Option<&str>,
    alpha_test_mode: i32,
) -> AlphaMode {
    // Prefer AceAlphaBits + shader + AlphaTestMode (#136 / #137); cab DDS path keeps stats helper.
    alpha_mode_from_prim_state(ace, texture_file, shader_name, alpha_test_mode)
}

fn cab_dds_alpha_mode(
    dds_path: &Path,
    texture_file: &str,
    shader_name: Option<&str>,
    alpha_test_mode: i32,
) -> AlphaMode {
    // DDS lacks AceAlphaBits; Full/unknown alpha ≈ 8-bit for GetBlending (#136).
    let has_alpha = matches!(dds_alpha_type(dds_path), Some(DdsAlpha::Full) | None);
    blend_alpha_passes_from_ace_bits(
        if has_alpha { 8 } else { 0 },
        false,
        texture_file,
        shader_name,
        alpha_test_mode,
    )[0]
    .alpha_mode
}

/// Process-wide count of successful `ShapeFile::from_path` calls via this module's loaders.
/// Used to verify WORLD spawn parses each unique `.s` once (#57).
#[cfg(not(test))]
static SHAPE_FILE_PARSE_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
thread_local! {
    // Unit tests reset their own observations without racing other shape loaders.
    static SHAPE_FILE_PARSE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn shape_file_parse_count() -> usize {
    #[cfg(not(test))]
    {
        SHAPE_FILE_PARSE_COUNT.load(Ordering::Relaxed)
    }
    #[cfg(test)]
    {
        SHAPE_FILE_PARSE_COUNT.with(std::cell::Cell::get)
    }
}

pub fn reset_shape_file_parse_count() {
    #[cfg(not(test))]
    SHAPE_FILE_PARSE_COUNT.store(0, Ordering::Relaxed);
    #[cfg(test)]
    SHAPE_FILE_PARSE_COUNT.with(|count| count.set(0));
}

fn parse_shape_file(path: &Path) -> Option<ShapeFile> {
    let shape = ShapeFile::from_path(path).ok()?;
    #[cfg(not(test))]
    SHAPE_FILE_PARSE_COUNT.fetch_add(1, Ordering::Relaxed);
    #[cfg(test)]
    SHAPE_FILE_PARSE_COUNT.with(|count| count.set(count.get() + 1));
    Some(shape)
}

/// Build render geometry from an already-parsed `ShapeFile` (no disk I/O).
pub fn loaded_shape_from_shape_file(
    shape: &ShapeFile,
    camera_distance_m: Option<f32>,
) -> Option<LoadedShape> {
    loaded_shape_from_shape_file_with_options(
        shape,
        camera_distance_m,
        openrailsrs_bevy_scenery::shapes::MeshPartBuildOptions::default(),
    )
}

/// Like [`loaded_shape_from_shape_file`] with mesh bake options (night sub-objects, …).
pub fn loaded_shape_from_shape_file_with_options(
    shape: &ShapeFile,
    camera_distance_m: Option<f32>,
    options: openrailsrs_bevy_scenery::shapes::MeshPartBuildOptions,
) -> Option<LoadedShape> {
    let parts = match camera_distance_m {
        Some(d) => build_mesh_parts_from_shape_at_distance_with_options(shape, d, options),
        None => {
            let mut parts = Vec::new();
            for level in openrailsrs_bevy_scenery::shapes::closest_lod_levels(shape) {
                parts.extend(
                    openrailsrs_bevy_scenery::shapes::build_mesh_parts_from_shape_lod_with_options(
                        shape, level, options,
                    ),
                );
            }
            parts
        }
    };
    let mesh = match camera_distance_m {
        Some(d) => build_mesh_from_shape_at_distance(shape, d)?,
        None => build_mesh_from_shape(shape)?,
    };
    let texture_file = primary_texture_filename(shape);
    Some(LoadedShape {
        mesh,
        texture_file,
        parts,
    })
}

/// Single parse → typed file (LOD/anim) + render mesh. Prefer this over separate loads.
///
/// When the sibling `.sd` declares `ESD_SubObj`, keeps per-sub-object parts so night
/// geometry (index 1) can be filtered of day (#95).
pub fn load_shape_file_and_loaded(
    path: &Path,
    camera_distance_m: Option<f32>,
) -> Option<(ShapeFile, LoadedShape)> {
    let shape = {
        let _timer = crate::performance::ShapeTimer::start("source_read_parse", path);
        parse_shape_file(path)?
    };
    let _timer = crate::performance::ShapeTimer::start("cpu_prepare", path);
    let options = world_mesh_options_for_shape(path);
    let loaded = loaded_shape_from_shape_file_with_options(&shape, camera_distance_m, options)?;
    Some((shape, loaded))
}

/// The descriptor must participate in texture lookup as well as visibility.
pub fn texture_flags_for_shape(shape_path: &Path) -> TextureFlags {
    let desc = ShapeDescriptor::load_for_shape(shape_path);
    shape_texture_flags(shape_path, desc.alternative_texture)
}

/// Preserve native WORLD buildings in snow, including authored Snow folders.
/// Day/night and ordinary seasonal variants remain available.
pub fn world_texture_flags(flags: TextureFlags) -> TextureFlags {
    TextureFlags::from_raw(
        flags.bits()
            & !(TextureFlags::SNOW
                | TextureFlags::SNOW_TRACK
                | TextureFlags::SPRING_SNOW
                | TextureFlags::AUTUMN_SNOW
                | TextureFlags::WINTER_SNOW),
    )
}

pub fn world_texture_flags_for_shape(shape_path: &Path) -> TextureFlags {
    world_texture_flags(texture_flags_for_shape(shape_path))
}

/// Attach `.sd` night-subobj + texture flags after building GPU assets (#95/#142).
pub fn apply_shape_descriptor_to_asset(shape_path: &Path, asset: &mut ShapeRenderAsset) {
    let desc = ShapeDescriptor::load_for_shape(shape_path);
    asset.has_night_subobj = desc.has_night_subobj;
    asset.texture_flags = shape_texture_flags(shape_path, desc.alternative_texture);
}

/// Whether a shape part should spawn for the current day/night (#95).
pub fn shape_part_visible_for_day_night(
    asset: &ShapeRenderAsset,
    part: &ShapePartAsset,
    is_day: bool,
) -> bool {
    night_subobj_part_visible(asset.has_night_subobj, part.sub_object_idx, is_day)
}

/// Load cab interior shape; lever matrix indices omit leaf bone from vertex bake (CVF anim).
pub fn load_cab_shape_from_path(
    path: &Path,
    camera_distance_m: Option<f32>,
    lever_matrices: &HashSet<usize>,
) -> Option<LoadedShape> {
    let shape = parse_shape_file(path)?;
    loaded_cab_shape(&shape, camera_distance_m, lever_matrices)
}

/// Build cab meshes from the CVF's already parsed shape on a worker.
pub fn loaded_cab_shape(
    shape: &ShapeFile,
    camera_distance_m: Option<f32>,
    lever_matrices: &HashSet<usize>,
) -> Option<LoadedShape> {
    let level = match camera_distance_m {
        Some(d) => lod_level_for_distance(shape, d).or_else(|| closest_lod_level(shape))?,
        None => closest_lod_level(shape)?,
    };
    let parts = build_mesh_parts_from_shape_lod_cab(shape, level, lever_matrices);
    let mesh = build_mesh_from_shape_lod(shape, level)?;
    let texture_file = primary_texture_filename(shape);
    Some(LoadedShape {
        mesh,
        texture_file,
        parts,
    })
}

/// Load shape mesh and discover its primary texture filename, if any.
///
/// When `camera_distance_m` is set, picks a coarser LOD farther from the camera.
pub fn load_shape_from_path(path: &Path, camera_distance_m: Option<f32>) -> Option<LoadedShape> {
    load_shape_file_and_loaded(path, camera_distance_m).map(|(_, loaded)| loaded)
}

/// Load a shape as one mesh per `prim_state_idx`.
pub fn load_shape_parts_from_path(
    path: &Path,
    camera_distance_m: Option<f32>,
) -> Option<Vec<LoadedShapePart>> {
    let shape = parse_shape_file(path)?;
    let parts = match camera_distance_m {
        Some(d) => build_mesh_parts_from_shape_at_distance(&shape, d),
        None => build_mesh_parts_from_shape(&shape),
    };
    (!parts.is_empty()).then_some(parts)
}

/// Load and convert a shape file from disk (mesh only).
pub fn load_shape_mesh(path: &Path) -> Option<Mesh> {
    load_shape_from_path(path, None).map(|loaded| loaded.mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    #[test]
    fn worker_texture_resolution_preserves_directory_flags_and_environment_precedence() {
        use openrailsrs_bevy_scenery::textures::Season;
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("route");
        let b = root.path().join("global");
        std::fs::create_dir_all(a.join("night")).unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::write(a.join("BODY.ace"), b"route").unwrap();
        std::fs::write(b.join("BODY.ace"), b"global").unwrap();
        std::fs::write(a.join("night/BODY.ace"), b"night").unwrap();
        let dirs = [a.as_path(), b.as_path()];
        let reversed = [b.as_path(), a.as_path()];
        let flags = TextureFlags::from_raw(TextureFlags::NIGHT);
        let day = TextureEnvironment::summer_day();
        let night = TextureEnvironment { night: true, ..day };
        let mut prepared = PreparedTexturePaths::default();
        prepared.prepare_in(&dirs, "body.ace", flags, day);
        prepared.prepare_in(&dirs, "body.ace", flags, night);
        prepared.prepare_in(&reversed, "body.ace", flags, day);
        assert_eq!(
            prepared.lookup_in(&dirs, "body.ace", flags, day),
            Some(Some(a.join("BODY.ace")))
        );
        assert_eq!(
            prepared.lookup_in(&dirs, "body.ace", flags, night),
            Some(Some(a.join("night/BODY.ace")))
        );
        assert_eq!(
            prepared.lookup_in(&reversed, "body.ace", flags, day),
            Some(Some(b.join("BODY.ace")))
        );
        assert_eq!(
            prepared.lookup_in(&dirs, "body.ace", TextureFlags::default(), day),
            None
        );
        assert_eq!(
            prepared.lookup_in(
                &dirs,
                "body.ace",
                flags,
                TextureEnvironment {
                    season: Season::Winter,
                    ..day
                }
            ),
            None
        );
        assert_eq!(
            prepared.lookup_in(
                &dirs,
                "body.ace",
                flags,
                TextureEnvironment {
                    snow_weather: true,
                    ..day
                }
            ),
            None
        );
        // No path is re-read by lookup after the worker resolved it.
        std::fs::remove_file(a.join("BODY.ace")).unwrap();
        assert_eq!(
            prepared.lookup_in(&dirs, "body.ace", flags, day),
            Some(Some(a.join("BODY.ace")))
        );
    }

    #[test]
    fn missing_texture_results_expire_with_generation_and_capacity_falls_back_to_resolution() {
        let root = tempfile::tempdir().unwrap();
        let dirs = [root.path()];
        let flags = TextureFlags::default();
        let environment = TextureEnvironment::summer_day();
        let mut old = PreparedTexturePaths::default();
        old.prepare_in(&dirs, "later.ace", flags, environment);
        assert_eq!(
            old.lookup_in(&dirs, "later.ace", flags, environment),
            Some(None)
        );
        std::fs::write(root.path().join("later.ace"), b"now installed").unwrap();
        assert_eq!(
            old.lookup_in(&dirs, "later.ace", flags, environment),
            Some(None)
        );
        let mut next = PreparedTexturePaths::default();
        next.prepare_in(&dirs, "later.ace", flags, environment);
        assert_eq!(
            next.lookup_in(&dirs, "later.ace", flags, environment),
            Some(Some(root.path().join("later.ace")))
        );
        next.count = PreparedTexturePaths::MAX_ENTRIES;
        next.prepare_in(&dirs, "uncached.ace", flags, environment);
        assert_eq!(
            next.lookup_in(&dirs, "uncached.ace", flags, environment),
            None,
            "capacity exhaustion is not a false negative"
        );
    }

    #[test]
    fn native_track_anchor_heading_reflects_world_z_before_refining_shape_yaw() {
        use openrailsrs_formats::{
            TrVectorSectionRecord, TrackDbFile, TrackDbNode, TrackNodeKind, TrackVectorPoint,
        };
        let start = TrackVectorPoint {
            tile_x: 0,
            tile_z: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        for heading in [0.0_f64, 90.0, -45.0, 167.0] {
            let tdb = TrackDbFile {
                nodes: vec![TrackDbNode {
                    junction_shape_index: None,
                    id: 1,
                    position: None,
                    pin_refs: vec![],
                    kind: TrackNodeKind::Vector {
                        length_m: 25.0,
                        speed_limit_mps: 20.0,
                        pins: (0, 0),
                        item_ids: vec![],
                        geometry: Some(openrailsrs_formats::TrackVectorGeometry {
                            start,
                            end: TrackVectorPoint {
                                x: 25.0 * heading.to_radians().sin(),
                                z: 25.0 * heading.to_radians().cos(),
                                ..start
                            },
                        }),
                        sections: vec![TrVectorSectionRecord {
                            section_index: 1,
                            shape_index: 7,
                            header_tile_x: 0,
                            header_tile_z: 0,
                            start,
                            ax: 0.0,
                            ay: heading.to_radians(),
                            az: 0.0,
                        }],
                    },
                }],
                items: vec![],
            };
            let anchors = build_tdb_section_index(&tdb);
            let rotation = Quat::from_rotation_y(anchors[&7][0].heading_deg.to_radians() as f32);
            let native_forward = rotation * -Vec3::Z;
            let expected = Vec3::new(
                heading.to_radians().sin() as f32,
                0.0,
                -heading.to_radians().cos() as f32,
            );
            assert!((native_forward - expected).length() < 0.0001);
        }
    }

    #[test]
    fn cab_texture_lighting_keeps_authored_variations_and_native_fallbacks() {
        let temp = tempfile::tempdir().unwrap();
        let cab = temp.path().join("Cab");
        std::fs::create_dir_all(cab.join("Night")).unwrap();
        let day = cab.join("panel.ace");
        let night = cab.join("Night/PANEL.ace");
        std::fs::write(&day, []).unwrap();
        std::fs::write(&night, []).unwrap();
        let resolve = |dark, light| {
            resolve_cvf_graphic_path_lighting(&[&cab], &cab, "panel.ace", dark, light)
        };
        assert_eq!(resolve(false, true), Some(day.clone()));
        assert_eq!(resolve(true, false), Some(night.clone()));
        assert_eq!(resolve(true, true), Some(day));
        std::fs::create_dir(cab.join("cablight")).unwrap();
        assert_eq!(resolve(true, true), Some(night));
        let lit = cab.join("cablight/Panel.ace");
        std::fs::write(&lit, []).unwrap();
        assert_eq!(resolve(true, true), Some(lit));
    }

    #[test]
    fn relative_shared_cab_graphic_resolves_case_without_borrowing_another_train() {
        let root = tempfile::tempdir().unwrap();
        let cab = root.path().join("TrainA/Cabview");
        let common = root.path().join("Common.Cab/Pump");
        std::fs::create_dir_all(&cab).unwrap();
        std::fs::create_dir_all(&common).unwrap();
        let needle = common.join("Needle.ace");
        std::fs::write(&needle, b"lookup fixture").unwrap();
        assert_eq!(
            resolve_cvf_graphic_path(&[cab.as_path()], &cab, "../../COMMON.CAB/PUMP/needle.ace"),
            Some(needle)
        );
        assert!(
            resolve_cvf_graphic_path(&[cab.as_path()], &cab, "../../Absent/needle.ace").is_none()
        );
    }

    #[test]
    fn night_subobj_part_hidden_of_day_on_asset() {
        let asset = ShapeRenderAsset {
            combined_mesh: Handle::default(),
            parts: vec![
                ShapePartAsset {
                    prim_state_idx: 0,
                    sub_object_idx: 0,
                    sort_index: 0,
                    cab_matrix_idx: None,
                    mesh: Handle::default(),
                    material: Handle::default(),
                    or_cab_material: None,
                    has_texture: false,
                    is_transparent: false,
                    texture_name: None,
                    shader_name: None,
                    light_mat_idx: None,
                    solid_color: None,
                    lever_pivot_at_mesh_center: false,
                    lever_local_axis: None,
                    bounds_center: None,
                },
                ShapePartAsset {
                    prim_state_idx: 1,
                    sub_object_idx: 1,
                    sort_index: 1,
                    cab_matrix_idx: None,
                    mesh: Handle::default(),
                    material: Handle::default(),
                    or_cab_material: None,
                    has_texture: false,
                    is_transparent: false,
                    texture_name: None,
                    shader_name: None,
                    light_mat_idx: None,
                    solid_color: None,
                    lever_pivot_at_mesh_center: false,
                    lever_local_axis: None,
                    bounds_center: None,
                },
            ],
            has_texture: false,
            has_night_subobj: true,
            texture_flags: TextureFlags::from_raw(TextureFlags::NONE),
        };
        assert!(shape_part_visible_for_day_night(
            &asset,
            &asset.parts[0],
            true
        ));
        assert!(!shape_part_visible_for_day_night(
            &asset,
            &asset.parts[1],
            true
        ));
        assert!(shape_part_visible_for_day_night(
            &asset,
            &asset.parts[1],
            false
        ));
    }

    fn minimal_shape_fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../openrailsrs-formats/tests/fixtures/minimal.s")
    }

    fn ace_fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../openrailsrs-ace/tests/fixtures/rgba8_4x4.ace")
    }

    fn write_synthetic_ace(path: &std::path::Path, rgba: &[u8]) {
        let pixel_count = rgba.len() / 4;
        let mut bytes = b"@ACE".to_vec();
        bytes.extend_from_slice(&(pixel_count as u32).to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.push(1);
        bytes.push(4);
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(rgba);
        std::fs::write(path, bytes).unwrap();
    }

    fn chiltern_shape_fixture(name: &str) -> PathBuf {
        std::path::PathBuf::from(
            std::env::var_os("OPENRAILSRS_PRIVATE_VISUALS").expect("private visual archive"),
        )
        .join("examples/chiltern/trains/RF_Blue_Pullman/SHAPES")
        .join(name)
    }

    fn synthetic_trainset() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("SHAPES")).unwrap();
        std::fs::create_dir(root.join("TEXTURES")).unwrap();
        std::fs::copy(minimal_shape_fixture(), root.join("SHAPES/RF_WP_DMBSA.s")).unwrap();
        std::fs::copy(ace_fixture(), root.join("TEXTURES/bp01.ace")).unwrap();
        dir
    }

    // Two independent texture slots and triangles exercise the same grouping
    // and handle creation even when the large binary model is unavailable.
    fn two_material_shape() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let shape = dir.path().join("two.s");
        let text = std::fs::read_to_string(minimal_shape_fixture()).unwrap()
            .replace("( prim_states 1", "( prim_states 2")
            .replace("( prim_state \"wagon_body\" 0 ( tex_idxs 1 0 ) )",
                     "( prim_state \"body\" 0 ( tex_idxs 1 0 ) ) ( prim_state \"trim\" 0 ( tex_idxs 1 1 ) )")
            .replacen("( primitives 1", "( primitives 2", 1)
            .replace("( vertex_idxs 6 0 1 2 0 2 3 )", "( vertex_idxs 3 0 1 2 ) ) ( prim_state_idx 1 ) ( indexed_trilist ( vertex_idxs 3 0 2 3 )");
        std::fs::write(&shape, text).unwrap();
        for file in ["wagon.ace", "trim.ace"] {
            std::fs::copy(ace_fixture(), dir.path().join(file)).unwrap();
        }
        (dir, shape)
    }

    #[test]
    fn build_mesh_from_minimal_shape_has_two_triangles() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse minimal.s");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        assert_eq!(mesh.count_vertices(), 6);
    }

    #[test]
    fn load_shape_file_and_loaded_parses_once_per_path() {
        let path = minimal_shape_fixture();
        reset_shape_file_parse_count();
        let (shape, loaded) =
            load_shape_file_and_loaded(&path, None).expect("parse+load minimal.s");
        assert_eq!(shape_file_parse_count(), 1);
        assert!(!loaded.parts.is_empty() || loaded.mesh.count_vertices() > 0);
        // LOD/anim consumers reuse the same ShapeFile without a second disk parse.
        let again = loaded_shape_from_shape_file(&shape, Some(50.0)).expect("lod from file");
        assert_eq!(shape_file_parse_count(), 1);
        assert!(again.mesh.count_vertices() > 0);
    }

    #[test]
    fn world_style_batch_does_not_double_parse_unique_paths() {
        let path = minimal_shape_fixture();
        let paths = [path.clone(), path.clone(), path];
        reset_shape_file_parse_count();
        let mut files = HashMap::new();
        let mut loaded_n = 0usize;
        for p in paths.iter().collect::<HashSet<_>>().into_iter() {
            if let Some((shape, _loaded)) = load_shape_file_and_loaded(p, None) {
                files.insert(p.clone(), shape);
                loaded_n += 1;
            }
        }
        assert_eq!(loaded_n, 1);
        assert_eq!(files.len(), 1);
        assert_eq!(shape_file_parse_count(), 1);
    }

    #[test]
    fn shape_hierarchy_matrix_translates_primitive_vertices_like_openrails() {
        let ascii = r#"
        ( shape
            ( shader_names 1 "TexDiff" )
            ( points 3
                ( point 0 0 0 )
                ( point 1 0 0 )
                ( point 0 1 0 )
            )
            ( normals 1 ( vector 0 1 0 ) )
            ( prim_states 1
                ( prim_state "body" 0 0 ( tex_idxs 0 ) 0 0 0 0 )
            )
            ( vtx_states 1
                ( vtx_state 0 1 0 )
            )
            ( lod_controls 1
                ( lod_control
                    ( distance_levels_header )
                    ( distance_levels 1
                        ( distance_level
                            ( distance_level_header
                                ( dlevel_selection 100 )
                                ( hierarchy 2 -1 0 )
                            )
                            ( sub_objects 1
                                ( sub_object
                                    ( vertices 3 )
                                    ( primitives 1
                                        ( prim_state_idx 0 )
                                        ( indexed_trilist
                                            ( vertex_idxs 3 0 1 2 )
                                        )
                                    )
                                )
                            )
                        )
                    )
                )
            )
            ( matrices 2
                ( matrix "ROOT"
                    1 0 0
                    0 1 0
                    0 0 1
                    0 0 0
                )
                ( matrix "CHILD"
                    1 0 0
                    0 1 0
                    0 0 1
                    10 0 0
                )
            )
        )
        "#;
        let ast = openrailsrs_formats::parse_first_from_first_paren(ascii).expect("parse AST");
        let shape = ShapeFile::from_ast(&ast).expect("shape");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let (min, max) = mesh_aabb(&mesh).expect("AABB");
        assert!((min.x - 10.0).abs() < 1e-4, "min={min:?} max={max:?}");
        assert!((max.x - 11.0).abs() < 1e-4, "min={min:?} max={max:?}");
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_PRIVATE_VISUALS with the original Pullman"]
    fn build_mesh_from_binary_shape_resolves_vertex_table() {
        let shape = ShapeFile::from_path(chiltern_shape_fixture("RF_WP_DMBSA.s"))
            .expect("parse binary shape");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        assert_eq!(mesh.count_vertices(), 14610);
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_PRIVATE_VISUALS with the original Pullman"]
    fn build_mesh_parts_from_binary_shape_groups_by_prim_state() {
        let shape = ShapeFile::from_path(chiltern_shape_fixture("RF_WP_DMBSA.s"))
            .expect("parse binary shape");
        let parts = build_mesh_parts_from_shape(&shape);
        assert!(parts.len() > 1);

        let total_vertices: usize = parts.iter().map(|part| part.mesh.count_vertices()).sum();
        assert_eq!(total_vertices, 14610);

        for part in &parts {
            assert!(part.mesh.count_vertices() > 0);
            assert!(part.prim_state_idx >= 0);
            if let Some(texture_file) = &part.texture_file {
                assert!(shape.texture_filenames.contains(texture_file));
            }
        }
    }

    #[test]
    fn load_shape_parts_from_path_preserves_part_textures() {
        let (_tmp, path) = two_material_shape();
        let parts = load_shape_parts_from_path(&path, None).expect("parts");
        assert!(parts.len() > 1);
        assert!(parts.iter().any(|part| part.texture_file.is_some()));
    }

    fn test_msts_content_root() -> Option<PathBuf> {
        // Prefer crate helper; fall back to env for local Content installs.
        crate::shapes::msts_content_root()
            .or_else(|| std::env::var_os("OPENRAILSRS_MSTS_CONTENT").map(PathBuf::from))
    }

    fn or_pullman_cabview3d() -> Option<PathBuf> {
        let root = test_msts_content_root()?;
        let p = root.join("Chiltern/TRAINS/TRAINSET/RF_Blue_Pullman/Cabview3d");
        p.is_dir().then_some(p)
    }

    fn or_pullman_trainset() -> Option<PathBuf> {
        let root = test_msts_content_root()?;
        let p = root.join("Chiltern/TRAINS/TRAINSET/RF_Blue_Pullman");
        p.is_dir().then_some(p)
    }

    #[test]
    fn cab_bake_has_no_texture_name_uv180_allowlist() {
        // #165: production must not resurrect per-stem UV180 helpers.
        // Build needles at runtime so this assert text does not match itself via include_str.
        let src = include_str!("shapes.rs");
        let defs = [
            "cab_texture_wants_uv180",
            "cab_face_needs_uv180",
            "apply_uv_rotate_180",
        ];
        for name in defs {
            let needle = format!("fn {name}");
            let def_count = src.matches(&needle).count();
            assert_eq!(
                def_count, 0,
                "forbidden UV180-by-name definition `{needle}` must stay removed (#165)"
            );
        }
    }

    /// Three coplanar-ish XY panels at distinct Z + one XYZ axis marker triangle (#166).
    fn cab_sort_winding_fixture() -> ShapeFile {
        let ascii = r#"
        ( shape
            ( images 3
                ( image "Near.ace" )
                ( image "Mid.ace" )
                ( image "Far.ace" )
            )
            ( textures 3 ( texture 0 0 0 ) ( texture 1 0 0 ) ( texture 2 0 0 ) )
            ( points 6
                ( point -0.5 -0.5 0.0 )
                ( point  0.5 -0.5 0.0 )
                ( point  0.0  0.5 0.0 )
                ( point 0 0 0 )
                ( point 1 0 0 )
                ( point 0 1 0 )
            )
            ( uv_points 3
                ( uv_point 0 0 )
                ( uv_point 1 0 )
                ( uv_point 0.5 1 )
            )
            ( normals 1 ( vector 0 0 1 ) )
            ( vtx_states 2
                ( vtx_state 0 0 -5 0 )
                ( vtx_state 0 1 -5 0 )
            )
            ( prim_states 4
                ( prim_state "near" 0 0 ( tex_idxs 1 0 ) 0 0 0 0 1 )
                ( prim_state "mid" 0 0 ( tex_idxs 1 1 ) 0 0 0 0 1 )
                ( prim_state "far" 0 0 ( tex_idxs 1 2 ) 0 0 0 0 1 )
                ( prim_state "axes" 0 0 ( tex_idxs 1 0 ) 0 1 0 0 1 )
            )
            ( lod_controls 1
                ( lod_control
                    ( distance_levels_header )
                    ( distance_levels 1
                        ( distance_level
                            ( distance_level_header
                                ( dlevel_selection 100 )
                                ( hierarchy 2 -1 0 )
                            )
                            ( sub_objects 1
                                ( sub_object
                                    ( vertices 6
                                        ( vertex 0 0 0 ( vertex_uvs 1 0 ) )
                                        ( vertex 0 1 0 ( vertex_uvs 1 1 ) )
                                        ( vertex 0 2 0 ( vertex_uvs 1 2 ) )
                                        ( vertex 0 3 0 ( vertex_uvs 1 0 ) )
                                        ( vertex 0 4 0 ( vertex_uvs 1 1 ) )
                                        ( vertex 0 5 0 ( vertex_uvs 1 2 ) )
                                    )
                                    ( primitives 4
                                        ( prim_state_idx 2 )
                                        ( indexed_trilist ( vertex_idxs 3 0 1 2 ) )
                                        ( prim_state_idx 1 )
                                        ( indexed_trilist ( vertex_idxs 3 0 1 2 ) )
                                        ( prim_state_idx 0 )
                                        ( indexed_trilist ( vertex_idxs 3 0 1 2 ) )
                                        ( prim_state_idx 3 )
                                        ( indexed_trilist ( vertex_idxs 3 3 4 5 ) )
                                    )
                                )
                            )
                        )
                    )
                )
            )
            ( matrices 2
                ( matrix "MAIN"
                    1 0 0
                    0 1 0
                    0 0 1
                    0 0 0
                )
                ( matrix "CTRL"
                    1 0 0
                    0 1 0
                    0 0 1
                    0 0.2 0
                )
            )
        )
        "#;
        let ast = openrailsrs_formats::parse_first_from_first_paren(ascii).expect("ast");
        ShapeFile::from_ast(&ast).expect("shape")
    }

    #[test]
    fn cab_parts_sort_index_matches_or_total_primitive_index() {
        // File order prim_state 2,1,0,3 — SortIndex must follow encounter order, not BTree key (#166).
        let shape = cab_sort_winding_fixture();
        let level = &shape.lod_controls[0].distance_levels[0];
        let parts = build_mesh_parts_from_shape_lod_cab(&shape, level, &HashSet::new());
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0].prim_state_idx, 2);
        assert_eq!(parts[0].sort_index, 0);
        assert_eq!(parts[1].prim_state_idx, 1);
        assert_eq!(parts[1].sort_index, 1);
        assert_eq!(parts[2].prim_state_idx, 0);
        assert_eq!(parts[2].sort_index, 2);
        assert_eq!(parts[3].prim_state_idx, 3);
        assert_eq!(parts[3].sort_index, 3);
        for w in parts.windows(2) {
            assert!(
                w[0].sort_index < w[1].sort_index,
                "SortIndex must be strictly increasing in file order"
            );
        }
        // Depth nudge preserves order: later prims get larger bias.
        assert!(
            sort_index_depth_nudge(parts[0].sort_index)
                < sort_index_depth_nudge(parts[2].sort_index)
        );
    }

    #[test]
    fn cab_fixture_winding_normals_point_bevy_neg_z_after_bake() {
        // Authored MSTS +Z normals → Bevy −Z after Z-flip + index swap (#166).
        let shape = cab_sort_winding_fixture();
        let level = &shape.lod_controls[0].distance_levels[0];
        let parts = build_mesh_parts_from_shape_lod_cab(&shape, level, &HashSet::new());
        for part in &parts {
            let normals = part
                .mesh
                .attribute(Mesh::ATTRIBUTE_NORMAL)
                .and_then(|a| match a {
                    bevy::mesh::VertexAttributeValues::Float32x3(v) => Some(v.as_slice()),
                    _ => None,
                })
                .expect("normals");
            assert!(!normals.is_empty());
            for n in normals {
                assert!(
                    (n[2] + 1.0).abs() < 1e-3,
                    "expected Bevy −Z normal on cab fixture part prim={} sort={}, got {n:?}",
                    part.prim_state_idx,
                    part.sort_index
                );
            }
        }
    }

    #[test]
    fn cab_rebased_lever_keeps_static_desk_on_main() {
        // CTRL bone in lever set → rebase; MAIN panels stay unbound (#166 / #171).
        let shape = cab_sort_winding_fixture();
        let level = &shape.lod_controls[0].distance_levels[0];
        let mut levers = HashSet::new();
        levers.insert(1usize); // CTRL
        let parts = build_mesh_parts_from_shape_lod_cab(&shape, level, &levers);
        let static_desk: Vec<_> = parts.iter().filter(|p| p.prim_state_idx != 3).collect();
        let ctrl = parts
            .iter()
            .find(|p| p.prim_state_idx == 3)
            .expect("axes/CTRL part");
        for p in static_desk {
            assert!(
                p.cab_matrix_idx.is_none(),
                "desk prim {} must stay static (MAIN), got {:?}",
                p.prim_state_idx,
                p.cab_matrix_idx
            );
        }
        assert_eq!(ctrl.cab_matrix_idx, Some(1));
        // CTRL translation is Y+0.2 in Matrix43; after omit-leaf rebase verts are bone-local
        // (origin) so entity Transform carries the authored offset — mesh center near 0.
        let (c, _) = mesh_aabb(&ctrl.mesh).expect("ctrl aabb");
        assert!(
            c.length() < 0.75,
            "rebased CTRL mesh should be bone-local, center={c:?}"
        );
    }

    /// Asymmetric UP/L/R UV island: authored (u,v) must survive cab bake unchanged (#165).
    fn cab_asym_uv_fixture() -> ShapeFile {
        let ascii = r#"
        ( shape
            ( images 2
                ( image "Instruments.ace" )
                ( image "Instruments2.ace" )
            )
            ( textures 2 ( texture 0 0 0 ) ( texture 1 0 0 ) )
            ( points 3
                ( point 0 0 0 )
                ( point 1 0 0 )
                ( point 0.5 1 0 )
            )
            ( uv_points 3
                ( uv_point 0.1 0.9 )
                ( uv_point 0.9 0.9 )
                ( uv_point 0.5 0.1 )
            )
            ( normals 1 ( vector 0 0 1 ) )
            ( vtx_states 1 ( vtx_state 0 0 -5 0 ) )
            ( prim_states 2
                ( prim_state "instruments" 0 0 ( tex_idxs 1 0 ) 0 0 0 0 1 )
                ( prim_state "instruments2" 0 0 ( tex_idxs 1 1 ) 0 0 0 0 1 )
            )
            ( lod_controls 1
                ( lod_control
                    ( distance_levels_header )
                    ( distance_levels 1
                        ( distance_level
                            ( distance_level_header
                                ( dlevel_selection 100 )
                                ( hierarchy 1 -1 )
                            )
                            ( sub_objects 1
                                ( sub_object
                                    ( vertices 3
                                        ( vertex 0 0 0 ( vertex_uvs 1 0 ) )
                                        ( vertex 0 1 0 ( vertex_uvs 1 1 ) )
                                        ( vertex 0 2 0 ( vertex_uvs 1 2 ) )
                                    )
                                    ( primitives 2
                                        ( prim_state_idx 0 )
                                        ( indexed_trilist ( vertex_idxs 3 0 1 2 ) )
                                        ( prim_state_idx 1 )
                                        ( indexed_trilist ( vertex_idxs 3 0 1 2 ) )
                                    )
                                )
                            )
                        )
                    )
                )
            )
            ( matrices 1
                ( matrix "MAIN"
                    1 0 0
                    0 1 0
                    0 0 1
                    0 0 0
                )
            )
        )
        "#;
        let ast = openrailsrs_formats::parse_first_from_first_paren(ascii).expect("ast");
        ShapeFile::from_ast(&ast).expect("shape")
    }

    fn mesh_uv0(mesh: &Mesh) -> Vec<Vec2> {
        match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(bevy::mesh::VertexAttributeValues::Float32x2(v)) => {
                v.iter().map(|a| Vec2::from_array(*a)).collect()
            }
            _ => panic!("expected UV0"),
        }
    }

    fn uv_set_contains(uvs: &[Vec2], target: Vec2) -> bool {
        uvs.iter().any(|uv| (*uv - target).length() < 1e-4)
    }

    #[test]
    fn cab_bake_preserves_authored_uv_for_instruments_and_instruments2() {
        let shape = cab_asym_uv_fixture();
        let level = &shape.lod_controls[0].distance_levels[0];
        assert_eq!(
            shape.texture_filenames,
            vec![
                String::from("Instruments.ace"),
                String::from("Instruments2.ace")
            ],
            "fixture images"
        );
        let parts = build_mesh_parts_from_shape_lod_cab(&shape, level, &HashSet::new());
        assert_eq!(parts.len(), 2);
        let mut by_tex: HashMap<String, Vec<Vec2>> = HashMap::new();
        for part in &parts {
            let tex = part
                .texture_file
                .clone()
                .unwrap_or_else(|| format!("prim{}", part.prim_state_idx));
            by_tex.insert(tex, mesh_uv0(&part.mesh));
        }
        let keys: Vec<_> = by_tex.keys().cloned().collect();
        let instruments = by_tex
            .get("Instruments.ace")
            .unwrap_or_else(|| panic!("Instruments.ace part missing; got keys={keys:?}"));
        let instruments2 = by_tex
            .get("Instruments2.ace")
            .unwrap_or_else(|| panic!("Instruments2.ace part missing; got keys={keys:?}"));
        // Same conversion for formerly "listed" and "unlisted" atlases.
        assert_eq!(instruments.len(), instruments2.len());
        for (a, b) in instruments.iter().zip(instruments2.iter()) {
            assert!(
                (*a - *b).length() < 1e-5,
                "Instruments vs Instruments2 UV diverge: {a:?} vs {b:?}"
            );
        }
        // Authored L/R/UP markers (not V-flipped, not UV180).
        let left_up = shape_uv_to_bevy(0.1, 0.9);
        let right_up = shape_uv_to_bevy(0.9, 0.9);
        let bottom = shape_uv_to_bevy(0.5, 0.1);
        assert!(
            uv_set_contains(instruments, left_up),
            "missing L/UP {instruments:?}"
        );
        assert!(
            uv_set_contains(instruments, right_up),
            "missing R/UP {instruments:?}"
        );
        assert!(
            uv_set_contains(instruments, bottom),
            "missing bottom {instruments:?}"
        );
        // Relative L/R: left U < right U (no mirror).
        let u_left = instruments
            .iter()
            .find(|uv| (**uv - left_up).length() < 1e-4)
            .unwrap()
            .x;
        let u_right = instruments
            .iter()
            .find(|uv| (**uv - right_up).length() < 1e-4)
            .unwrap()
            .x;
        assert!(
            u_left < u_right,
            "L/R mirrored: left={u_left} right={u_right}"
        );
    }

    #[test]
    fn instrument_needle_offset_targets_small_uv_islands() {
        assert!(cab_instrument_needle_needs_offset(
            Some("Instruments2.ace"),
            &[Vec2::new(0.57, 0.70), Vec2::new(0.58, 0.83)]
        ));
        assert!(!cab_instrument_needle_needs_offset(
            Some("Instruments2.ace"),
            &[Vec2::new(0.01, 0.02), Vec2::new(0.96, 0.98)]
        ));
        let mut positions = [Vec3::ZERO, Vec3::X];
        let normals = [Vec3::Y, Vec3::Y];
        offset_mesh_along_avg_normal(&mut positions, &normals, 0.0015);
        assert!((positions[0] - Vec3::new(0.0, 0.0015, 0.0)).length() < 1e-6);
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_cab_mesh_uvs_are_not_degenerate() {
        let cab = or_pullman_cabview3d()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d")
            .join("PULLMAN_GR.s");
        assert!(cab.is_file(), "missing {}", cab.display());
        let loaded = load_shape_from_path(&cab, Some(2.0)).expect("cab shape");
        let mut degenerate = 0usize;
        for part in &loaded.parts {
            if let Some((mn, mx)) = mesh_uv_aabb(&part.mesh)
                && mesh_uv_degenerate(mn, mx)
            {
                degenerate += 1;
            }
        }
        assert_eq!(
            degenerate,
            0,
            "cab parts should have varying UVs, {degenerate}/{} degenerate",
            loaded.parts.len()
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_cab_texture_slots_match_or_resolution() {
        let cab = or_pullman_cabview3d()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d")
            .join("PULLMAN_GR.s");
        assert!(cab.is_file(), "missing {}", cab.display());
        let shape = openrailsrs_formats::ShapeFile::from_path(&cab).expect("parse cab");
        let loaded = load_shape_from_path(&cab, Some(2.0)).expect("cab shape");
        let mut mismatches = 0_u32;
        for part in &loaded.parts {
            let resolved = texture_for_prim_state(&shape, part.prim_state_idx);
            if part.texture_file != resolved {
                mismatches += 1;
            }
        }
        assert!(
            loaded
                .parts
                .iter()
                .filter(|p| p.texture_file.is_some())
                .count()
                >= 30,
            "expected textured cab parts"
        );
        assert_eq!(
            mismatches, 0,
            "loaded texture_file must match texture_for_prim_state"
        );
    }

    #[test]
    fn load_shape_render_asset_builds_part_handles() {
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut texture_cache = HashMap::new();
        let (tmp, path) = two_material_shape();

        let asset = load_shape_render_asset_from_path(
            &path,
            &[tmp.path()],
            None,
            &mut meshes,
            &mut images,
            &mut materials,
            &mut texture_cache,
            Color::srgb(0.95, 0.25, 0.85),
            false,
        )
        .expect("render asset");

        assert!(asset.parts.len() > 1);
        assert_eq!(materials.len(), asset.parts.len());
        assert!(
            asset
                .parts
                .iter()
                .all(|part| meshes.get(&part.mesh).is_some())
        );
    }

    #[test]
    fn pbr_sidecar_adds_tangents_and_normal_map() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shape_src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../openrailsrs-bevy-scenery/assets/msts/minimal.s");
        let shape_path = dir.path().join("minimal.s");
        std::fs::copy(&shape_src, &shape_path).expect("copy shape");
        // Flat OpenGL-style normal (0.5, 0.5, 1.0) × 255.
        let nm_pixel = [128u8, 128, 255, 255];
        let mut nm_rgba = Vec::new();
        for _ in 0..4 {
            nm_rgba.extend_from_slice(&nm_pixel);
        }
        let albedo = [
            200u8, 180, 160, 255, 200, 180, 160, 255, 200, 180, 160, 255, 200, 180, 160, 255,
        ];
        write_synthetic_ace(&dir.path().join("wagon.ace"), &albedo);
        write_synthetic_ace(&dir.path().join("wagon_n.ace"), &nm_rgba);
        std::fs::write(
            dir.path().join("minimal.s.pbr.json"),
            r#"{"normal_maps":{"wagon.ace":"wagon_n.ace"},"flip_normal_map_y":false}"#,
        )
        .expect("sidecar");

        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut texture_cache = HashMap::new();
        let asset = load_shape_render_asset_from_path(
            &shape_path,
            &[dir.path()],
            None,
            &mut meshes,
            &mut images,
            &mut materials,
            &mut texture_cache,
            Color::srgb(0.5, 0.5, 0.5),
            false,
        )
        .expect("pbr render asset");

        let part = asset.parts.first().expect("part");
        let mesh = meshes.get(&part.mesh).expect("mesh");
        assert!(
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some(),
            "sidecar should generate tangents"
        );
        let mat = materials.get(&part.material).expect("material");
        assert!(
            mat.normal_map_texture.is_some(),
            "sidecar should assign normal_map_texture"
        );
        assert!(!mat.flip_normal_map_y);
    }

    #[test]
    fn without_pbr_sidecar_mesh_has_no_tangents() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shape_src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../openrailsrs-bevy-scenery/assets/msts/minimal.s");
        let shape_path = dir.path().join("minimal.s");
        std::fs::copy(&shape_src, &shape_path).expect("copy shape");
        let albedo = [
            200u8, 180, 160, 255, 200, 180, 160, 255, 200, 180, 160, 255, 200, 180, 160, 255,
        ];
        write_synthetic_ace(&dir.path().join("wagon.ace"), &albedo);

        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut texture_cache = HashMap::new();
        let asset = load_shape_render_asset_from_path(
            &shape_path,
            &[dir.path()],
            None,
            &mut meshes,
            &mut images,
            &mut materials,
            &mut texture_cache,
            Color::srgb(0.5, 0.5, 0.5),
            false,
        )
        .expect("classic render asset");

        let part = asset.parts.first().expect("part");
        let mesh = meshes.get(&part.mesh).expect("mesh");
        assert!(
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_none(),
            "classic MSTS path must not add tangents"
        );
        let mat = materials.get(&part.material).expect("material");
        assert!(mat.normal_map_texture.is_none());
    }

    /// Verify that `resolve_texture_path_in_dirs` finds a texture in the
    /// trainset directory even when it is absent from the route dir.
    ///
    /// This mirrors the real Chiltern layout where
    /// `examples/chiltern/TEXTURES/` and `trains/RF_Blue_Pullman/TEXTURES/`
    /// are distinct directories.
    #[test]
    fn resolve_texture_path_in_dirs_finds_trainset_texture() {
        let fake_route_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")); // no TEXTURES here
        let tmp = synthetic_trainset();
        let trainset_dir = tmp.path().to_owned();

        // Route-only search should NOT find trainset textures.
        assert!(
            resolve_texture_path(&fake_route_dir, "bp01.ace").is_none(),
            "fake route_dir should have no TEXTURES/bp01.ace"
        );

        // Multi-dir search that includes trainset_dir SHOULD find it.
        let found = resolve_texture_path_in_dirs(
            &[fake_route_dir.as_path(), trainset_dir.as_path()],
            "bp01.ace",
        );
        assert!(
            found.is_some(),
            "resolve_texture_path_in_dirs should find bp01.ace in trainset TEXTURES/"
        );
        assert!(
            found.unwrap().ends_with("TEXTURES/bp01.ace"),
            "resolved path should end with TEXTURES/bp01.ace"
        );
    }

    #[test]
    fn closest_lod_picks_nearest_distance_level() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let level = closest_lod_level(&shape).expect("lod");
        assert!((level.selection_m - 200.0).abs() < f64::EPSILON);
    }

    #[test]
    fn primary_texture_from_minimal_shape() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        assert_eq!(
            primary_texture_filename(&shape).as_deref(),
            Some("wagon.ace")
        );
    }

    #[test]
    fn ace_to_image_preserves_dimensions() {
        let ace = read_ace(ace_fixture()).expect("ace");
        let image = ace_to_image(&ace);
        assert_eq!(image.size().x, 4);
        assert_eq!(image.size().y, 4);
    }

    #[test]
    fn native_alpha_test_atlas_uses_cutout_but_glass_and_cab_keep_blending() {
        use openrailsrs_bevy_scenery::texture_cache::TextureAlpha;
        let alpha = TextureAlpha {
            bits: 8,
            mask: false,
            cutout_only: true,
        };
        let passes = scenery_alpha_passes(alpha, "OldOakTree.ace", Some("BlendATexDiff"), 1, true);
        assert_eq!(passes.len(), 1);
        assert!(matches!(passes[0].alpha_mode, AlphaMode::Mask(_)));
        for (a, flag, world) in [
            (
                TextureAlpha {
                    cutout_only: false,
                    ..alpha
                },
                1,
                true,
            ),
            (alpha, -1, true),
            (alpha, 1, false),
        ] {
            let passes = scenery_alpha_passes(a, "glass.ace", Some("BlendATexDiff"), flag, world);
            assert_eq!(passes.len(), 2);
            assert_eq!(passes[1].alpha_mode, AlphaMode::Blend);
        }
    }

    #[test]
    fn prepared_texture_reuses_gpu_handle_without_source_or_cpu_pixels() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("original.ace");
        std::fs::copy(ace_fixture(), &source).unwrap();
        let texture = openrailsrs_bevy_scenery::texture_cache::load_in(
            &source,
            Some(&temp.path().join("cache")),
            bevy::image::CompressedImageFormats::NONE,
            None,
            None,
        )
        .unwrap();
        let expected_mips = texture.image.texture_descriptor.mip_level_count;
        let expected_alpha = texture.alpha;
        let mut prefetched = PrefetchedTextures::default();
        prefetched.alpha.insert(source.clone(), expected_alpha);
        prefetched.prepared.insert(source.clone(), texture);
        std::fs::remove_file(&source).unwrap();

        let mut images = Assets::<Image>::default();
        let mut handles = HashMap::new();
        let (handle, alpha) = prepared_texture_binding(
            &source,
            &prefetched,
            &mut images,
            &mut handles,
            Some(1),
            None,
            false,
        )
        .expect("worker prepared pixels require no foreground file access");
        assert_eq!(alpha.bits, expected_alpha.bits);
        assert_eq!(alpha.mask, expected_alpha.mask);
        let image = images.get(&handle).unwrap();
        assert_eq!(image.texture_descriptor.mip_level_count, expected_mips);
        assert_eq!(image.asset_usage, RenderAssetUsages::RENDER_WORLD);
        let (clamped, _) = prepared_texture_binding(
            &source,
            &prefetched,
            &mut images,
            &mut handles,
            Some(3),
            None,
            false,
        )
        .unwrap();
        assert_ne!(handle, clamped, "sampler variants keep distinct handles");
        assert_eq!(images.len(), 2);

        prefetched.clear_pixels();
        images.remove(handle.id()); // Like an image extracted into the render world.
        let (reused, alpha) = prepared_texture_binding(
            &source,
            &prefetched,
            &mut images,
            &mut handles,
            Some(1),
            None,
            false,
        )
        .expect("published GPU handle and alpha survive pixel release");
        assert_eq!(reused, handle);
        assert_eq!(alpha.bits, expected_alpha.bits);
        assert_eq!(images.len(), 1);
    }

    #[test]
    fn world_snow_policy_preserves_buildings_and_regular_season_night_variants() {
        use openrailsrs_bevy_scenery::textures::{Season, seasonal_subdir};
        let flags = world_texture_flags(TextureFlags::from_raw(
            TextureFlags::FOREST
                | TextureFlags::SNOW
                | TextureFlags::SNOW_TRACK
                | TextureFlags::NIGHT,
        ));
        assert!(!flags.intersects(
            TextureFlags::SNOW
                | TextureFlags::SNOW_TRACK
                | TextureFlags::SPRING_SNOW
                | TextureFlags::AUTUMN_SNOW
                | TextureFlags::WINTER_SNOW
        ));
        assert!(flags.contains(TextureFlags::NIGHT));
        let env = TextureEnvironment {
            season: Season::Winter,
            snow_weather: false,
            night: true,
        };
        assert_eq!(seasonal_subdir(flags, &env), Some("Winter"));
    }

    #[test]
    fn brighten_dark_ace_rgba_lifts_near_black_atlas() {
        let rgba = vec![1u8, 2, 1, 255, 3, 1, 2, 255];
        let (out, brightened) = brighten_dark_ace_rgba(&rgba);
        assert!(brightened);
        let mean = ace_mean_luma(&out);
        assert!(
            mean >= SCENERY_TEXTURE_TARGET_LUMA * 0.85,
            "expected ~{SCENERY_TEXTURE_TARGET_LUMA}, got {mean}"
        );
    }

    #[test]
    fn brighten_dark_ace_rgba_leaves_bright_atlas_unchanged() {
        let rgba = vec![200u8, 180, 160, 255, 190, 170, 150, 255];
        let (out, brightened) = brighten_dark_ace_rgba(&rgba);
        assert!(!brightened);
        assert_eq!(out, rgba);
    }

    #[test]
    fn ace_to_scenery_image_preserves_mip_chain() {
        use openrailsrs_ace::{AceFile, AceFormat, AceMipLevel};
        let mip0 = vec![200u8; 4 * 4 * 4];
        let mip1 = vec![180u8; 2 * 2 * 4];
        let ace = AceFile {
            width: 4,
            height: 4,
            format: AceFormat::Rgba8,
            mips_count: 2,
            mip0: mip0.clone(),
            mips: vec![
                AceMipLevel {
                    width: 4,
                    height: 4,
                    rgba: mip0,
                },
                AceMipLevel {
                    width: 2,
                    height: 2,
                    rgba: mip1,
                },
            ],
            compressed_mips: Vec::new(),
            has_mask_channel: false,
            alpha_bits: 0,
        };
        let (image, brightened) = ace_to_scenery_image(&ace);
        assert!(!brightened, "bright atlas should skip pixel brighten");
        assert_eq!(
            image.texture_descriptor.mip_level_count, 2,
            "scenery ACE must keep mips for anisotropic track/ballast filtering"
        );
    }

    #[test]
    fn lit_shape_material_preserves_authored_dark_albedo() {
        let route = tempfile::tempdir().unwrap();
        let textures = route.path().join("TEXTURES");
        std::fs::create_dir_all(&textures).unwrap();
        let authored = [12, 8, 5, 255];
        write_synthetic_ace(&textures.join("dark.ace"), &authored);
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let (handle, _, has_texture, _, _) = material_for_shape_texture(
            &[route.path()],
            Some("dark.ace"),
            Some("TexDiff"),
            0,
            None,
            1,
            &mut images,
            &mut materials,
            None,
            &mut HashMap::new(),
            &HashMap::new(),
            Color::WHITE,
            Some(true),
            None,
            false,
            false,
            None,
            None,
            None,
            TextureFlags::from_raw(0),
        );
        assert!(has_texture);
        let material = materials.get(&handle).unwrap();
        assert!(!material.unlit);
        let image = images
            .get(material.base_color_texture.as_ref().unwrap())
            .unwrap();
        assert_eq!(image.data.as_deref().unwrap(), &authored);
    }

    #[test]
    fn material_for_shape_texture_uses_alpha_blend() {
        let route = std::env::temp_dir().join("openrailsrs_alpha_shape_material");
        let textures = route.join("TEXTURES");
        std::fs::create_dir_all(&textures).unwrap();
        let texture = textures.join("alpha_test.ace");
        write_synthetic_ace(&texture, &[0xFF, 0xFF, 0xFF, 0x80]);
        // @ACE synthetic path always reports alpha_bits=0; force AceAlphaBits>1 (#136/#101).
        let mut ace = read_ace(&texture).expect("ace");
        ace.alpha_bits = 8;
        let mut ace_cache = HashMap::new();
        ace_cache.insert(texture.clone(), ace);

        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut texture_cache = HashMap::new();

        let (handle, has_texture, is_transparent, dual_blend) = {
            let (handle, _or, has_texture, is_transparent, dual_blend) = material_for_shape_texture(
                &[route.as_path()],
                Some("alpha_test.ace"),
                Some("BlendATexDiff"),
                -1,
                None,
                -1,
                &mut images,
                &mut materials,
                None,
                &mut texture_cache,
                &ace_cache,
                Color::srgb(0.95, 0.25, 0.85),
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                TextureFlags::from_raw(0),
            );
            (handle, has_texture, is_transparent, dual_blend)
        };

        let material = materials.get(&handle).expect("material");
        assert!(has_texture);
        assert!(is_transparent);
        assert!(
            dual_blend,
            "BlendATexDiff + AceAlphaBits>1 must dual-pass (#101)"
        );
        // First pass is OR ReferenceAlpha=250 (Mask); Blend follow-up is spawned by caller.
        assert!(matches!(material.alpha_mode, AlphaMode::Mask(_)));

        let _ = std::fs::remove_file(texture);
        let _ = std::fs::remove_dir_all(route);
    }

    #[test]
    fn cab_shape_alpha_mode_texdiff_stays_opaque_with_alpha_channel() {
        let route = std::env::temp_dir().join(format!(
            "openrailsrs_cab_alpha_opaque_{}",
            std::process::id()
        ));
        let textures = route.join("TEXTURES");
        std::fs::create_dir_all(&textures).unwrap();
        let texture = textures.join("cab_panel.ace");
        let rgba: Vec<u8> = (0..16 * 16)
            .flat_map(|i| {
                let a = if i % 17 == 0 { 0 } else { 255 };
                [200_u8, 180, 160, a]
            })
            .collect();
        write_synthetic_ace(&texture, &rgba);
        let ace = read_ace(&texture).expect("ace");
        let mode = cab_shape_alpha_mode(&ace, "cab_panel.ace", Some("TexDiff"), -1);
        assert!(matches!(mode, AlphaMode::Opaque));
        let _ = std::fs::remove_dir_all(route);
    }

    #[test]
    fn cab_shape_alpha_mode_addatex_uses_additive() {
        // #137: AceAlphaBits > 1 + AddATex → Add (synthetic @ACE defaults alpha_bits=0).
        let mut ace = AceFile {
            width: 1,
            height: 1,
            format: openrailsrs_ace::AceFormat::Rgba8,
            mips_count: 1,
            mip0: vec![255, 255, 255, 128],
            mips: Vec::new(),
            compressed_mips: Vec::new(),
            has_mask_channel: false,
            alpha_bits: 8,
        };
        let mode = cab_shape_alpha_mode(&ace, "glow.ace", Some("AddATex"), -1);
        assert!(matches!(mode, AlphaMode::Add));
        ace.alpha_bits = 0;
        let opaque = cab_shape_alpha_mode(&ace, "glow.ace", Some("AddATex"), -1);
        assert!(matches!(opaque, AlphaMode::Opaque));
    }

    #[test]
    fn apply_msts_vertex_tint_multiplies_texdiff_albedo() {
        let base = Color::linear_rgb(2.0, 2.0, 2.0);
        let tinted = apply_msts_vertex_tint(base, Some([0.5, 0.8, 1.0]), Some("TexDiff"));
        let c = tinted.to_linear();
        assert!((c.red - 1.0).abs() < 0.02);
        assert!((c.green - 1.6).abs() < 0.02);
    }

    #[test]
    fn material_for_shape_texture_uses_alpha_mask_for_binary_cutout() {
        let route = std::env::temp_dir().join("openrailsrs_mask_shape_material");
        let textures = route.join("TEXTURES");
        std::fs::create_dir_all(&textures).unwrap();
        let texture = textures.join("body.ace");
        write_synthetic_ace(&texture, &[0xFF, 0xFF, 0xFF, 0x00]);

        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut texture_cache = HashMap::new();

        // OR: TexDiff ignores ACE alpha unless prim_state requests alpha test.
        let (opaque_handle, _) = {
            let (handle, _or, _has_texture, is_transparent, _) = material_for_shape_texture(
                &[route.as_path()],
                Some("body.ace"),
                Some("TexDiff"),
                -1,
                None,
                -1,
                &mut images,
                &mut materials,
                None,
                &mut texture_cache,
                &HashMap::new(),
                Color::srgb(0.95, 0.25, 0.85),
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                TextureFlags::from_raw(0),
            );
            (handle, is_transparent)
        };
        assert!(matches!(
            materials.get(&opaque_handle).expect("mat").alpha_mode,
            AlphaMode::Opaque
        ));

        let (mask_handle, _) = {
            let (handle, _or, _has_texture, _is_transparent, _) = material_for_shape_texture(
                &[route.as_path()],
                Some("body.ace"),
                Some("TexDiff"),
                1, // explicit alpha test
                None,
                -1,
                &mut images,
                &mut materials,
                None,
                &mut texture_cache,
                &HashMap::new(),
                Color::srgb(0.95, 0.25, 0.85),
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                TextureFlags::from_raw(0),
            );
            (handle, ())
        };
        assert!(matches!(
            materials.get(&mask_handle).expect("mat").alpha_mode,
            AlphaMode::Mask(_)
        ));

        let _ = std::fs::remove_file(texture);
        let _ = std::fs::remove_dir_all(route);
    }

    #[test]
    fn shape_alpha_mode_does_not_blend_opaque_window_named_texture() {
        let route = std::env::temp_dir().join("openrailsrs_opaque_window_shape_material");
        std::fs::create_dir_all(&route).unwrap();
        let texture = route.join("window_body.ace");
        write_synthetic_ace(&texture, &[0xFF, 0xFF, 0xFF, 0xFF]);
        let ace = read_ace(&texture).expect("ace");

        assert!(matches!(
            shape_alpha_mode(&ace, "window_body.ace", Some("TexDiff")),
            AlphaMode::Opaque
        ));

        let _ = std::fs::remove_file(texture);
        let _ = std::fs::remove_dir_all(route);
    }

    #[test]
    fn resolve_texture_path_strips_msts_path_prefix() {
        let route = std::env::temp_dir().join("openrailsrs_tex_basename");
        let textures = route.join("TEXTURES");
        std::fs::create_dir_all(&textures).unwrap();
        let ace_file = textures.join("ballast.ace");
        std::fs::write(&ace_file, b"ACE").unwrap();

        let found = resolve_texture_path(&route, r"TEXTURES\ballast.ace");
        assert_eq!(found.as_ref(), Some(&ace_file));

        let _ = std::fs::remove_file(ace_file);
        let _ = std::fs::remove_dir_all(route);
    }

    #[test]
    fn resolve_texture_path_dds_fallback() {
        let route = std::env::temp_dir().join("openrailsrs_dds_fallback");
        let textures = route.join("TEXTURES");
        std::fs::create_dir_all(&textures).unwrap();
        let dds_file = textures.join("glass.dds");
        std::fs::write(&dds_file, b"DDS_RAW_BYTES").unwrap();

        let found = resolve_texture_path(&route, "glass.ace");
        assert_eq!(found, Some(dds_file));

        let _ = std::fs::remove_file(textures.join("glass.dds"));
        let _ = std::fs::remove_dir_all(route);
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn window_dds_decodes_with_semitransparent_alpha() {
        let path = or_pullman_cabview3d()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d")
            .join("Window_front.dds");
        assert!(path.is_file(), "missing {}", path.display());
        let bytes = std::fs::read(&path).expect("read dds");
        let img = decode_dds_to_rgba_image(&bytes).expect("decode rgba");
        assert_eq!(img.texture_descriptor.size.width, 1024);
        let data = img.data.as_ref().expect("pixel data");
        let semi = data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| (9..250).contains(&px[3]))
            .count();
        assert!(
            semi > 100_000,
            "window glass should be mostly semi-transparent, got {semi} px"
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn cab_dds_window_textures_use_blend_alpha() {
        let dds = or_pullman_cabview3d()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d")
            .join("Window_front.dds");
        assert!(dds.is_file(), "missing {}", dds.display());
        assert_eq!(
            cab_dds_alpha_mode(&dds, "Window_front.ace", Some("BlendATexDiff"), -1),
            AlphaMode::Blend
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn resolve_texture_path_dds_fallback_in_cabview3d() {
        let cab_dir = or_pullman_cabview3d().expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d");
        for ace_name in ["Window_front.ace", "Window_front4.ace"] {
            let found = resolve_texture_path(&cab_dir, ace_name);
            assert!(
                found.is_some(),
                "{ace_name} should resolve to .dds in Cabview3d"
            );
            assert!(
                found
                    .as_ref()
                    .and_then(|p| p.extension())
                    .is_some_and(|e| e.eq_ignore_ascii_case("dds")),
                "expected .dds fallback for {ace_name}, got {:?}",
                found
            );
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_cab_window_parts_use_or_shader_on_dds() {
        let cab = or_pullman_cabview3d()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d")
            .join("PULLMAN_GR.s");
        assert!(cab.is_file(), "missing {}", cab.display());
        let route = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
        let tex_dirs: Vec<PathBuf> = texture_search_dirs_for_shape(&cab, &route);
        let tex_refs: Vec<&Path> = tex_dirs.iter().map(|p| p.as_path()).collect();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut or_materials = Assets::<crate::or_cab_material::OrCabMaterial>::default();
        let mut texture_cache = HashMap::new();
        let asset = load_cab_interior_render_asset_from_path(
            &cab,
            &tex_refs,
            Some(2.0),
            &mut meshes,
            &mut images,
            &mut materials,
            &mut or_materials,
            &mut texture_cache,
            Color::srgb(0.35, 0.38, 0.42),
            &HashSet::new(),
        )
        .expect("cab asset");
        let windows: Vec<_> = asset
            .parts
            .iter()
            .filter(|p| {
                p.texture_name
                    .as_deref()
                    .is_some_and(|t| t.to_ascii_lowercase().contains("window"))
            })
            .collect();
        assert!(
            windows.len() >= 2,
            "expected at least two window parts, got {}",
            windows.len()
        );
        for part in windows {
            assert!(
                part.or_cab_material.is_some(),
                "window part prim={} should use OrCabMaterial",
                part.prim_state_idx
            );
            assert!(
                part.is_transparent,
                "window prim={} should be blend-transparent",
                part.prim_state_idx,
            );
            assert!(part.has_texture);
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn resolve_texture_path_finds_ace_in_cabview3d_folder() {
        let cab_dir = or_pullman_cabview3d().expect("OPENRAILSRS_MSTS_CONTENT Pullman Cabview3d");
        let found = resolve_texture_path(&cab_dir, "Cab1.ace");
        assert!(
            found.is_some(),
            "CABVIEW3D stores .ace next to .s, not only in TEXTURES/"
        );
    }

    #[test]
    fn resolve_texture_path_finds_seasonal_subdir_on_chiltern() {
        let route = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
        if !route.join("TEXTURES/SPRING").is_dir() {
            return;
        }
        // poplar15_1.ace exists under TEXTURES/ and TEXTURES/SPRING/
        assert!(resolve_texture_path(&route, "poplar15_1.ace").is_some());
    }

    #[test]
    fn resolve_smoke_route_assets() {
        let route =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/smoke/routes/test");
        assert!(resolve_shape_path(&route, "yard_shed.s").is_some());
        assert!(resolve_texture_path(&route, "yard.ace").is_some());
        let loaded =
            load_shape_from_path(&resolve_shape_path(&route, "yard_shed.s").unwrap(), None)
                .expect("shape");
        assert_eq!(loaded.texture_file.as_deref(), Some("yard.ace"));
    }

    #[test]
    fn msts_forward_maps_to_train_plus_x() {
        let forward = msts_shape_to_train_rotation() * msts_shape_vec3_to_bevy(Vec3::Z);
        assert!((forward.x - 1.0).abs() < 1e-4);
        assert!(forward.z.abs() < 1e-4);
    }

    #[test]
    fn vehicle_shape_keeps_unit_scale() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let transform = vehicle_shape_local_transform(&mesh, 0.0, 18.0, false);
        assert!((transform.scale - Vec3::ONE).length() < 1e-4);
        let rotated = transform.rotation * msts_shape_vec3_to_bevy(Vec3::Z);
        assert!((rotated.x - 1.0).abs() < 1e-3);
    }

    #[test]
    fn vehicle_flip_reverses_local_forward_without_moving_offset() {
        // #130: Flip = Y π; same chainage / offset as non-flip.
        let normal = vehicle_authored_frame_transform(-12.0, false);
        let flipped = vehicle_authored_frame_transform(-12.0, true);
        assert!((normal.translation - flipped.translation).length() < 1e-5);
        let fwd = normal.rotation * msts_shape_vec3_to_bevy(Vec3::Z);
        let fwd_flip = flipped.rotation * msts_shape_vec3_to_bevy(Vec3::Z);
        assert!((fwd.x - 1.0).abs() < 1e-3);
        assert!((fwd_flip.x + 1.0).abs() < 1e-3);
        assert!((fwd + fwd_flip).length() < 1e-3);
    }

    #[test]
    fn vehicle_shape_ignores_length_for_mesh_scale() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let t_short = vehicle_shape_local_transform(&mesh, 0.0, 10.0, false);
        let t_long = vehicle_shape_local_transform(&mesh, 0.0, 30.0, false);
        assert!((t_short.scale - Vec3::ONE).length() < 1e-4);
        assert!((t_long.scale - Vec3::ONE).length() < 1e-4);
        // Same mesh front → same local origin; length only affects consist offsets.
        assert!((t_short.translation.x - t_long.translation.x).abs() < 1e-3);
        assert!((t_short.translation.y - t_long.translation.y).abs() < 1e-3);
    }

    #[test]
    fn vehicle_shape_authored_origin_stays_at_offset() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let t0 = vehicle_shape_local_transform(&mesh, 0.0, 18.0, false);
        let t1 = vehicle_shape_local_transform(&mesh, -18.0, 14.0, false);
        assert!(t0.translation.x.abs() < 1e-3);
        assert!(t0.translation.y.abs() < 1e-3);
        assert!((t1.translation.x + 18.0).abs() < 1e-3);
        // Spacing uses Size/length offsets, not mesh stretch or AABB anchors.
        assert!((t1.translation.x - t0.translation.x + 18.0).abs() < 1e-3);
    }

    #[test]
    fn vehicle_and_cab_frame_share_authored_origin() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let exterior = vehicle_shape_local_transform(&mesh, -5.0, 18.0, false);
        let cab = cab_shape_placement_transform(&mesh, -5.0, 18.0, false);
        let authored = vehicle_authored_frame_transform(-5.0, false);
        assert!((exterior.translation - cab.translation).length() < 1e-5);
        assert!((exterior.translation - authored.translation).length() < 1e-5);
        assert!((exterior.rotation.xyz() - cab.rotation.xyz()).length() < 1e-5);
    }

    #[test]
    fn vehicle_frame_ignores_mesh_aabb() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let with_mesh = cab_shape_placement_transform(&mesh, 3.0, 20.0, false);
        let authored = vehicle_authored_frame_transform(3.0, false);
        assert!((with_mesh.translation - authored.translation).length() < 1e-5);
        assert!((with_mesh.translation.x - 3.0).abs() < 1e-5);
        assert!(with_mesh.translation.y.abs() < 1e-5);
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_PRIVATE_VISUALS with the original Pullman"]
    fn chiltern_pullman_shape_bounds_are_vehicle_sized() {
        let path = chiltern_shape_fixture("RF_WP_DMBSA.s");
        let shape = ShapeFile::from_path(path).expect("parse Pullman shape");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let (min, max) = mesh_aabb(&mesh).expect("mesh AABB");
        let extent = max - min;
        assert!(extent.x < 5.0, "width extent too large: {extent:?}");
        assert!(extent.y < 6.0, "height extent too large: {extent:?}");
        assert!(extent.z < 30.0, "length extent too large: {extent:?}");
    }

    #[test]
    fn chiltern_tree_shapes_build_meshes() {
        let route = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
        if !route.join("SHAPES/POPLAR15.S").is_file() {
            return;
        }
        for name in [
            "SHAPES/POPLAR15.S",
            "SHAPES/ASH12.S",
            "SHAPES/by_poplar2_treeline.s",
        ] {
            let path = route.join(name);
            let shape = ShapeFile::from_path(&path).expect("parse tree shape");
            let mesh = build_mesh_from_shape(&shape).expect("mesh");
            let parts = build_mesh_parts_from_shape(&shape);
            assert!(mesh.count_vertices() > 0, "{name}: empty combined mesh");
            assert!(
                parts.iter().all(|p| p.mesh.count_vertices() > 0),
                "{name}: empty part"
            );
            assert!(
                load_shape_from_path(&path, None).is_some(),
                "{name}: load failed"
            );
        }
    }

    #[test]
    fn vehicle_cab_frame_keeps_unit_scale_on_lead_car() {
        let shape = ShapeFile::from_path(minimal_shape_fixture()).expect("parse");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let (frame, exterior_scale) = vehicle_cab_frame_and_exterior_scale(&mesh, 0.0, 18.0, false);
        assert!((frame.scale - Vec3::ONE).length() < 1e-4);
        assert!((exterior_scale - 1.0).abs() < 1e-4);
        let full = vehicle_shape_local_transform(&mesh, 0.0, 18.0, false);
        assert!((full.scale - Vec3::ONE).length() < 1e-4);
        assert!((full.translation - frame.translation).length() < 1e-4);
    }

    #[test]
    fn or_lighting_defaults_to_lit() {
        assert!(resolve_or_lighting(None, None), "lit is the default");
        assert!(!resolve_or_lighting(Some("1"), Some("0")));
    }

    #[test]
    fn or_lighting_unlit_opt_out_wins() {
        assert!(!resolve_or_lighting(Some("1"), Some("1")));
        assert!(!resolve_or_lighting(Some("true"), None));
        assert!(resolve_or_lighting(Some("0"), None), "0 is not opt-out");
    }

    #[test]
    fn or_lighting_explicit_disable() {
        assert!(!resolve_or_lighting(None, Some("0")));
        assert!(!resolve_or_lighting(None, Some("")));
        assert!(resolve_or_lighting(None, Some("1")));
    }

    #[test]
    fn finalize_scenery_material_unlit_path_disables_lighting() {
        let mat = finalize_scenery_material(StandardMaterial::default(), false);
        assert!(
            mat.unlit,
            "legacy opt-out path must stay unlit (fixed-function look)"
        );
        assert!(!mat.fog_enabled);
    }

    #[test]
    fn finalize_scenery_material_lit_path_enables_lighting() {
        let mat = finalize_scenery_material(StandardMaterial::default(), true);
        assert!(
            !mat.unlit,
            "OR-style path must be lit to receive sun + shadows"
        );
        assert!(mat.fog_enabled);
    }

    #[test]
    fn scenery_albedo_tint_neutralizes_boost_when_lit() {
        // Unlit: keep the ×boost / post-brighten tint to claw brightness back.
        let unlit_tint = scenery_albedo_tint(false, false).to_linear();
        assert!(unlit_tint.red > 1.0, "unlit tint should boost albedo");
        // Lit: lighting provides brightness, so the tint collapses to white.
        let lit_tint = scenery_albedo_tint(false, true).to_linear();
        assert!((lit_tint.red - 1.0).abs() < 1e-4);
        assert!((lit_tint.green - 1.0).abs() < 1e-4);
        assert!((lit_tint.blue - 1.0).abs() < 1e-4);
    }

    #[test]
    fn scenery_base_tint_neutralizes_boost_when_lit() {
        assert!(scenery_base_tint(false).to_linear().red > 1.0);
        assert!((scenery_base_tint(true).to_linear().red - 1.0).abs() < 1e-4);
    }

    #[test]
    fn shape_file_basename_strips_path() {
        assert_eq!(
            super::shape_file_basename(r"SHAPES\ukfs_s_1x10m.s"),
            "ukfs_s_1x10m.s"
        );
        assert_eq!(super::shape_file_basename("yard_shed.s"), "yard_shed.s");
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn resolve_trackobj_relative_dynatrax_on_chiltern() {
        let Some(route) = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| h.join("Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern"))
        else {
            return;
        };
        if !route.is_dir() {
            eprintln!("skip: Chiltern route not available");
            return;
        }
        let assets = RouteAssets::new(&route);
        let relative = "../../ROUTES/Chiltern/DYNATRAX/DynaTrax-42142.s";
        let path = assets
            .resolve_trackobj_shape(Some(relative), None)
            .expect("relative DYNATRAX TrackObj shape");
        assert!(path.is_file(), "{}", path.display());
        assert!(
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("DynaTrax-42142.s"))
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn birmingham_trackobj_resolution_accounts_all_1659() {
        let Some(route) = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| h.join("Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern"))
        else {
            return;
        };
        let world_path = route.join("WORLD/w-006080+014925.w");
        if !world_path.is_file() {
            eprintln!("skip: Birmingham .w not available");
            return;
        }
        let assets = RouteAssets::new(&route);
        let world = openrailsrs_formats::WorldFile::from_path(&world_path).expect("parse .w");
        let mut trackobj = 0usize;
        let mut resolved = 0usize;
        let mut unresolved = 0usize;
        for item in &world.items {
            let openrailsrs_formats::WorldItem::Track {
                file_name,
                section_idx,
                ..
            } = item
            else {
                continue;
            };
            trackobj += 1;
            if assets
                .resolve_trackobj_shape(file_name.as_deref(), *section_idx)
                .is_some()
            {
                resolved += 1;
            } else {
                unresolved += 1;
            }
        }
        assert_eq!(trackobj, 1659, "Birmingham TrackObj count");
        // Relative DYNATRAX + indexed SHAPES should resolve the vast majority.
        assert!(
            resolved >= 1600,
            "expected ≥1600 resolved TrackObj shapes, got {resolved} resolved / {unresolved} unresolved"
        );
        eprintln!("Birmingham TrackObj resolve: {resolved}/{trackobj} (unresolved {unresolved})");
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn resolve_chiltern_pack_global_trackobj() {
        let content = PathBuf::from(env!("HOME")).join("Documentos/Open Rails/Content");
        if !content
            .join("Chiltern/GLOBAL/SHAPES/ukfs_s_1x10m.s")
            .is_file()
        {
            return;
        }
        unsafe {
            std::env::set_var("OPENRAILSRS_MSTS_CONTENT", &content);
        }
        let route = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
        let globals = global_assets_dirs(&route);
        assert!(
            globals.iter().any(|p| p.ends_with("Chiltern/GLOBAL")),
            "expected Chiltern/GLOBAL in {:?}",
            globals
        );
        let assets = RouteAssets::new(&route);
        assert!(
            assets
                .resolve_world_shape("TrackObj", "ukfs_s_1x10m.s")
                .is_some(),
            "ukfs TrackObj should resolve from route-pack GLOBAL"
        );
        assert_eq!(
            assets.tsection().shape_file_name(38508),
            Some("ukfs_s_1x25m.s"),
            "tsection catalog should load from MSTS ROUTES/Chiltern"
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn resolve_vehicle_shape_prefers_or_content_when_present() {
        let content = test_msts_content_root().expect("OPENRAILSRS_MSTS_CONTENT");
        assert!(content.is_dir(), "missing {}", content.display());
        let route = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
        let stub = route.join("trains/RF_Blue_Pullman");
        let shape_dirs: Vec<&Path> = vec![stub.as_path()];
        let path = resolve_vehicle_shape_path(shape_dirs.as_slice(), "RF_WP_DMBSA.s", &route)
            .expect("shape");
        assert!(
            path.starts_with(&content),
            "expected OR content shape, got {}",
            path.display()
        );
        let shape = ShapeFile::from_path(&path).expect("parse OR content Pullman shape");
        let mesh = build_mesh_from_shape(&shape).expect("mesh");
        let (min, max) = mesh_aabb(&mesh).expect("mesh AABB");
        let extent = max - min;
        assert!(
            extent.x < 5.0 && extent.y < 6.0 && extent.z < 30.0,
            "OR content shape extent too large: {extent:?}"
        );
        let texture_root =
            vehicle_texture_root_for_shape_path(&path).expect("vehicle texture root");
        assert!(
            resolve_texture_path(texture_root, "bp01.ace").is_some(),
            "flat OR trainset texture should resolve from {}",
            texture_root.display()
        );

        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut texture_cache = HashMap::new();
        let tex_dirs_owned = vehicle_texture_search_dirs(&path, &route);
        let tex_dirs: Vec<&Path> = tex_dirs_owned.iter().map(|p| p.as_path()).collect();
        let asset = load_shape_render_asset_from_path(
            &path,
            &tex_dirs,
            Some(crate::launch::LIVE_TRAIN_LOD_DISTANCE_M),
            &mut meshes,
            &mut images,
            &mut materials,
            &mut texture_cache,
            Color::srgb(0.55, 0.58, 0.62),
            true,
        )
        .expect("render OR content Pullman shape");
        let textured_parts = asset.parts.iter().filter(|part| part.has_texture).count();
        assert!(
            textured_parts > 20,
            "expected most OR content Pullman parts to resolve textures, got {textured_parts}/{}",
            asset.parts.len()
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_lod_levels_audit() {
        let shape_path = or_pullman_trainset()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman trainset")
            .join("RF_WP_DMBSA.s");
        assert!(shape_path.is_file(), "missing {}", shape_path.display());
        let shape = ShapeFile::from_path(&shape_path).expect("parse DMBSA");
        for (i, lvl) in shape
            .lod_controls
            .first()
            .map(|c| c.distance_levels.iter().enumerate())
            .into_iter()
            .flatten()
        {
            let parts = build_mesh_parts_from_shape_lod(&shape, lvl);
            assert!(
                !parts.is_empty(),
                "LOD {i} selection_m={} should have parts",
                lvl.selection_m
            );
        }
        let at25 = build_mesh_parts_from_shape_at_distance(&shape, 25.0);
        let finest = build_mesh_parts_from_shape(&shape);
        assert_eq!(
            at25.len(),
            finest.len(),
            "live LOD distance should not drop exterior parts on DMBSA"
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_consist_shapes_alpha_audit() {
        let trainset = or_pullman_trainset().expect("OPENRAILSRS_MSTS_CONTENT Pullman trainset");
        let shapes = [
            "RF_WP_DMBSA.s",
            "RF_WP_PSB.s",
            "RF_WP_KFC.s",
            "RF_BP_PCFfwd.s",
            "RF_WP_PSG.s",
        ];
        let tex_dirs: Vec<PathBuf> =
            vehicle_texture_search_dirs(&trainset.join(shapes[0]), &trainset);
        let tex_refs: Vec<&Path> = tex_dirs.iter().map(|p| p.as_path()).collect();
        for name in shapes {
            let shape_path = trainset.join(name);
            if !shape_path.is_file() {
                continue;
            }
            let _shape = ShapeFile::from_path(&shape_path).expect("parse");
            let mut meshes = Assets::<Mesh>::default();
            let mut images = Assets::<Image>::default();
            let mut materials = Assets::<StandardMaterial>::default();
            let mut cache = HashMap::new();
            let Some(asset) = load_shape_render_asset_from_path(
                &shape_path,
                &tex_refs,
                Some(crate::launch::LIVE_TRAIN_LOD_DISTANCE_M),
                &mut meshes,
                &mut images,
                &mut materials,
                &mut cache,
                Color::WHITE,
                true,
            ) else {
                continue;
            };
            let mut opaque = 0usize;
            let mut blend = 0usize;
            let mut mask = 0usize;
            let mut dual_mask = 0usize;
            for part in &asset.parts {
                let mat = materials.get(&part.material).expect("mat");
                match mat.alpha_mode {
                    AlphaMode::Opaque => opaque += 1,
                    AlphaMode::Blend | AlphaMode::Add => blend += 1,
                    AlphaMode::Mask(c)
                        if (c - openrailsrs_bevy_scenery::shapes::OR_BLEND_PASS_OPAQUE_CUTOFF)
                            .abs()
                            < 1e-4 =>
                    {
                        // OR BlendATexDiff first pass (ReferenceAlpha=250), not cutout holes.
                        dual_mask += 1;
                        mask += 1;
                    }
                    AlphaMode::Mask(_) => mask += 1,
                    _ => {}
                }
            }
            assert!(
                mask == 0 || (dual_mask == mask && blend >= dual_mask),
                "{name}: unexpected Mask parts (holes) mask={mask} dual={dual_mask} opaque={opaque} blend={blend}"
            );
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_exterior_alpha_modes_audit() {
        let shape_path = or_pullman_trainset()
            .map(|t| t.join("RF_WP_DMBSA.s"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| chiltern_shape_fixture("RF_WP_DMBSA.s"));
        let trainset = shape_path.parent().expect("trainset root");
        if !shape_path.is_file() {
            return;
        }
        let tex_dirs = vehicle_texture_search_dirs(&shape_path, trainset);
        let tex_refs: Vec<&Path> = tex_dirs.iter().map(|p| p.as_path()).collect();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut cache = HashMap::new();
        let asset = load_shape_render_asset_from_path(
            &shape_path,
            &tex_refs,
            Some(crate::launch::LIVE_TRAIN_LOD_DISTANCE_M),
            &mut meshes,
            &mut images,
            &mut materials,
            &mut cache,
            Color::srgb(0.55, 0.58, 0.62),
            true,
        )
        .expect("render asset");
        let mut blend = 0usize;
        let mut opaque = 0usize;
        for part in &asset.parts {
            let mat = materials.get(&part.material).expect("material");
            match mat.alpha_mode {
                AlphaMode::Opaque => opaque += 1,
                AlphaMode::Blend | AlphaMode::Add | AlphaMode::AlphaToCoverage => blend += 1,
                AlphaMode::Mask(_) => {}
                AlphaMode::Premultiplied | AlphaMode::Multiply => blend += 1,
            }
        }
        assert_eq!(opaque, 28, "shell + interior panels should be opaque");
        assert_eq!(blend, 2, "only glass.ace parts should blend");
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_exterior_texture_audit() {
        let shape_path = or_pullman_trainset()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman trainset")
            .join("RF_WP_DMBSA.s");
        assert!(shape_path.is_file(), "missing {}", shape_path.display());
        let shape = ShapeFile::from_path(&shape_path).expect("parse DMBSA");
        let parts = build_mesh_parts_from_shape_at_distance(&shape, 25.0);
        assert!(!parts.is_empty(), "DMBSA should have mesh parts at LOD 25m");
        for part in &parts {
            let strict = shape.texture_for_prim_state_idx(part.prim_state_idx);
            let with_fallback = texture_for_prim_state(&shape, part.prim_state_idx);
            assert_eq!(
                strict, with_fallback,
                "prim_state {} should not use fallback texture heuristics",
                part.prim_state_idx
            );
            if let Some((min, max)) = mesh_uv_aabb(&part.mesh) {
                assert!(
                    (max - min).length_squared() >= 1e-6,
                    "prim_state {} has degenerate UVs",
                    part.prim_state_idx
                );
            }
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_prim_state_z_bias_sane() {
        let shape_path = or_pullman_trainset()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman trainset")
            .join("RF_WP_DMBSA.s");
        assert!(shape_path.is_file(), "missing {}", shape_path.display());
        let shape = ShapeFile::from_path(&shape_path).expect("parse DMBSA");
        for (i, ps) in shape.prim_states.iter().enumerate() {
            let z = ps.z_bias.unwrap_or(0.0);
            assert!(
                z.is_finite() && z.abs() < 100.0,
                "prim_state {i} name={:?} shader={:?} tex={:?} z_bias={z} z_buf={}",
                ps.name,
                shape.shader_names.get(ps.shader_idx.max(0) as usize),
                ps.tex_indices
                    .first()
                    .and_then(|ti| shape.texture_filenames.get(*ti as usize)),
                ps.z_buf_mode
            );
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn no_huge_depth_bias_in_bevy_materials() {
        let shape_path = or_pullman_trainset()
            .expect("OPENRAILSRS_MSTS_CONTENT Pullman trainset")
            .join("RF_WP_DMBSA.s");
        assert!(shape_path.is_file(), "missing {}", shape_path.display());
        let trainset = shape_path.parent().expect("trainset");
        let tex_dirs = vehicle_texture_search_dirs(&shape_path, trainset);
        let tex_refs: Vec<&Path> = tex_dirs.iter().map(|p| p.as_path()).collect();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut cache = HashMap::new();
        let asset = load_shape_render_asset_from_path(
            &shape_path,
            &tex_refs,
            Some(crate::launch::LIVE_TRAIN_LOD_DISTANCE_M),
            &mut meshes,
            &mut images,
            &mut materials,
            &mut cache,
            Color::srgb(0.55, 0.58, 0.62),
            true,
        )
        .expect("render asset");
        for part in &asset.parts {
            let mat = materials.get(&part.material).expect("material");
            assert!(
                mat.depth_bias.is_finite() && mat.depth_bias.abs() <= MSTS_Z_BIAS_CLAMP,
                "prim_state {} depth_bias={}",
                part.prim_state_idx,
                mat.depth_bias
            );
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn pullman_train_exterior_single_sided_back_cull() {
        use bevy::render::render_resource::Face;

        let shape_path = or_pullman_trainset()
            .map(|t| t.join("RF_WP_DMBSA.s"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| chiltern_shape_fixture("RF_WP_DMBSA.s"));
        let path = shape_path;
        assert!(
            path.is_file(),
            "missing Pullman or examples fixture {}",
            path.display()
        );
        let trainset = path.parent().expect("trainset");
        let tex_dirs = vehicle_texture_search_dirs(&path, trainset);
        let tex_refs: Vec<&Path> = tex_dirs.iter().map(|p| p.as_path()).collect();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut cache = HashMap::new();
        let asset = load_shape_render_asset_from_path(
            &path,
            &tex_refs,
            Some(crate::launch::LIVE_TRAIN_LOD_DISTANCE_M),
            &mut meshes,
            &mut images,
            &mut materials,
            &mut cache,
            Color::srgb(0.55, 0.58, 0.62),
            true,
        )
        .expect("render asset");
        for part in &asset.parts {
            let mat = materials.get(&part.material).expect("material");
            assert!(
                !mat.double_sided,
                "prim_state {} should be single-sided train exterior",
                part.prim_state_idx
            );
            assert_eq!(
                mat.cull_mode,
                Some(Face::Back),
                "prim_state {} should cull back faces (OR CullCounterClockwise)",
                part.prim_state_idx
            );
        }
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman"]
    fn mesh_triangle_vertex_count_multiple_of_3() {
        let shape_path = or_pullman_trainset()
            .map(|t| t.join("RF_WP_DMBSA.s"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| chiltern_shape_fixture("RF_WP_DMBSA.s"));
        assert!(
            shape_path.is_file(),
            "missing shape {}",
            shape_path.display()
        );
        let shape = ShapeFile::from_path(&shape_path).expect("parse DMBSA");
        let parts = build_mesh_parts_from_shape_at_distance(&shape, 25.0);
        assert!(!parts.is_empty());
        for part in &parts {
            assert!(
                mesh_triangle_list_valid(&part.mesh),
                "prim_state {} invalid triangle list",
                part.prim_state_idx
            );
        }
        assert!(mesh_triangle_list_valid(
            &build_mesh_from_shape_at_distance(&shape, 25.0).expect("combined mesh")
        ));
    }

    #[test]
    fn vehicle_texture_search_dirs_prefers_trainset_before_route() {
        let route = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
        let tmp = synthetic_trainset();
        let trainset = tmp.path().to_owned();
        let shape = trainset.join("SHAPES/RF_WP_DMBSA.s");
        let dirs = vehicle_texture_search_dirs(&shape, &route);
        assert!(
            dirs.first()
                .is_some_and(|d| d.as_path() == trainset.as_path()),
            "trainset root must be first (OR ReferencePath), got {:?}",
            dirs
        );
        let found = resolve_texture_path_in_dirs(
            &dirs.iter().map(|p| p.as_path()).collect::<Vec<_>>(),
            "bp01.ace",
        );
        assert!(found.is_some());
        assert!(
            found.unwrap().starts_with(&trainset),
            "bp01.ace should resolve from trainset, not route TEXTURES/"
        );
    }

    #[test]
    fn vehicle_texture_root_supports_shapes_subdir_and_flat_trainset() {
        let shapes_layout = Path::new("/tmp/RF_Blue_Pullman/SHAPES/RF_WP_DMBSA.s");
        assert_eq!(
            vehicle_texture_root_for_shape_path(shapes_layout),
            Some(Path::new("/tmp/RF_Blue_Pullman"))
        );

        let flat_layout = Path::new("/tmp/RF_Blue_Pullman/RF_WP_DMBSA.s");
        assert_eq!(
            vehicle_texture_root_for_shape_path(flat_layout),
            Some(Path::new("/tmp/RF_Blue_Pullman"))
        );
    }
}
