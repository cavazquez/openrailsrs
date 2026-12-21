//! Screenshot capture for visual debugging / CI snapshots (#43).
//!
//! Gated by `OPENRAILSRS_SCREENSHOT=<path.png>`.
//!
//! Wait modes:
//! - Default: `OPENRAILSRS_SCREENSHOT_DELAY_S` wall-clock seconds (default 32).
//! - `OPENRAILSRS_SCREENSHOT_AFTER_READY=1`: wait until progressive WORLD spawn
//!   finishes (`WorldSpawnProgress` absent) and at least
//!   `OPENRAILSRS_SCREENSHOT_READY_FRAMES` frames in `Playing` (default 30),
//!   with an optional max wait via `OPENRAILSRS_SCREENSHOT_DELAY_S` (default 60).
//! - `OPENRAILSRS_SCREENSHOT_MIN_ODOMETER_M`: require actual travel before
//!   capture; a timeout fails instead of saving a misleading earlier frame.
//!   `OPENRAILSRS_SCREENSHOT_PAUSE_AT_TARGET=1` holds that checkpoint while
//!   progressive scenery catches up. The accompanying `.stream.json` records
//!   distance, tile coverage and any nearby objects still awaiting activation.
//! - `OPENRAILSRS_SCREENSHOT_AFTER_SERVICE=1`: also require service completion.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};

use crate::viewer_log;
use crate::world::WorldSpawnProgress;

/// Wall-clock timing (not frame delta) so blocking load steps don't skew the delay.
#[derive(Resource)]
pub struct CaptureState {
    path: PathBuf,
    armed_at: Instant,
    /// Readiness timeout, or capture delay when readiness is not required.
    delay: Duration,
    after_ready: bool,
    ready_frames_needed: u32,
    ready_frames: u32,
    captured_at: Option<Instant>,
    image_saved: bool,
    target_odometer_m: Option<f64>,
    pause_at_target: bool,
    after_service: bool,
    during_lightning: bool,
}

pub fn capture_enabled() -> bool {
    std::env::var_os("OPENRAILSRS_SCREENSHOT").is_some_and(|v| !v.is_empty())
}

/// An explicit QA run can hold the initial physical state while scenery and
/// pipelines load. Its first timed action must release pause; no pose or
/// velocity is rewritten to recover a start that already moved downhill.
pub(crate) fn start_paused_for_actions() -> bool {
    cfg!(feature = "dev-tools")
        && capture_enabled()
        && std::env::var("OPENRAILSRS_CAPTURE_START_PAUSED").as_deref() == Ok("1")
        && std::env::var_os("OPENRAILSRS_CAPTURE_ACTIONS").is_some_and(|v| !v.is_empty())
}

impl CaptureState {
    #[cfg(feature = "dev-tools")]
    pub(crate) fn journey_can_start(&self, odometer_m: f64) -> bool {
        self.target_odometer_m
            .is_none_or(|target| odometer_m >= target)
    }
}

/// Menu captures are opt-in QA for relocated binaries and confined packages.
pub fn capture_state_allowed(state: Res<State<crate::route_bootstrap::ViewerAppState>>) -> bool {
    *state.get() == crate::route_bootstrap::ViewerAppState::Playing
        || (*state.get() == crate::route_bootstrap::ViewerAppState::Menu
            && capture_enabled()
            && env_truthy("OPENRAILSRS_SCREENSHOT_MENU")
            // An armed menu selects the service for end-to-end QA. A capture
            // requesting scene readiness must wait for the actual loaded game.
            && !env_truthy("OPENRAILSRS_SCREENSHOT_AFTER_READY"))
}

fn env_truthy(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| {
        let v = v.to_string_lossy();
        v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    })
}

pub fn init_capture(mut commands: Commands) {
    let Some(path) = std::env::var_os("OPENRAILSRS_SCREENSHOT") else {
        return;
    };
    if path.is_empty() {
        return;
    }
    let after_ready = env_truthy("OPENRAILSRS_SCREENSHOT_AFTER_READY");
    let default_delay = if after_ready { 60.0 } else { 32.0 };
    let delay_s = std::env::var("OPENRAILSRS_SCREENSHOT_DELAY_S")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .unwrap_or(default_delay)
        .max(0.0);
    let ready_frames_needed = std::env::var("OPENRAILSRS_SCREENSHOT_READY_FRAMES")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(30)
        .max(1);
    let target_odometer_m = std::env::var("OPENRAILSRS_SCREENSHOT_MIN_ODOMETER_M")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0);
    viewer_log!(
        "openrailsrs-viewer3d: screenshot capture armed → {} (after_ready={after_ready}, delay={delay_s:.0}s, ready_frames={ready_frames_needed})",
        PathBuf::from(&path).display(),
    );
    commands.insert_resource(CaptureState {
        path: PathBuf::from(path),
        armed_at: Instant::now(),
        delay: Duration::from_secs_f32(delay_s),
        after_ready,
        ready_frames_needed,
        ready_frames: 0,
        captured_at: None,
        image_saved: false,
        target_odometer_m,
        pause_at_target: env_truthy("OPENRAILSRS_SCREENSHOT_PAUSE_AT_TARGET"),
        after_service: env_truthy("OPENRAILSRS_SCREENSHOT_AFTER_SERVICE"),
        during_lightning: env_truthy("OPENRAILSRS_SCREENSHOT_DURING_LIGHTNING"),
    });
}

/// A capture-only control allows identical frames with lamps off/low/high.
/// Normal launches never use it, and it does not modify saved player settings.
pub fn apply_light_override(
    capture: Option<Res<CaptureState>>,
    mut live: Option<ResMut<crate::live::LiveDrive>>,
) {
    if capture.is_some()
        && let Some(live) = live.as_mut()
        && let Some(level) = std::env::var("OPENRAILSRS_CAPTURE_HEADLIGHTS")
            .ok()
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|v| *v <= 2)
    {
        live.session.headlights = level;
    }
    if capture.is_some()
        && std::env::var("OPENRAILSRS_CAPTURE_SANDER").is_ok_and(|v| v == "1")
        && let Some(live) = live.as_mut()
        && !live
            .session
            .state
            .rail_adhesion
            .as_ref()
            .is_some_and(|r| r.sander_command)
    {
        let _ = live.session.toggle_sander();
    }
}

fn scenery_ready(progress: Option<Res<WorldSpawnProgress>>) -> bool {
    progress.is_none()
}

pub fn capture_system(
    state: Option<ResMut<CaptureState>>,
    progress: Option<Res<WorldSpawnProgress>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    mut live: Option<ResMut<crate::live::LiveDrive>>,
    scene: CaptureScene,
) {
    let Some(mut state) = state else {
        return;
    };
    match state.captured_at {
        None => {
            let lightning_ok =
                !state.during_lightning || scene.storm.as_ref().is_some_and(|s| s.flash > 0.3);
            if state.during_lightning
                && lightning_ok
                && let Some(live) = live.as_mut()
            {
                live.paused = true; // Freeze the actual event while its GPU upload completes.
            }
            let distance_ok = state.target_odometer_m.is_none_or(|target| {
                live.as_ref()
                    .is_some_and(|live| live.session.state.odometer_m >= target)
            }) && (!state.after_service
                || live.as_ref().is_some_and(|live| live.session.arrived));
            if distance_ok
                && state.target_odometer_m.is_some()
                && state.pause_at_target
                && let Some(live) = live.as_mut()
            {
                live.paused = true;
            }
            let timed_out = state.armed_at.elapsed() >= state.delay;
            #[cfg(feature = "dev-tools")]
            let distance_ok = distance_ok
                && (!std::env::var("OPENRAILSRS_CAMERA_JOURNEY").is_ok_and(|v| v == "aba")
                    || scene.camera_journey.complete);
            #[cfg(feature = "dev-tools")]
            let endurance_ok = scene.soak.as_ref().is_none_or(|s| s.finished());
            #[cfg(not(feature = "dev-tools"))]
            let endurance_ok = true;
            let should_capture = endurance_ok
                && distance_ok
                && lightning_ok
                && if state.after_ready {
                    if scenery_ready(progress) && scene.ready() {
                        state.ready_frames = state.ready_frames.saturating_add(1);
                    } else {
                        state.ready_frames = 0;
                    }
                    state.ready_frames >= state.ready_frames_needed
                } else {
                    state.armed_at.elapsed() >= state.delay
                };
            if timed_out
                && (state.after_ready
                    || state.target_odometer_m.is_some()
                    || state.after_service
                    || state.during_lightning)
                && !should_capture
            {
                viewer_log!(
                    "openrailsrs-viewer3d: screenshot checkpoint timed out before reaching distance/readiness"
                );
                let report = scene.report(live.as_deref());
                let _ = std::fs::write(
                    state.path.with_extension("stream.json"),
                    serde_json::to_vec_pretty(&report).unwrap(),
                );
                exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
                return;
            }
            if should_capture {
                let path = state.path.clone();
                {
                    let report = scene.report(live.as_deref());
                    let report_path = path.with_extension("stream.json");
                    if let Err(err) =
                        std::fs::write(&report_path, serde_json::to_string_pretty(&report).unwrap())
                    {
                        viewer_log!(
                            "openrailsrs-viewer3d: cannot write streaming checkpoint: {err}"
                        );
                    }
                    viewer_log!("openrailsrs-viewer3d: scenery checkpoint {report}");
                }
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_captured_image);
                viewer_log!(
                    "openrailsrs-viewer3d: screenshot requested → {}",
                    path.display()
                );
                state.captured_at = Some(Instant::now());
            }
        }
        Some(t) => {
            // Software rendering can take longer than a fixed two-second delay
            // to return the readback. Only a successfully written fresh image
            // completes the capture; an old file never counts as completion.
            if state.image_saved {
                viewer_log!("openrailsrs-viewer3d: screenshot done, exiting");
                exit.write(AppExit::Success);
            } else if t.elapsed() >= Duration::from_secs(180) {
                viewer_log!("openrailsrs-viewer3d: screenshot readback timed out");
                exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
            }
        }
    }
}

fn save_captured_image(
    captured: On<ScreenshotCaptured>,
    mut state: ResMut<CaptureState>,
    mut exit: MessageWriter<AppExit>,
) {
    let saved = captured
        .image
        .clone()
        .try_into_dynamic()
        .map_err(|e| e.to_string())
        // HDR uses alpha for brightness; match Bevy's RGB screenshot output.
        .and_then(|image| image.to_rgb8().save(&state.path).map_err(|e| e.to_string()));
    match saved {
        Ok(()) => {
            state.image_saved = true;
            viewer_log!(
                "openrailsrs-viewer3d: screenshot saved → {}",
                state.path.display()
            );
        }
        Err(error) => {
            viewer_log!("openrailsrs-viewer3d: cannot save screenshot: {error}");
            exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
        }
    }
}

#[cfg(test)]
mod completion_tests {
    use super::*;

    #[test]
    fn delayed_readback_replaces_stale_image_and_write_failure_never_completes() {
        use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("frame.png");
        std::fs::write(&path, b"stale capture").unwrap();
        let mut app = App::new();
        app.add_message::<AppExit>();
        app.insert_resource(CaptureState {
            path: path.clone(),
            armed_at: Instant::now(),
            delay: Duration::from_secs(60),
            after_ready: true,
            ready_frames_needed: 5,
            ready_frames: 5,
            captured_at: Some(Instant::now() - Duration::from_secs(10)),
            image_saved: false,
            target_odometer_m: None,
            pause_at_target: false,
            after_service: false,
            during_lightning: false,
        });
        // An old PNG and elapsed time beyond the former exit delay are not a
        // delivered readback. The actual image event must successfully write.
        assert!(!app.world().resource::<CaptureState>().image_saved);
        let image = Image::new_fill(
            Extent3d {
                width: 2,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[20, 40, 80, 255],
            TextureFormat::Rgba8UnormSrgb,
            Default::default(),
        );
        let entity = app
            .world_mut()
            .spawn_empty()
            .observe(save_captured_image)
            .id();
        app.world_mut().trigger(ScreenshotCaptured {
            entity,
            image: image.clone(),
        });
        assert!(app.world().resource::<CaptureState>().image_saved);
        assert_eq!(
            image::open(&path).unwrap().to_rgb8().get_pixel(0, 0).0,
            [20, 40, 80]
        );
        let fresh = std::fs::read(&path).unwrap();
        {
            let mut state = app.world_mut().resource_mut::<CaptureState>();
            state.path = temp.path().join("missing-parent/frame.png");
            state.image_saved = false;
        }
        app.world_mut()
            .trigger(ScreenshotCaptured { entity, image });
        assert!(!app.world().resource::<CaptureState>().image_saved);
        assert!(
            app.world()
                .resource::<Messages<AppExit>>()
                .iter_current_update_messages()
                .any(|exit| matches!(exit, AppExit::Error(_)))
        );
        assert_eq!(std::fs::read(path).unwrap(), fresh);
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct CaptureScene<'w, 's> {
    connections: Option<Res<'w, crate::train_connections::ConnectionDiagnostics>>,
    joints: Option<Res<'w, crate::train_connections::JacobsJoints>>,
    mirrors: Option<Res<'w, crate::mirrors::Mirrors>>,
    people: Option<Res<'w, crate::platform_people::PlatformPeople>>,
    snow_tracks: Option<Res<'w, crate::snow_tracks::SnowTracks>>,
    #[cfg(feature = "dev-tools")]
    soak: Option<Res<'w, crate::soak::Soak>>,
    terrain_progress: Option<Res<'w, crate::terrain_spawn::TerrainSpawnProgress>>,
    terrain_stream: Option<Res<'w, crate::terrain_spawn::TerrainTileStream>>,
    world: Option<Res<'w, crate::world::WorldScene>>,
    activation: Option<Res<'w, crate::world::WorldSceneryStreamState>>,
    window: Option<Res<'w, crate::view_window::ViewWindow>>,
    origin: Option<Res<'w, crate::floating_origin::FloatingOrigin>>,
    entities: Option<Res<'w, crate::world_tile_index::WorldTileEntityIndex>>,
    focus: Option<Res<'w, crate::world::RouteFocus>>,
    sun: Option<Res<'w, crate::route_lighting::RouteSunState>>,
    moon: Option<Res<'w, crate::moon::MoonState>>,
    environment: Option<Res<'w, crate::environment::LiveEnvironment>>,
    content: Option<Res<'w, crate::player_launch::ActivePlayerContent>>,
    storm: Option<Res<'w, crate::storm::StormState>>,
    performance: Res<'w, crate::performance::JourneyPerformance>,
    graphics_memory: Res<'w, crate::gpu_memory::GraphicsMemory>,
    residency: Res<'w, crate::gpu_memory::ResidencyPolicy>,
    cleanup: Res<'w, crate::scene_cleanup::SceneCleanup>,
    render_budget: Res<'w, crate::render_budget::RenderBudget>,
    weather_particles: Res<'w, crate::weather_particles::WeatherParticles>,
    weather_state: Option<Res<'w, crate::weather_state::WeatherState>>,
    weather_journey: Option<Res<'w, crate::weather_journey_telemetry::WeatherJourneyTelemetry>>,
    enhanced_scenery: Res<'w, crate::enhanced_scenery::EnhancedScenery>,
    world_draws: Res<'w, crate::world_instancing::WorldDrawCounters>,
    #[cfg(feature = "dev-tools")]
    camera_journey: Res<'w, crate::dev_camera::CameraJourney>,
    #[cfg(feature = "dev-tools")]
    equipment_capture: Option<Res<'w, crate::equipment_capture::EquipmentCapture>>,
    #[cfg(feature = "dev-inspector")]
    inspector: Option<Res<'w, crate::dev_inspector::InspectorState>>,
    #[cfg(any(feature = "dev-tools", feature = "experimental-framepace"))]
    dev_metrics: Option<Res<'w, crate::dev_metrics::DevMetrics>>,
    renderer_selection: Res<'w, crate::weather_execution::RendererSelection>,
    pipelines: Option<Res<'w, crate::performance::ScenePipelineStatus>>,
    audio: Option<Res<'w, crate::native_audio::NativeAudio>>,
    effects: Option<Res<'w, crate::train_effects::TrainEffects>>,
    boards: Option<Res<'w, crate::destination_boards::Boards>>,
    contact: Query<'w, 's, &'static bevy::pbr::ContactShadows>,
    equipment_poses: Query<
        'w,
        's,
        (
            &'static crate::rolling_stock_anim::TrainKeyedAnim,
            &'static Transform,
        ),
    >,
    fog: Option<Res<'w, crate::ground_fog::FogDiagnostics>>,
    electric_contacts: Option<Res<'w, crate::electric_contact::ElectricContacts>>,
    motion: Option<Res<'w, crate::train_motion::TrainMotion>>,
    station_lighting: Option<Res<'w, crate::station_lighting::StationLighting>>,
    weather_obstacles: Option<Res<'w, crate::effect_obstacles::EffectObstacles>>,
    camera_collision: Option<Res<'w, crate::camera_collision::CameraCollision>>,
    road_cars: Query<
        'w,
        's,
        (
            &'static crate::road_cars::RoadCarMotion,
            &'static GlobalTransform,
        ),
    >,
    road_crossings: Option<Res<'w, crate::crossing_visual::RoadCrossings>>,
    passenger_eye: Option<Res<'w, crate::camera::PassengerCamState>>,
    windows_schedule: Option<Res<'w, crate::building_windows::WindowSchedules>>,
    adaptive: Option<Res<'w, crate::adaptive_graphics::AdaptiveGraphics>>,
    train_lamps: Query<
        'w,
        's,
        (
            &'static bevy::light::SpotLight,
            Option<&'static crate::train_lighting::Headlamp>,
            Option<&'static crate::train_presentation::PassengerLight>,
        ),
    >,
    cab_diagnostic: Option<Res<'w, crate::cab_render::CabRenderDiagnostic>>,
    wet_surfaces: Option<Res<'w, crate::wet_surfaces::WetSurfaces>>,
    lod_fades: Query<'w, 's, &'static crate::world_lod_fade::LodFade>,
    menu_nodes: Query<
        'w,
        's,
        (
            &'static Name,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
    >,
    ui_text: Query<
        'w,
        's,
        (
            &'static Text,
            &'static ComputedNode,
            &'static Node,
            Option<&'static InheritedVisibility>,
        ),
    >,
    menu: Option<Res<'w, crate::player_launch::PlayerLaunchMenu>>,
    camera: Query<
        'w,
        's,
        (
            &'static Transform,
            &'static Projection,
            Option<&'static crate::camera::OrbitState>,
            Has<bevy::render::view::NoIndirectDrawing>,
        ),
        (With<Camera3d>, Without<crate::mirrors::MirrorCamera>),
    >,
    train_parts: Query<
        'w,
        's,
        &'static openrailsrs_bevy_scenery::shapes::ShapeAnimBinding,
        With<crate::rolling_stock_anim::TrainExteriorAnimPart>,
    >,
    cars: Query<
        'w,
        's,
        (
            &'static crate::rolling_stock::ConsistCarIndex,
            &'static crate::rolling_stock_anim::TrainCarTrackOffset,
            &'static crate::rolling_stock_anim::TrainCarSupports,
            &'static GlobalTransform,
        ),
    >,
}

impl CaptureScene<'_, '_> {
    pub(crate) fn ready(&self) -> bool {
        self.terrain_progress.is_none()
            && self
                .activation
                .as_ref()
                .is_none_or(|state| state.pending_auxiliary_count() == 0)
            && self
                .terrain_stream
                .as_ref()
                .is_none_or(|stream| stream.pending_work() == 0)
            && self.pipelines.as_ref().is_none_or(|p| p.ready())
            && self.lod_fades.is_empty()
    }
    fn equipment_capture_report(&self) -> serde_json::Value {
        #[cfg(feature = "dev-tools")]
        {
            self.equipment_capture
                .as_ref()
                .map_or(serde_json::Value::Null, |s| serde_json::json!(s.results))
        }
        #[cfg(not(feature = "dev-tools"))]
        {
            serde_json::Value::Null
        }
    }
    fn report(&self, live: Option<&crate::live::LiveDrive>) -> serde_json::Value {
        let deferred = self
            .world
            .as_ref()
            .zip(self.activation.as_ref())
            .zip(self.window.as_ref())
            .map(|((world, state), window)| {
                state.pending_shape_count(world, window.center_world, window.radius_m)
            });
        let camera =
            self.camera
                .single()
                .ok()
                .and_then(|(transform, projection, orbit, no_indirect)| {
                    let focus = self.focus.as_ref()?;
                    let shift = self
                        .origin
                        .as_ref()
                        .map_or(Vec3::ZERO, |origin| origin.shift);
                    let base =
                        Vec3::new(focus.center.x, focus.height_origin, focus.center.z) + shift;
                    let Projection::Perspective(projection) = projection else {
                        return None;
                    };
                    Some(serde_json::json!({
                        "position_world": (transform.translation + base).to_array(),
                        "rotation_xyzw": transform.rotation.to_array(),
                        "target_world": orbit.map(|orbit| (orbit.focus + base).to_array()),
                        "yaw_rad": orbit.map(|orbit| orbit.yaw),
                        "pitch_rad": orbit.map(|orbit| orbit.pitch),
                        "distance_m": orbit.map(|orbit| orbit.distance),
                        "fov_y_rad": projection.fov,
                        "aspect_ratio": projection.aspect_ratio,
                        "indirect_drawing": !no_indirect,
                    }))
                });
        let shared_shapes: std::collections::HashSet<_> = self
            .train_parts
            .iter()
            .map(|binding| std::sync::Arc::as_ptr(&binding.shape) as usize)
            .collect();
        let extras = serde_json::json!({
            "destination_displays":self.boards.as_ref().map(|b|b.report()),
            "contact_shadow_steps":self.contact.iter().map(|c|c.linear_steps).collect::<Vec<_>>(),
            "learning":live.and_then(|l|l.session.state.learning.as_ref()),
            "cab_equipment":live.map(|l|&l.session.state.cab_equipment),
            "driving_report":live.map(|l|&l.session.state.driving_report),
            "equipment_poses":self.equipment_poses.iter().filter(|(a,_)|matches!(a.kind,crate::rolling_stock_anim::RollingStockPartKind::LeftWindow|crate::rolling_stock_anim::RollingStockPartKind::RightWindow|crate::rolling_stock_anim::RollingStockPartKind::CabDoor|crate::rolling_stock_anim::RollingStockPartKind::Buffer)).map(|(a,t)|serde_json::json!({"kind":format!("{:?}",a.kind),"key":a.key,"translation":t.translation.to_array(),"rotation":t.rotation.to_array()})).collect::<Vec<_>>(),
        });
        let mut report = serde_json::json!({
            "geometry_cache":crate::prepared_geometry::report(),
            "shape_stages":crate::performance::shape_stages_report(),
            "system_stages":crate::performance::system_stages_report(),
            "residency": {"pressured":self.residency.pressured,"transitions":self.residency.transitions,"budget_mib":self.residency.budget_mib,"basis":self.residency.basis},
            "scene_cleanup":self.cleanup.report(),
            "source_cache":openrailsrs_content::source_cache::report(),
            "flexible_connections":self.connections.as_deref(),
            "jacobs_joints":self.joints.as_ref().map(|j|j.0.iter().map(|((vehicle,matrix),pose)|serde_json::json!({"vehicle":vehicle,"matrix":matrix,"translation":pose.translation.to_array(),"rotation":pose.rotation.to_array()})).collect::<Vec<_>>()),
            "mirrors":self.mirrors.as_ref().map(|m|serde_json::json!({"views":m.views,"frames":m.rendered_frames,"resolution":m.resolution})),
            "platform_people":self.people.as_deref(),
            "snow_tracks":self.snow_tracks.as_ref().map(|s|s.report()),
            "odometer_m": live.map(|live| live.session.state.odometer_m),
            "service_complete": live.map(|live| live.session.arrived),
            "cpu_tiles": self.world.as_ref().map(|world| world.loaded_tiles.len()),
            "gpu_tiles": self.entities.as_ref().map(|index| index.tile_count()),
            "gpu_entities": self.entities.as_ref().map(|index| index.entity_count()),
            "unactivated_near_shapes": deferred,
            "pending_terrain_tiles": self.terrain_stream.as_ref().map_or(0,|stream| stream.pending_work()),
            "floating_origin_shift": self.origin.as_ref().map(|origin| origin.shift.to_array()),
            "clock_time_s": live.map(|live| live.clock_time_s()),
            "camera": camera,
            "cab_view": self.cab_diagnostic.as_ref().and_then(|diag| diag.report.as_ref()),
            "solar_direction": self.sun.as_ref().map(|sun| sun.direction.to_array()),
            "sunrise_s": self.sun.as_ref().and_then(|sun| sun.environment.map(|env| env.rise_time_s)),
            "sunset_s": self.sun.as_ref().and_then(|sun| sun.environment.map(|env| env.set_time_s)),
            "train_animated_parts": self.train_parts.iter().count(),
            "train_shared_shapes": shared_shapes.len(),
            "performance": self.performance.report(),
            "equipment_actions": self.equipment_capture_report(),
            "renderer": self.pipelines.as_ref().and_then(|p|p.device()),
            "render_resources": self.pipelines.as_ref().and_then(|p|p.render_resources()),
            "native_audio": self.audio.as_ref().and_then(|a| a.engine.as_ref().map(|engine|engine.report())),
            "shader_pipelines": self.pipelines.as_ref().map(|p| {
                let (pending, failed) = p.counts();
                serde_json::json!({"pending":pending,"failed":failed})
            }),
            "pending_gpu_uploads": self.pipelines.as_ref().map(|p| p.pending_uploads()),
            "headlights": live.map(|live| live.session.headlights),
            "cab_light": live.map(|live| live.session.cab_light),
            "wiper": live.map(|live| live.session.wiper_active),
            "train_effects":self.effects.as_ref().map(|effects|effects.report()),
            "wetness":self.wet_surfaces.as_ref().map(|wet|wet.wetness),
            "snow_cover":self.wet_surfaces.as_ref().map(|wet|wet.snow_cover),
            "native_signal_programs":live.map(|l|l.session.native_signals.count()),
            "native_signal_errors":live.map(|l|&l.session.native_signals.errors),
            "active_lod_fades":self.lod_fades.iter().count(),
            "station_results":live.map(|live|&live.session.gameplay.stop_results),
            "quick_station_practice":live.map(|live|live.session.gameplay.quick_station_practice),
            "traffic": live.map(|live| live.traffic.services.iter().map(|s| serde_json::json!({"id":s.id,"departed":s.departed,"odometer_m":s.session.state.odometer_m,"edge":s.session.current_edge_id(),"velocity_kmh":s.session.velocity_mps()*3.6,"stops":s.session.gameplay.stop_results.len(),"arrived":s.session.arrived})).collect::<Vec<_>>()),
        });
        let mut cars: Vec<_> = self
            .cars
            .iter()
            .filter(|(_, offset, _, _)| offset.track_index == 0)
            .collect();
        cars.sort_by_key(|(index, _, _, _)| index.0);
        report["train_formation"] = serde_json::json!(cars.iter().enumerate().map(
            |(slot, (index, offset, supports, transform))| {
                let previous = slot.checked_sub(1).map(|i| cars[i]);
                serde_json::json!({
                    "index": index.0,
                    "offset_m": offset.offset_m,
                    "position_render_m": transform.translation().to_array(),
                    "rotation_xyzw": transform.rotation().to_array(),
                    "supports_m": [supports.front_m, supports.rear_m],
                    "centre_spacing_m": previous.map(|(_, _, _, other)| transform.translation().distance(other.translation())),
                    "path_spacing_m": previous.map(|(_, other, _, _)| (offset.offset_m - other.offset_m).abs()),
                })
            }
        ).collect::<Vec<_>>());
        report["electric_contacts"] = serde_json::json!(
            self.electric_contacts
                .as_ref()
                .map(|contacts| contacts.report())
        );
        report["drive_controls"] = serde_json::json!(live.map(|l| serde_json::json!({
            "throttle": l.session.driver_throttle,
            "brake": l.session.driver_brake,
            "direction": l.session.driver_direction,
            "paused": l.paused,
            "missed_stops": l.session.gameplay.missed_stops,
            "traffic_brake_assistance": l.session.traffic_brake_assistance,
            "braking_intervention": l.session.braking_intervention(),
            "traction_load_fraction": l.session.cab_telemetry().traction_load_fraction,
        })));
        report["camera_collision"] = serde_json::json!({
            "corrections": self.camera_collision.as_ref().map(|state| state.corrections),
        });
        report["obstacles"] = serde_json::json!(self.weather_obstacles.as_ref().map(|obstacles| {
            serde_json::json!({
                "origin_m": obstacles.origin.to_array(),
                "solid_count": obstacles.solids.len(),
                "solids": obstacles.solids.iter().take(192).map(|solid| serde_json::json!({
                    "min": solid.min.to_array(), "max": solid.max.to_array(),
                    "train": solid.owner.is_some(),
                })).collect::<Vec<_>>(),
            })
        }));
        report["road_crossings"] = serde_json::json!(self.road_crossings.as_ref().map(|crossings| {
            serde_json::json!({
                "stops": crossings.stops.iter().take(128).map(|(point, closed)| serde_json::json!({
                    "position_render_m": point.to_array(), "closed": closed,
                })).collect::<Vec<_>>(),
                "unresolved": crossings.unresolved.iter().take(128).collect::<Vec<_>>(),
            })
        }));
        report["road_cars"] =
            serde_json::json!(self.road_cars.iter().take(128).map(|(car, pose)| {
            serde_json::json!({
                "position_render_m": pose.translation().to_array(),
                "start_render_m": car.start.to_array(), "end_render_m": car.end.to_array(),
                "path_fraction": car.t, "speed_mps": car.speed_mps,
                "length_m": car.length_m, "follows_rdb": car.curve.is_some(),
            })
        }).collect::<Vec<_>>());
        report["crossings"] = serde_json::json!(live.map(|l| &l.session.state.crossings));
        report["operational_yards"] =
            serde_json::json!(live.map(|l| &l.session.state.yard_operations));
        report["moving_decks"] = serde_json::json!(live.map(|l| l.session.yard_device_poses()));
        report["physical_motion"] = serde_json::json!(live.map(|l| &l.session.state.bogies));
        report["steam_boilers"] = serde_json::json!(live.map(|l| &l.session.state.steam_boilers));
        report["diesel"] = serde_json::json!(live.map(|l| &l.session.state.diesel));
        report["rack"] = serde_json::json!(live.map(|l| &l.session.state.rack));
        report["refilling"] = serde_json::json!(live.and_then(|l| l.session.refilling.as_ref()));
        report["traffic_operations"] = serde_json::json!(live.map(|l| serde_json::json!({
            "player_service":l.session.service_id,"control_history":l.traffic.control_history,
            "cars":l.session.formation.cars.len(),"coupled":l.session.formation.coupled_count,
            "other_services":l.traffic.services.iter().map(|s|serde_json::json!({"id":s.id,"cars":s.session.formation.cars.len(),"head_m":s.session.head_chainage_m(),"speed_mps":s.session.velocity_mps(),"departed":s.departed})).collect::<Vec<_>>(),
            "coupling_receipts":l.traffic.couplings.len(),"passing":l.session.passing_status(),
            "yard_deliveries":l.traffic.yard_inventory(&l.session),
        })));
        report["rail_adhesion"] =
            serde_json::json!(live.and_then(|l| l.session.state.rail_adhesion.as_ref()));
        report["weather_journey"] = self
            .weather_journey
            .as_ref()
            .map_or(serde_json::Value::Null, |journey| journey.report());
        report["ui_layout"] = serde_json::Value::Array(self.menu_nodes.iter().filter(|(name, _, _)| {
                name.as_str().starts_with("ui-") || name.as_str().starts_with("home-")
                    || name.as_str().starts_with("choice-")
                    || name.as_str().starts_with("train-")
                    || name.as_str().starts_with("itinerary-")
                    || matches!(name.as_str(), "player-menu" | "player-scroll" | "launch-footer" | "launch-unavailable")
            }).map(|(name, node, transform)| {
                let center = transform.translation;
                let size = node.size();
                serde_json::json!({"name": name.as_str(), "min": (center - size * 0.5).to_array(), "max": (center + size * 0.5).to_array()})
            }).collect::<Vec<_>>());
        report["ui_text"] = serde_json::Value::Array(self.ui_text.iter().filter(|(text, _, _, _)| !text.0.trim().is_empty()).map(|(text, node, style, visibility)| {
            serde_json::json!({"text": text.0, "size": node.size().to_array(), "visible": style.display != Display::None && visibility.is_none_or(|visibility| visibility.get())})
        }).collect());
        report["menu_catalogue"] = self
            .menu
            .as_ref()
            .map_or(serde_json::Value::Null, |menu| menu.catalogue_report());
        if let (Some(out), Some(extra)) = (report.as_object_mut(), extras.as_object()) {
            out.extend(extra.clone());
        }

        if let Some(environment) = self.environment.as_ref()
            && let Some(content) = self.content.as_ref()
        {
            report["environment"] = serde_json::json!({
                "selection": content.environment, "effective_weather": content.weather,
                "location": environment.location, "timezone": environment.timezone.as_ref().and_then(|tz| tz.iana_name()),
                "utc": environment.utc, "local_clock": environment.real_clock(content.environment).map(|t|t.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()),
                "sample": environment.current_sample(content.environment), "status":environment.network_status,
            });
        }
        report["storm"] = self
            .storm
            .as_ref()
            .map_or(serde_json::Value::Null, |s| s.report());
        #[cfg(feature = "dev-inspector")]
        {
            report["dev_inspector"] = self
                .inspector
                .as_ref()
                .map_or(serde_json::Value::Null, |s| s.snapshot.clone());
        }
        #[cfg(feature = "dev-tools")]
        {
            report["camera_journey"] = self.camera_journey.report();
        }
        report["station_lighting"] = self
            .station_lighting
            .as_ref()
            .map_or(serde_json::Value::Null, |s| s.report());
        report["weather_shelter"]=self.weather_obstacles.as_ref().map_or(serde_json::Value::Null,|s|serde_json::json!({"roof_triangles":s.roofs.len(),"refreshes":s.refreshes,"shared_cpu_gpu":true}));
        report["vehicle_equipment"]=live.map_or(serde_json::Value::Null,|l|serde_json::json!({"active_cab":l.session.cab_vehicle(),"cars":l.session.state.vehicle_systems}));
        report["passenger_eye"] = self.passenger_eye.as_ref().map_or(
            serde_json::Value::Null,
            |p| serde_json::json!({"vehicle":p.consist_car,"head_msts":p.head_msts.to_array()}),
        );
        report["building_windows"] = self
            .windows_schedule
            .as_ref()
            .map_or(serde_json::Value::Null, |s| s.report());
        report["shared_geometry"] = crate::shared_geometry::report();
        report["prepared_geometry"] = crate::prepared_geometry::report();
        report["render_budget"] = serde_json::to_value(&*self.render_budget).unwrap_or_default();
        report["adaptive_graphics"]=self.adaptive.as_ref().map_or(serde_json::Value::Null,|s|serde_json::json!({"level":s.level,"changes":s.changes,"filtered_ms":s.filtered_ms}));
        report["train_lamps"]=serde_json::json!(self.train_lamps.iter().filter(|(l,_,_)|l.intensity>0.).map(|(l,h,p)|serde_json::json!({"service":h.map(|h|h.service_index),"vehicle":h.map(|h|h.vehicle_index).or_else(||p.map(|p|p.vehicle)),"passenger":p.is_some(),"intensity":l.intensity,"shadows":l.shadow_maps_enabled,"range":l.range})).collect::<Vec<_>>());
        report["draw_calls"] = self.world_draws.report();
        report["enhanced_scenery"] = self.enhanced_scenery.report();
        report["weather_state"] = self.weather_state.as_ref().map_or(serde_json::Value::Null,|s|serde_json::json!({"atmosphere":s.atmosphere,"profile":s.profile,"seed":s.seed,"live":s.live,"journey":s.journey,"elapsed_s":s.timeline_elapsed_s(),"advection":s.advection}));
        report["moon"] = self.moon.as_ref().map_or(serde_json::Value::Null, |m| serde_json::json!({"illuminated":m.illuminated,"altitude_deg":m.altitude_deg,"date":m.date,"lux":m.lux}));
        #[cfg(any(feature = "dev-tools", feature = "experimental-framepace"))]
        {
            report["dev_diagnostics"] = self
                .dev_metrics
                .as_ref()
                .map_or(serde_json::Value::Null, |m| m.report());
        }
        report["graphics_memory"] =
            serde_json::to_value(&self.graphics_memory.0).unwrap_or_default();
        let (hits, misses) = openrailsrs_bevy_scenery::texture_cache::telemetry();
        report["texture_cache"] = serde_json::json!({"hits":hits,"misses":misses,"directory":openrailsrs_bevy_scenery::texture_cache::cache_dir()});
        report["texture_upload"] = serde_json::json!({
            "device_formats": format!("{:?}", openrailsrs_bevy_scenery::gpu_textures::device_texture_formats()),
            "policy": "authored DXT blocks when supported; lossless RGBA fallback",
        });
        report["weather_particles"] = self.weather_particles.report();
        report["fog"] = self
            .fog
            .as_ref()
            .map_or(serde_json::Value::Null, |f| f.report());
        report["train_motion"] = self
            .motion
            .as_ref()
            .map_or(serde_json::Value::Null, |m| m.report());
        report["renderer_selection"] =
            serde_json::to_value(*self.renderer_selection).unwrap_or_default();
        report
    }
}
