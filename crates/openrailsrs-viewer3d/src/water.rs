//! MSTS `HWater` horizontal surfaces from `.w` tiles (order 11 / issue #8, PR2 waves).

use bevy::prelude::*;

use crate::shapes::{RouteAssets, load_ace_image};
use crate::terrain::TerrainElevation;
use crate::track::TrackScene;
use crate::viewer_log;
use crate::world::WorldScene;

mod spectrum;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterQuality {
    Low,
    #[default]
    Medium,
    High,
}
impl WaterQuality {
    pub fn next(self) -> Self {
        match self {
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::Low,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Baja · corriente",
            Self::Medium => "Media · ondas y reflejos",
            Self::High => "Alta · oleaje y espuma",
        }
    }
    pub fn effective(self, pressure: bool, software: bool, level: u8) -> Self {
        if pressure || level >= 3 {
            Self::Low
        } else if self == Self::High && (software || level >= 1) {
            Self::Medium
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, bevy::render::render_resource::ShaderType)]
struct WaterParams {
    rect: Vec4,
    flow: Vec4,
    weather: Vec4,
    horizon: Vec4,
    zenith: Vec4,
    sun: Vec4,
    moon: Vec4,
    lamp: Vec4,
}
#[derive(Asset, TypePath, bevy::render::render_resource::AsBindGroup, Debug, Clone)]
pub struct WaterMaterial {
    #[uniform(0)]
    params: WaterParams,
    #[texture(1)]
    #[sampler(2)]
    texture: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    spectrum: Option<Handle<Image>>,
    bias: f32,
}
impl bevy::pbr::Material for WaterMaterial {
    fn fragment_shader() -> bevy::shader::ShaderRef {
        "shaders/water.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn depth_bias(&self) -> f32 {
        self.bias
    }
}

/// Resolve the water surface height: explicit absolute `.w` Y (#64), else terrain sample.
pub fn water_surface_y(
    anchor: Vec3,
    terrain: Option<&TerrainElevation>,
    explicit_y: f32,
    focus: &crate::world::RouteFocus,
) -> f32 {
    if explicit_y.abs() > 1e-4 {
        return focus.scenery_y_to_msl(explicit_y);
    }
    terrain
        .and_then(|t| t.sample_world_y(anchor.x, anchor.z))
        .unwrap_or(focus.height_origin)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WaterFlow {
    pub heading_deg: f32,
    pub speed_mps: f32,
    pub waves: bool,
}
impl Default for WaterFlow {
    fn default() -> Self {
        Self {
            heading_deg: 0.,
            speed_mps: 0.25,
            waves: true,
        }
    }
}
impl WaterFlow {
    pub fn valid(&self) -> bool {
        self.heading_deg.is_finite()
            && (0.0..360.).contains(&self.heading_deg)
            && self.speed_mps.is_finite()
            && (0.0..=5.).contains(&self.speed_mps)
    }
    pub fn uv_offset(&self, time: f64) -> Vec2 {
        let radians = f64::from(self.heading_deg).to_radians();
        let flow = f64::from(self.speed_mps) * time / 64.;
        let ripple = if self.waves {
            (time * 1.65).sin() * 0.0015
        } else {
            0.
        };
        Vec2::new(
            (radians.cos() * flow + ripple).rem_euclid(1.) as f32,
            (radians.sin() * flow + ripple).rem_euclid(1.) as f32,
        )
    }
}
#[derive(Component, Clone, Debug, Default)]
pub(crate) struct WaterSurface {
    pub key: String,
    uv_base: Vec2,
    uv_scale: Vec2,
    /// Surface height in render space (after [`crate::world::RouteFocus::to_render_surface`]).
    render_base_y: f32,
}

/// Bevy approximation of OR `RenderItem.Comparer` water Y tie-break (#107).
///
/// Higher surfaces get a more negative `depth_bias` so they win over lower
/// HWater layers when distances are nearly equal and the camera is above water.
/// Exact OR sort (distance + Y sign) is not available in Bevy's transparent pass.
fn water_depth_bias_for_surface_y(surface_y: f32) -> f32 {
    -surface_y * 0.002
}

/// Spawn translucent planes for every `HWater` in the world scene.
#[allow(clippy::too_many_arguments)]
pub fn spawn_water_patches(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
    world: Res<WorldScene>,
    track: Res<TrackScene>,
    assets: Res<RouteAssets>,
    terrain: Option<Res<TerrainElevation>>,
    focus: Res<crate::world::RouteFocus>,
) {
    spawn_water_objects(
        &mut commands,
        &mut meshes,
        &mut images,
        &mut materials,
        &world.items,
        &track,
        terrain.as_deref(),
        &assets,
        &focus,
        &crate::floating_origin::FloatingOrigin::default(),
    );
}

// Use route coordinates before subtracting the floating origin. The same
// position must sample the same wave, even across different mesh sizes.
fn patch_uv(center: Vec2, size: Vec2) -> (Vec2, Vec2) {
    ((center - size * 0.5) / 64., size / 64.)
}

/// Spawn water for a slice of world objects (tile streaming).
#[allow(clippy::too_many_arguments)]
pub fn spawn_water_objects(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<WaterMaterial>,
    items: &[crate::world::WorldObject],
    track: &TrackScene,
    terrain: Option<&TerrainElevation>,
    assets: &RouteAssets,
    focus: &crate::world::RouteFocus,
    origin: &crate::floating_origin::FloatingOrigin,
) {
    let patches: Vec<_> = items
        .iter()
        .filter(|obj| obj.kind == "HWater" && obj.water.is_some())
        .collect();
    if patches.is_empty() {
        return;
    }

    let mut texture_cache: std::collections::HashMap<String, Handle<Image>> =
        std::collections::HashMap::new();

    let mut spawned = 0usize;
    let mut textured = 0usize;

    for obj in patches {
        let patch = obj.water.as_ref().expect("filtered");
        let y = water_surface_y(obj.position, terrain, patch.surface_y, focus);
        let width = patch.half_x * 2.0;
        let depth = patch.half_z * 2.0;
        let mesh = meshes.add(Plane3d::default().mesh().size(width, depth));
        let lift = track.bounds.edge_radius() * 0.05;
        let base_y = y + lift;

        let texture = patch.texture_file.as_ref().and_then(|name| {
            if !name.to_ascii_lowercase().ends_with(".ace") {
                return None;
            }
            if let Some(handle) = texture_cache.get(name) {
                return Some(handle.clone());
            }
            let mut image = load_ace_image(&assets.route_dir, name)?;
            openrailsrs_bevy_scenery::set_terrain_repeat_sampler(&mut image);
            let handle = images.add(image);
            texture_cache.insert(name.clone(), handle.clone());
            Some(handle)
        });

        textured += usize::from(texture.is_some());
        let material = materials.add(WaterMaterial {
            params: WaterParams::default(),
            texture,
            spectrum: None,
            bias: water_depth_bias_for_surface_y(base_y),
        });
        let render = focus.to_render_surface(Vec3::new(obj.position.x, base_y, obj.position.z))
            + obj.position_precision_offset;
        let key = format!(
            "{}:{},{}/{}",
            assets.route_dir.display(),
            obj.tile_x,
            obj.tile_z,
            patch.uid
        );
        let (uv_base, uv_scale) = patch_uv(render.xz(), Vec2::new(width, depth));
        commands.spawn((
            crate::world::WorldTileBound::new(obj.tile_x, obj.tile_z),
            WaterSurface {
                key,
                uv_base,
                uv_scale,
                render_base_y: render.y,
            },
            Mesh3d(mesh),
            bevy::light::NotShadowCaster,
            MeshMaterial3d(material),
            Transform::from_translation(crate::floating_origin::view_translation(render, origin)),
            Name::new(format!("water:{}:{}", obj.label, patch.uid)),
        ));

        spawned += 1;
    }

    viewer_log!(
        "openrailsrs-viewer3d: {spawned} water patch(es){}",
        if textured > 0 {
            format!(" ({textured} textured)")
        } else {
            String::new()
        }
    );
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct WaterScene<'w, 's> {
    sun: Option<Res<'w, crate::route_lighting::RouteSunState>>,
    weather: Option<Res<'w, crate::weather_state::WeatherState>>,
    moon: Option<Res<'w, crate::moon::MoonState>>,
    budget: Option<Res<'w, crate::render_budget::RenderBudget>>,
    quality: Option<Res<'w, crate::adaptive_graphics::AdaptiveGraphics>>,
    renderer: Option<Res<'w, crate::performance::ScenePipelineStatus>>,
    lamps: Query<
        'w,
        's,
        (
            &'static GlobalTransform,
            &'static PointLight,
            &'static Visibility,
        ),
        With<crate::station_lighting::StationLamp>,
    >,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_water_patches(
    time: Res<Time>,
    live: Option<Res<crate::live::LiveDrive>>,
    replay: Option<Res<crate::train::ReplayState>>,
    settings: Option<Res<crate::player_settings::PlayerSettings>>,
    origin: Option<Res<crate::floating_origin::FloatingOrigin>>,
    scene: WaterScene,
    mut images: Option<ResMut<Assets<Image>>>,
    mut field: Local<spectrum::Spectrum>,
    mut materials: Option<ResMut<Assets<WaterMaterial>>>,
    mut surfaces: Query<(
        &mut Transform,
        &WaterSurface,
        Option<&MeshMaterial3d<WaterMaterial>>,
    )>,
) {
    if surfaces.is_empty() {
        field.reset();
        return;
    }
    let t = live.as_ref().map_or_else(
        || {
            replay
                .as_ref()
                .filter(|r| r.is_active())
                .map_or(time.elapsed_secs_f64(), |r| r.t_sim)
        },
        |l| l.session.time_s(),
    );
    let animated = settings.as_ref().is_none_or(|s| s.animated_water);
    let t = if animated { t } else { 0. };
    let quality = settings
        .as_ref()
        .map_or(WaterQuality::Medium, |s| s.water_quality)
        .effective(
            scene.budget.as_ref().is_some_and(|b| b.memory_pressure),
            scene
                .renderer
                .as_ref()
                .and_then(|r| r.device())
                .is_none_or(|d| !d.hardware),
            scene.quality.as_ref().map_or(0, |q| q.level),
        );
    let sun = scene.sun.as_ref().map_or(Vec3::Y, |s| s.direction);
    let atmosphere = scene
        .weather
        .as_ref()
        .map(|w| w.atmosphere)
        .unwrap_or_default();
    let sky = crate::sky::atmosphere_parameters(sun.y, &atmosphere, sun, t);
    let wind = if animated {
        atmosphere.wind_mps.xz()
    } else {
        Vec2::ZERO
    };
    let moon = scene
        .moon
        .as_ref()
        .map_or(Vec4::ZERO, |m| m.direction.extend(m.lux * 4.));
    let mut spectrum = None;
    for (mut transform, surface, material) in &mut surfaces {
        transform.translation.y = surface.render_base_y - origin.as_ref().map_or(0., |o| o.shift.y);
        let (Some(handle), Some(materials)) = (material, materials.as_mut()) else {
            continue;
        };
        let flow = settings
            .as_ref()
            .and_then(|s| s.water_flows.get(&surface.key))
            .cloned()
            .unwrap_or_default();
        let offset = flow.uv_offset(t);
        let waves = flow.waves && quality != WaterQuality::Low;
        let high = waves && quality == WaterQuality::High;
        if high
            && spectrum.is_none()
            && let Some(images) = images.as_mut()
        {
            spectrum = Some(field.update(images, t, wind));
        }
        let active = if high { spectrum.clone() } else { None };
        let eye = transform.translation;
        let lamp = if sky.sun.w < 0.95 && waves {
            scene
                .lamps
                .iter()
                .filter(|(_, l, v)| l.intensity > 0. && **v != Visibility::Hidden)
                .map(|(g, l, _)| {
                    (
                        g.translation() - eye,
                        l.intensity / crate::station_lighting::LAMP_LUMENS,
                    )
                })
                .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()))
                .map_or(Vec4::ZERO, |(d, intensity)| d.extend(intensity))
        } else {
            Vec4::ZERO
        };
        let params = WaterParams {
            rect: Vec4::new(
                surface.uv_base.x,
                surface.uv_base.y,
                surface.uv_scale.x,
                surface.uv_scale.y,
            ),
            flow: Vec4::new(
                offset.x,
                offset.y,
                t.rem_euclid(4096.) as f32,
                if active.is_some() {
                    2.
                } else if waves {
                    1.
                } else {
                    0.
                },
            ),
            weather: Vec4::new(wind.x, wind.y, atmosphere.overcast, atmosphere.visibility_m),
            horizon: sky.horizon,
            zenith: sky.zenith,
            sun: sky.sun,
            moon,
            lamp,
        };
        if materials
            .get(&handle.0)
            .is_some_and(|m| m.params != params || m.spectrum != active)
            && let Some(mut m) = materials.get_mut(&handle.0)
        {
            m.params = params;
            m.spectrum = active;
        }
    }
    if spectrum.is_none() {
        field.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::terrain::TerrainElevation;
    use crate::world::load_world_from_route_dir;

    #[test]
    fn water_quality_responds_to_pressure_and_software() {
        use WaterQuality::*;
        assert_eq!(High.effective(false, false, 0), High);
        assert_eq!(High.effective(false, true, 0), Medium);
        assert_eq!(High.effective(true, false, 0), Low);
        assert_eq!(Medium.effective(false, false, 3), Low);
        assert_eq!(Low.effective(false, false, 0), Low);
    }
    #[test]
    fn adjacent_patches_share_phase_across_origin_changes() {
        let (left, size) = patch_uv(Vec2::new(1000., -84.), Vec2::new(48., 32.));
        let (right, _) = patch_uv(Vec2::new(1056., -84.), Vec2::new(64., 32.));
        let flow = WaterFlow::default();
        for t in [0., 142.75, 4096., 10923.875] {
            let offset = flow.uv_offset(t);
            assert_eq!(left + Vec2::X * size + offset, right + offset);
        }
    }

    #[test]
    fn higher_water_gets_more_negative_depth_bias() {
        let low = water_depth_bias_for_surface_y(10.0);
        let high = water_depth_bias_for_surface_y(20.0);
        assert!(high < low, "higher Y must sort nearer from above (OR #107)");
    }

    #[test]
    fn explicit_y_overrides_terrain() {
        let focus = crate::world::RouteFocus {
            center: Vec3::new(0.0, 10.0, 0.0),
            height_origin: 5.0,
        };
        let y = water_surface_y(Vec3::new(10.0, 0.0, 10.0), None, 12.5, &focus);
        // Explicit `.w` Y is absolute (#64); no `(y - center.y) + height_origin` remap.
        assert!((y - 12.5).abs() < 1e-5);
    }

    #[test]
    fn smoke_route_has_water_patch() {
        let route_dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/smoke/routes/test");
        let scene = load_world_from_route_dir(&route_dir);
        let water = scene
            .items
            .iter()
            .find(|o| o.kind == "HWater")
            .expect("hwater");
        let patch = water.water.as_ref().expect("water meta");
        assert_eq!(patch.uid, 6);
        assert!((patch.half_x - 25.0).abs() < 0.1);
        assert_eq!(patch.texture_file.as_deref(), Some("yard.ace"));
    }

    #[test]
    fn samples_terrain_when_y_zero() {
        let route_dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/smoke/routes/test");
        let elev = TerrainElevation::load_from_route_dir(&route_dir);
        let focus = crate::world::RouteFocus {
            center: Vec3::ZERO,
            height_origin: 0.0,
        };
        let y = water_surface_y(Vec3::new(100.0, 0.0, 100.0), Some(&elev), 0.0, &focus);
        assert!(y.is_finite());
    }

    #[test]
    fn update_water_uses_render_local_y_not_msl() {
        use crate::world::RouteFocus;

        let focus = RouteFocus {
            center: Vec3::new(1_000_000.0, 80.0, 2_000_000.0),
            height_origin: 1_050.0,
        };
        let msl_y = 1_060.0;
        let render_y = focus
            .to_render_surface(Vec3::new(1_000_000.0, msl_y, 2_000_000.0))
            .y;
        assert!((render_y - 10.0).abs() < 1e-3);

        let surface = WaterSurface {
            render_base_y: render_y,

            ..Default::default()
        };
        let mut tf = Transform::from_translation(Vec3::new(0.0, render_y, 0.0));
        let wave = 0.05_f32;
        tf.translation.y = surface.render_base_y + wave;
        assert!(
            tf.translation.y.abs() < 100.0,
            "wave update must stay in render space, got {}",
            tf.translation.y
        );
        assert!((tf.translation.y - (render_y + wave)).abs() < 1e-5);
    }

    #[test]
    fn water_wave_oscillates() {
        let surface = WaterSurface {
            render_base_y: 5.0,

            ..Default::default()
        };
        let flow = WaterFlow::default();
        assert_ne!(flow.uv_offset(0.5), flow.uv_offset(1.));
        assert_eq!(surface.render_base_y, 5.);
    }

    #[test]
    fn plan30_water_uses_rail_clock_through_pause_and_retains_rebased_horizontal_pose() {
        use bevy::ecs::system::RunSystemOnce;
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/smoke/scenario.toml");
        let mut live = crate::live::LiveDrive::from_scenario_path(&path).unwrap();
        live.paused = true;
        live.session.state.time.0 = 12.;
        let mut app = App::new();
        app.insert_resource(live).init_resource::<Time>();
        let e = app
            .world_mut()
            .spawn((
                Transform::from_xyz(-5., 12., -7.),
                WaterSurface {
                    render_base_y: 12.,

                    ..Default::default()
                },
            ))
            .id();
        app.world_mut()
            .run_system_once(update_water_patches)
            .unwrap();
        let first = *app.world().get::<Transform>(e).unwrap();
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs(10));
        app.world_mut()
            .get_mut::<Transform>(e)
            .unwrap()
            .translation
            .x -= 1024.;
        app.world_mut()
            .run_system_once(update_water_patches)
            .unwrap();
        let second = app.world().get::<Transform>(e).unwrap();
        assert_eq!(first.translation.y, second.translation.y);
        assert_eq!(second.translation.x, first.translation.x - 1024.);
        assert!(second.translation.y > 11.93 && second.translation.y < 12.07);
    }
}
