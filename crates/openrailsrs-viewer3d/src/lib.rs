#![recursion_limit = "256"]
//! Experimental 3D viewer for `openrailsrs` (Bevy).
//!
//! Loads a route directory (`track.toml`) and renders the logical graph as
//! 3D geometry: edges as orange cylinders, nodes as coloured spheres (white
//! Plain, cyan Switch, yellow Station). Optionally replays train position from
//! simulation CSV when launched with a `scenario.toml`.
//!
//! See `docs/VIEWER3D.md` for the full roadmap (issue #8).

// Bevy systems/queries routinely exceed Clippy's default thresholds.
#![allow(clippy::too_many_arguments, clippy::type_complexity)]

pub mod cab_cvf;
pub mod cab_cvf_overlay;
pub mod cab_diag;
pub mod cab_native_instruments;
pub mod cab_panel;
pub mod cab_render;
pub mod cab_screen;
mod cab_selection;
pub mod cab_view;
pub mod camera;
pub mod capture;
mod contact_shadows;
mod content_management;
mod content_package;
pub mod content_validation;
mod crossing_visual;
#[cfg(feature = "dev-tools")]
mod equipment_capture;
pub mod etcs;
mod horizon;
mod mirrors;
mod platform_people;
pub mod scene_cleanup;
mod snow_tracks;
#[cfg(feature = "dev-tools")]
mod soak;
mod train_connections;
mod transparency;
mod visual_fault;
pub use openrailsrs_or_shader::coordinates;
pub mod driving_hud;
pub mod dyntrack;
pub mod enhanced_scenery;
pub mod environment;
pub mod floating_origin;
pub mod forecast;
pub mod forest;
pub mod gameplay;
pub mod hud;
pub mod launch;
pub mod live;
pub mod log;
pub mod multiplayer;
pub mod or_cab_material;
pub mod or_shader {
    pub use openrailsrs_or_shader::*;
}
pub mod cab_mouse;
mod cab_profile;
mod camera_collision;
mod destination_boards;
#[cfg(feature = "dev-tools")]
pub mod dev_camera;
#[cfg(feature = "dev-inspector")]
pub mod dev_inspector;
#[cfg(any(feature = "dev-tools", feature = "experimental-framepace"))]
pub mod dev_metrics;
mod download_queue;
mod effect_obstacles;
pub mod electric_contact;
pub mod gpu_memory;
pub mod ground_fog;
mod incident_recording;
mod issue_report;
mod journey_environment;
pub mod journey_setup;
mod launch_audits;
mod launch_preflight;
mod library_tools;
pub mod moon;
pub mod native_audio;
pub mod night_sky;
pub mod official_content;
pub mod overhead_wire;
pub mod overspeed_flash;
mod particle_textures;
pub mod performance;
pub mod placement_audit;
mod player_backup;
pub mod player_launch;
pub mod player_settings;
pub mod player_study;
pub mod player_ui;
mod portable_save;
pub mod precipitation;
mod prepared_geometry;
mod render_budget;
mod render_retirement;
mod resource_estimate;
pub mod road_cars;
pub mod rolling_stock;
pub mod rolling_stock_anim;
pub mod route_bootstrap;
pub mod route_lighting;
pub mod save_history;
pub mod saved_game;
pub mod scene;
pub mod scenery_audit;
mod scenery_lod;
pub mod service_content;
pub mod shapes;
pub mod signal_animation;
pub mod signal_lamps;
pub mod signal_subobj;
pub mod signals;
pub mod sky;
pub mod storm;
mod streaming_forecast;
pub mod superelevation;
pub mod surface_weather;
pub mod tdb_track;
pub mod teleport;
pub mod terrain;
pub mod terrain_assets;
pub(crate) mod terrain_io;
pub mod terrain_material;
pub(crate) mod terrain_prepare;
pub(crate) mod terrain_sampler;
pub(crate) mod terrain_spawn;
pub mod tile_bundle;
pub mod tr_item_audit;
pub mod tr_item_index;
pub mod track;
pub mod track_audit;
pub mod track_position;
pub mod traffic;
pub mod train;
mod train_availability;
pub mod train_diagnostics;
mod train_effects;
mod train_effects_gpu;
pub mod train_lighting;
pub mod train_motion;
pub mod transfer;
pub mod view_window;
pub mod water;
pub mod weather_execution;
pub mod weather_journey;
pub mod weather_journey_telemetry;
pub mod weather_particles;
mod weather_particles_gpu;
pub mod weather_state;
mod wet_surfaces;
pub mod windshield;
pub mod world;
pub mod world_instancing;
mod world_lod_fade;
pub mod world_operations;
pub mod world_tile_index;
mod yard_scene;

#[cfg(test)]
mod app_floating;
#[cfg(test)]
mod app_gameplay;
#[cfg(test)]
mod app_live;
#[cfg(test)]
mod app_smoke;
#[cfg(test)]
mod app_spawn;
#[cfg(test)]
mod test_harness;
pub mod visual_diff_core;
#[cfg(test)]
mod visual_regression;

use bevy::prelude::*;

pub use hud::HudTitle;
pub use launch::{
    RunCorridorPath, VIEWING_DISTANCE_M, ViewerLaunchOpts, ViewerSceneryMode, view_radius_m,
};
pub use live::LiveDrive;
pub use log::init as init_viewer_log;
pub use log::log_step;
pub use rolling_stock::TrainConsistScene;
pub use route_bootstrap::{
    ViewerAppState, ViewerBootClock, log_time_to_first_presented_frame, viewer_playing,
};
pub use shapes::RouteAssets;
pub use terrain::{TerrainElevation, TerrainScene};
pub use track::{TrackRenderMode, TrackScene};
pub use train::ReplayState;
pub use world::WorldScene;

/// Plugin that wires up the camera, scene and update systems for the
/// experimental 3D viewer. Add it on top of [`DefaultPlugins`].
///
/// Scenery startup runs on [`OnEnter(ViewerAppState::Playing)`] (#55). Insert route
/// resources then enter `Playing`, or start directly in `Playing` (tests).
pub struct ViewerPlugin;

fn install_ui_font(mut fonts: ResMut<Assets<Font>>) {
    // The bundled font includes accented Latin glyphs and is available even
    // before asynchronous assets finish loading, including the loading overlay.
    fonts
        .insert(
            bevy::asset::AssetId::default(),
            Font::from_bytes(include_bytes!("../assets/fonts/DejaVuSansMono.ttf").to_vec()),
        )
        .expect("default font asset");
}

impl Plugin for ViewerPlugin {
    fn finish(&self, app: &mut App) {
        scene_cleanup::remember_renderer_mesh(app);
    }

    fn build(&self, app: &mut App) {
        scene_cleanup::install(app);
        render_retirement::install(app);
        #[cfg(feature = "dev-inspector")]
        if app.get_sub_app(bevy::render::RenderApp).is_some() {
            dev_inspector::install(app);
        }
        #[cfg(any(feature = "dev-tools", feature = "experimental-framepace"))]
        if app.get_sub_app(bevy::render::RenderApp).is_some() {
            dev_metrics::install(app);
            #[cfg(feature = "dev-tools")]
            soak::install(app);
        }
        // Bevy's native limiter shares the budget between images and meshes.
        // A large scenery stream must not submit its entire upload in one frame.
        app.insert_resource(bevy::render::render_asset::RenderAssetBytesPerFrame::new(
            8 * 1024 * 1024,
        ));
        app.add_systems(
            Update,
            world_lod_fade::tick
                .after(world::update_world_scenery_lod)
                .run_if(in_state(ViewerAppState::Playing)),
        );
        app.add_systems(PreStartup, install_ui_font);
        if std::env::var_os("OPENRAILSRS_SHADER_DIAGNOSTICS").is_some() {
            app.add_systems(Update, performance::log_shader_dependencies);
        }
        app.add_plugins(driving_hud::DrivingHudPlugin);
        app.add_plugins(multiplayer::MultiplayerPlugin);
        app.add_plugins(player_ui::PlayerUiPlugin);
        app.add_systems(
            Update,
            yard_scene::update
                .after(live::sync_live_render_clock)
                .after(floating_origin::apply_floating_origin)
                .run_if(live::live_mode_active)
                .run_if(in_state(ViewerAppState::Playing)),
        );
        #[cfg(feature = "dev-tools")]
        app.init_resource::<equipment_capture::EquipmentCapture>()
            .add_systems(
                Update,
                equipment_capture::apply
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        #[cfg(feature = "dev-tools")]
        app.add_systems(
            Update,
            issue_report::regression_capture.run_if(in_state(ViewerAppState::Playing)),
        );
        app.init_resource::<destination_boards::Boards>()
            .add_systems(
                Update,
                destination_boards::update.run_if(in_state(ViewerAppState::Playing)),
            );
        app.add_systems(
            Update,
            issue_report::capture.run_if(in_state(ViewerAppState::Playing)),
        );
        app.add_systems(
            Update,
            contact_shadows::update.run_if(in_state(ViewerAppState::Playing)),
        );
        app.add_plugins(windshield::WindshieldPlugin);
        app.init_resource::<environment::LiveEnvironment>()
            .init_resource::<weather_state::WeatherState>()
            .init_resource::<weather_journey_telemetry::WeatherJourneyTelemetry>()
            .init_resource::<storm::StormState>()
            .add_systems(
                Update,
                environment::update_badge
                    .after(environment::update)
                    .after(weather_state::update)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                environment::init.after(route_lighting::init_route_sun),
            )
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                (
                    weather_state::reset,
                    storm::reset,
                    weather_journey_telemetry::reset,
                ),
            )
            .add_systems(
                Update,
                environment::update
                    .run_if(multiplayer::local_simulation)
                    .after(player_ui::EnvironmentControls)
                    .before(player_ui::apply_weather)
                    .before(route_lighting::update_route_sun)
                    .before(wet_surfaces::update)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                weather_state::update
                    .run_if(multiplayer::local_simulation)
                    .after(environment::update)
                    .before(live::live_driver_input)
                    .before(player_ui::apply_weather)
                    .before(storm::update)
                    .before(wet_surfaces::update)
                    .before(sky::sync_route_atmosphere)
                    .before(route_lighting::update_route_sun)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                weather_journey_telemetry::update
                    .after(weather_state::update)
                    .after(live::live_driver_input)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                storm::update
                    .after(environment::update)
                    .after(live::live_driver_input)
                    .before(camera::update_driver_camera_fov)
                    .before(sky::sync_route_atmosphere)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.init_resource::<wet_surfaces::WetSurfaces>();
        app.init_resource::<train_motion::TrainMotion>()
            .add_systems(
                Update,
                train_motion::restore_running_gear
                    .before(rolling_stock_anim::update_rolling_stock_part_anim)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                train_motion::update
                    .after(rolling_stock_anim::update_rolling_stock_part_anim)
                    .before(camera::follow_train_camera)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.add_systems(
            Update,
            cab_view::update_desk_motion
                .after(train_motion::update)
                .run_if(live::live_mode_active)
                .run_if(in_state(ViewerAppState::Playing)),
        );
        app.init_resource::<electric_contact::ElectricContacts>()
            .add_systems(
                Update,
                electric_contact::prepare_geometry
                    .before(rolling_stock_anim::update_rolling_stock_part_anim)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                electric_contact::spawn_flashes
                    .after(live::spawn_live_train)
                    .after(traffic::spawn_traffic)
                    .run_if(live::live_mode_active),
            )
            .add_systems(
                PostUpdate,
                electric_contact::update_contacts
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        enhanced_scenery::install(app);
        mirrors::install(app);
        platform_people::install(app);
        horizon::install(app);
        crossing_visual::install(app);
        app.init_resource::<ground_fog::FogDiagnostics>()
            .add_systems(Startup, ground_fog::prepare_shader_fix)
            .add_systems(Update, ground_fog::apply_shader_fix);
        app.init_resource::<gpu_memory::GraphicsMemory>()
            .init_resource::<gpu_memory::ResidencyPolicy>()
            .add_systems(
                Update,
                gpu_memory::update_residency.before(render_budget::update),
            )
            .init_resource::<train_connections::ConnectionDiagnostics>()
            .init_resource::<train_connections::JacobsJoints>()
            .add_systems(
                PostUpdate,
                train_connections::update
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(in_state(ViewerAppState::Playing))
                    .run_if(live::live_mode_active),
            )
            .init_resource::<weather_execution::RendererSelection>()
            .init_resource::<weather_particles::WeatherParticles>()
            .add_systems(Update, weather_execution::verify_renderer)
            .add_plugins(bevy::pbr::MaterialPlugin::<
                weather_particles::ParticleMaterial,
            >::default())
            .add_systems(
                PostUpdate,
                weather_particles::update
                    .after(bevy::transform::TransformSystems::Propagate)
                    .after(bevy_hanabi::EffectSystems::TickSpawners)
                    .before(bevy_hanabi::EffectSystems::CompileEffects)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.add_plugins(bevy::pbr::MaterialPlugin::<surface_weather::SnowMaterial>::default())
            .add_systems(
                PostUpdate,
                openrailsrs_bevy_scenery::progressive_mips::refresh_material_bindings::<
                    surface_weather::SnowMaterial,
                >
                    .after(openrailsrs_bevy_scenery::progressive_mips::MipRefinement),
            )
            .init_resource::<snow_tracks::SnowTracks>()
            .add_systems(
                Update,
                transparency::update.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(OnExit(ViewerAppState::Playing), snow_tracks::reset)
            .add_systems(
                PostUpdate,
                snow_tracks::update
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(in_state(ViewerAppState::Playing))
                    .run_if(live::live_mode_active),
            )
            .init_resource::<surface_weather::SnowMaterials>()
            .add_systems(
                Update,
                surface_weather::mark_world_roofs
                    .before(surface_weather::sync)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                surface_weather::sync
                    .after(wet_surfaces::update)
                    .after(world::update_world_scenery_lod)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.add_systems(
            Update,
            wet_surfaces::update
                .run_if(live::live_mode_active)
                .run_if(in_state(ViewerAppState::Playing)),
        );
        app.add_systems(
            OnEnter(ViewerAppState::Playing),
            train_effects::spawn
                .after(live::spawn_live_train)
                .after(traffic::spawn_traffic)
                .run_if(live::live_mode_active),
        );
        app.add_plugins(train_effects_gpu::TrainParticlesPlugin);
        app.add_systems(
            OnEnter(ViewerAppState::Playing),
            capture::apply_light_override
                .after(live::spawn_live_train)
                .run_if(live::live_mode_active),
        );
        app.init_resource::<camera_collision::CameraCollision>()
            .init_resource::<streaming_forecast::StreamingForecast>()
            .add_systems(
                Update,
                streaming_forecast::update
                    .after(view_window::sync_view_window_from_train)
                    .before(world::world_tile_stream_system)
                    .before(terrain::terrain_tile_stream_system)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .insert_resource(bevy::render::render_asset::RenderAssetBytesPerFrame::new(
                8 * 1024 * 1024,
            ))
            .init_resource::<render_budget::RenderBudget>()
            .add_systems(
                Update,
                render_budget::update.after(adaptive_graphics::update),
            )
            .add_systems(Update, render_budget::shadows.after(render_budget::update))
            .init_resource::<effect_obstacles::EffectObstacles>()
            .add_systems(
                PostUpdate,
                effect_obstacles::update
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(train_effects::update)
                    .before(weather_particles::update)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.add_systems(
            PostUpdate,
            train_effects::update
                .after(bevy::transform::TransformSystems::Propagate)
                .after(bevy_hanabi::EffectSystems::TickSpawners)
                .before(bevy_hanabi::EffectSystems::CompileEffects)
                .run_if(live::live_mode_active)
                .run_if(in_state(ViewerAppState::Playing)),
        );
        app.add_plugins(bevy::pbr::MaterialPlugin::<water::WaterMaterial>::default());
        app.add_plugins(bevy::pbr::MaterialPlugin::<sky::RailwaySkyMaterial>::default());
        app.add_plugins(bevy::pbr::MaterialPlugin::<moon::MoonMaterial>::default())
            .init_resource::<moon::MoonState>()
            .add_systems(
                Update,
                moon::update
                    .after(route_lighting::update_route_sun)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.add_systems(
            OnEnter(ViewerAppState::Playing),
            physical_track::prepare
                .before(live::spawn_live_train)
                .run_if(live::live_mode_active),
        );
        app.init_resource::<station_lighting::StationLighting>()
            .add_systems(
                PostUpdate,
                station_lighting::update
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                passenger_walk::update
                    .before(camera::follow_train_camera)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
        app.init_resource::<native_audio::NativeAudio>();
        app.add_systems(
            OnEnter(ViewerAppState::Playing),
            native_audio::start_native_audio.after(live::spawn_live_train),
        );
        app.add_systems(
            OnExit(ViewerAppState::Playing),
            native_audio::stop_native_audio,
        );
        app.add_systems(
            PostUpdate,
            native_audio::update_native_audio
                .after(bevy::transform::TransformSystems::Propagate)
                .run_if(in_state(ViewerAppState::Playing)),
        );
        app.init_resource::<cab_mouse::CabMouseState>();
        app.add_systems(
            OnEnter(ViewerAppState::Playing),
            cab_mouse::spawn_cab_mouse_label,
        );
        app.add_systems(
            Update,
            (
                cab_mouse::cab_mouse_controls
                    .run_if(multiplayer::standalone_controls)
                    .before(camera::orbit_camera_system)
                    .before(camera::fly_camera_system)
                    .run_if(live::live_mode_active),
                cab_mouse::update_cab_mouse_label,
            )
                .chain()
                .run_if(in_state(ViewerAppState::Playing)),
        );
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        use bevy::state::condition::in_state;
        use openrailsrs_bevy_scenery::ScenerySpawnSet;

        app.add_plugins(openrailsrs_bevy_scenery::OrSceneryPlugins)
            .add_plugins(world_instancing::WorldInstancingPlugin)
            .init_state::<ViewerAppState>()
            .insert_resource(ClearColor(sky::sky_clear_color()))
            .init_resource::<camera::CameraMode>()
            .init_resource::<camera::CameraFollowMode>()
            .init_resource::<camera::Prefer3dCab>()
            .init_resource::<camera::CameraFollowTarget>()
            .init_resource::<camera::OrbitDistanceLimit>()
            .init_resource::<camera::LiveDriverCab>()
            .insert_resource(camera::driver_look_with_env_overrides(
                camera::DriverLookOffset::default(),
            ))
            .init_resource::<camera::PassengerCamState>()
            .init_resource::<camera::PassengerSeatCatalog>()
            .init_resource::<precipitation::PrecipitationState>()
            .init_resource::<traffic::TrainRenderCache>()
            .init_resource::<performance::JourneyPerformance>()
            .init_resource::<world_operations::RefillTargets>()
            .init_resource::<sky::FogState>()
            .init_resource::<overhead_wire::RouteWireConfig>()
            .init_resource::<teleport::TeleportDialog>()
            .init_resource::<cab_panel::CabPanelVisible>()
            .init_resource::<cab_view::CabInteriorState>()
            .init_resource::<cab_cvf::CabCvfState>()
            .init_resource::<cab_cvf_overlay::CabCvfOverlayState>()
            .init_resource::<etcs::EtcsUiState>()
            .init_resource::<cab_render::CabRenderDiagnostic>()
            .init_resource::<cab_render::CabRenderDiagLatch>()
            .init_resource::<live::DriverCamState>()
            .init_resource::<hud::HudFps>()
            .init_resource::<hud::ProfileLog>()
            .init_resource::<gameplay::GameplayToast>()
            .init_resource::<overspeed_flash::OverspeedFlash>()
            .init_resource::<floating_origin::FloatingOrigin>()
            .init_resource::<world::WorldSceneryStreamState>()
            .init_resource::<world::WorldShapeLodCache>()
            .init_resource::<scenery_lod::Silhouettes>()
            .init_resource::<world::WorldLodCameraState>()
            .init_resource::<track_position::TrackPositionResolverCache>()
            .init_resource::<world_tile_index::WorldTileEntityIndex>()
            .init_resource::<world_tile_index::WorldShapeLiveRefs>()
            .init_resource::<tile_bundle::TileBundleHandles>()
            .init_resource::<launch::ViewerSceneryMode>()
            .init_resource::<launch::RunCorridorPath>()
            .init_resource::<view_window::ViewWindow>()
            .init_resource::<tdb_track::TdbTrackStream>()
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                (
                    track_position::populate_track_position_resolver_cache,
                    scene::spawn_ground_and_lights,
                    sky::spawn_sky_dome.run_if(launch::sky_dome_active),
                    night_sky::spawn_stars.run_if(launch::sky_dome_active),
                    moon::spawn.run_if(launch::sky_dome_active),
                    ground_fog::spawn_ground_fog.run_if(launch::sky_dome_active),
                    train_lighting::spawn_train_lights.run_if(live::live_mode_active),
                    terrain::init_terrain_spawn_progress.run_if(launch::full_scenery_active),
                    track::spawn_track_meshes,
                    tdb_track::spawn_tdb_graph_track.run_if(tdb_track::tdb_startup_spawn_active),
                    world::init_world_spawn_progress.in_set(ScenerySpawnSet::Catalog),
                    world::init_scenery_stream_state.in_set(ScenerySpawnSet::Ready),
                )
                    .chain(),
            )
            .add_systems(
                Update,
                terrain::progressive_terrain_spawn_system
                    // Deferred entities must use the origin selected this frame.
                    .after(floating_origin::apply_floating_origin)
                    .run_if(in_state(ViewerAppState::Playing))
                    .run_if(launch::full_scenery_active)
                    .in_set(ScenerySpawnSet::Terrain),
            )
            .add_systems(
                Update,
                track::tile_lab_frame_camera_once.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                (
                    signal_animation::update_signal_semaphores
                        .after(live::live_driver_input)
                        .before(openrailsrs_bevy_scenery::shapes::update_world_shape_anim),
                    world_operations::update_operational_animations
                        .before(openrailsrs_bevy_scenery::shapes::update_world_shape_anim),
                    openrailsrs_bevy_scenery::shapes::update_world_shape_anim,
                    train_presentation::remap_portions,
                    rolling_stock_anim::update_consist_car_track_poses
                        .after(live::update_live_train_marker)
                        .after(traffic::update_traffic_poses)
                        .after(train::update_train_markers),
                    rolling_stock_anim::update_rolling_stock_part_anim
                        .after(rolling_stock_anim::update_consist_car_track_poses),
                    train_connections::shared_bogies
                        .after(rolling_stock_anim::update_rolling_stock_part_anim),
                )
                    .chain()
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                PostUpdate,
                world_operations::update_pickup_targets
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                (
                    view_window::sync_view_window_from_train,
                    tdb_track::tdb_track_stream_system.run_if(tdb_track::tdb_stream_active),
                )
                    .chain()
                    .after(live::update_live_train_marker)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                world::progressive_world_spawn_system
                    .after(view_window::sync_view_window_from_train)
                    .run_if(in_state(ViewerAppState::Playing))
                    .in_set(ScenerySpawnSet::Objects),
            )
            .add_systems(
                Update,
                (
                    world::update_world_scenery_lod,
                    world_instancing::update_world_instanced_lod,
                    world_instancing::update_world_lod_fades
                        .after(world_instancing::update_world_instanced_lod),
                )
                    .after(world::progressive_world_spawn_system)
                    .run_if(in_state(ViewerAppState::Playing))
                    .in_set(ScenerySpawnSet::Ready),
            )
            .add_systems(
                Update,
                (
                    world_tile_index::index_world_tile_bound_added,
                    world_tile_index::index_world_tile_bound_removed,
                    world_tile_index::track_world_shape_live_refs_added,
                    world_tile_index::track_world_shape_live_refs_removed,
                )
                    .run_if(in_state(ViewerAppState::Playing))
                    .in_set(ScenerySpawnSet::Ready),
            )
            .add_systems(
                Update,
                (
                    world::world_tile_stream_system,
                    world::world_tile_bundle_materialize_system,
                    world::world_tile_unload_system.run_if(live::live_mode_active),
                    tr_item_index::sync_tr_item_world_index,
                    world::world_stream_scenery_system,
                )
                    .chain()
                    .after(world_tile_index::index_world_tile_bound_added)
                    .after(world_tile_index::track_world_shape_live_refs_added)
                    .after(view_window::sync_view_window_from_train)
                    .run_if(in_state(ViewerAppState::Playing))
                    .in_set(ScenerySpawnSet::Ready),
            )
            .add_systems(
                Update,
                (
                    terrain::terrain_tile_stream_system,
                    terrain::terrain_tile_bundle_materialize_system,
                    terrain::terrain_tile_spawn_stream_system,
                    terrain::terrain_tile_unload_system,
                )
                    .chain()
                    .after(view_window::sync_view_window_from_train)
                    .run_if(live::live_mode_active)
                    .run_if(launch::full_scenery_active)
                    .run_if(in_state(ViewerAppState::Playing))
                    .in_set(ScenerySpawnSet::Terrain),
            )
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                (
                    signals::spawn_signal_markers.run_if(live::live_mode_inactive),
                    camera::spawn_camera,
                    hud::spawn_hud,
                    cab_panel::spawn_cab_panel,
                    teleport::spawn_teleport_ui,
                    track::frame_orbit_camera_on_track.run_if(live::live_mode_inactive),
                    train::spawn_train_markers.run_if(live::live_mode_inactive),
                    live::spawn_live_train.run_if(live::live_mode_active),
                    traffic::spawn_traffic
                        .after(live::spawn_live_train)
                        .run_if(live::live_mode_active),
                    floating_origin::track_dev_recenter_at_subject.run_if(launch::track_dev_active),
                    live::enable_live_defaults.run_if(live::live_mode_active),
                    route_lighting::init_route_sun.run_if(live::live_mode_active),
                    gameplay::spawn_gameplay_ui,
                    gameplay::spawn_gameplay_markers.run_if(live::live_mode_active),
                )
                    .chain()
                    .after(world::init_scenery_stream_state),
            )
            .add_systems(
                Update,
                (
                    performance::measure_journey,
                    traffic::update_traffic_poses
                        .after(live::sync_live_render_clock)
                        .after(floating_origin::apply_floating_origin)
                        .run_if(live::live_mode_active),
                )
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                floating_origin::apply_floating_origin
                    .before(live::update_live_train_marker)
                    .before(train::update_train_markers)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                (
                    teleport::toggle_teleport_dialog.run_if(player_ui::world_input_available),
                    teleport::teleport_input_system,
                    teleport::teleport_button_system,
                    teleport::sync_teleport_ui,
                    weather_particles::toggle
                        .run_if(player_ui::world_input_available)
                        .run_if(teleport::teleport_closed),
                    camera::toggle_mode_system
                        .run_if(player_ui::world_input_available)
                        .run_if(teleport::teleport_closed),
                    camera::cycle_follow_mode
                        .run_if(player_ui::world_input_available)
                        .run_if(teleport::teleport_closed),
                    camera::update_primary_window_cursor,
                    train::replay_controls
                        .run_if(teleport::teleport_closed)
                        .run_if(live::live_mode_inactive),
                    live::live_driver_input
                        .run_if(multiplayer::standalone_controls)
                        .run_if(player_ui::world_input_available)
                        .run_if(teleport::teleport_closed)
                        .run_if(live::live_mode_active),
                    train::advance_replay_time.run_if(live::live_mode_inactive),
                    live::live_audio_frame.run_if(live::live_mode_active),
                    signals::update_live_signal_markers.run_if(live::live_mode_active),
                    train::update_train_markers.run_if(live::live_mode_inactive),
                    live::update_live_train_marker
                        .after(live::sync_live_render_clock)
                        .run_if(live::live_mode_active),
                    water::update_water_patches,
                    hud::tick_hud_fps,
                    hud::update_hud.after(hud::tick_hud_fps),
                )
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                live::sync_live_render_clock
                    .after(live::live_driver_input)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                route_lighting::update_route_sun
                    .after(live::live_driver_input)
                    .before(camera::update_driver_camera_fov)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                road_cars::update_road_cars.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                signal_lamps::update_signal_lamps.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                sky::toggle_distance_fog
                    .run_if(player_ui::world_input_available)
                    .run_if(teleport::teleport_closed)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                sky::sync_route_atmosphere
                    .after(route_lighting::update_route_sun)
                    .after(player_ui::apply_settings)
                    .after(sky::toggle_distance_fog)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                night_sky::update_stars
                    .after(route_lighting::update_route_sun)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                ground_fog::update_ground_fog
                    .after(player_ui::apply_settings)
                    .after(sky::toggle_distance_fog)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                train_lighting::update_cab_lighting
                    .after(cab_view::sync_cab_interior)
                    .after(route_lighting::update_route_sun)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                PostUpdate,
                train_lighting::update_train_lights
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                cab_selection::sync
                    .before(cab_view::sync_cab_interior)
                    .before(camera::follow_train_camera)
                    .after(live::live_driver_input)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                (
                    gameplay::update_gameplay_markers.run_if(live::live_mode_active),
                    gameplay::update_gameplay_toast.run_if(live::live_mode_active),
                    gameplay::update_arrival_overlay.run_if(live::live_mode_active),
                    gameplay::update_driver_vignette,
                    live::update_driver_train_visibility.run_if(live::live_mode_active),
                    train::update_replay_train_visibility.run_if(live::live_mode_inactive),
                    cab_render::tag_train_exterior_render_layers.run_if(live::live_mode_active),
                    cab_render::sync_camera_render_layers,
                    cab_view::sync_cab_interior,
                    cab_cvf_overlay::sync_cab_cvf_overlay.after(cab_view::sync_cab_interior),
                    cab_render::tag_cab_interior_render_layers.after(cab_view::sync_cab_interior),
                    cab_cvf::update_cab_cvf_controls.after(cab_view::sync_cab_interior),
                    cab_native_instruments::update_cab_native_instruments
                        .after(cab_view::sync_cab_interior),
                    cab_screen::update_cab_screens.after(cab_view::sync_cab_interior),
                    cab_cvf_overlay::update_cab_cvf_overlay
                        .after(cab_cvf_overlay::sync_cab_cvf_overlay),
                    cab_cvf_overlay::handle_cab2d_mouse_controls
                        .run_if(player_ui::world_input_available)
                        .after(cab_cvf_overlay::update_cab_cvf_overlay)
                        .run_if(live::live_mode_active),
                    cab_profile::remember_view.after(camera::follow_train_camera),
                    camera::update_driver_camera_fov,
                    overspeed_flash::tick_overspeed_flash.run_if(live::live_mode_active),
                    overspeed_flash::apply_overspeed_flash.run_if(live::live_mode_active),
                )
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                PostUpdate,
                cab_render::update_cab_render_diagnostic
                    .after(bevy::transform::TransformSystems::Propagate)
                    .after(bevy::camera::visibility::VisibilitySystems::CheckVisibility)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            // Separate tuple: Bevy ~20-system limit on one `.add_systems` group.
            .add_systems(
                Update,
                cab_screen::handle_cab_dmi_mouse
                    .run_if(player_ui::world_input_available)
                    .after(cab_view::sync_cab_interior)
                    .before(cab_screen::update_cab_screens)
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                etcs::input::forward_tcs_inputs.after(cab_screen::handle_cab_dmi_mouse),
            )
            .add_systems(
                PostUpdate,
                visual_fault::inject
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            )
            .add_systems(
                Update,
                gameplay::update_stop_billboards
                    .run_if(live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(Startup, capture::init_capture)
            .add_systems(
                Update,
                capture::capture_system
                    .after(storm::update)
                    .after(weather_journey_telemetry::update)
                    .after(camera::constrain_exterior_camera_to_terrain)
                    .after(camera::update_driver_camera_fov)
                    .after(route_lighting::update_route_sun)
                    .run_if(capture::capture_state_allowed),
            )
            .add_systems(
                FixedUpdate,
                live::advance_live_sim
                    .run_if(multiplayer::local_simulation)
                    .run_if(live::live_mode_active)
                    .run_if(world::initial_scenery_ready)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                hud::log_profile.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                (
                    cab_panel::toggle_cab_panel
                        .run_if(player_ui::world_input_available)
                        .run_if(teleport::teleport_closed)
                        .run_if(live::live_mode_active),
                    cab_panel::update_cab_panel,
                    (camera::orbit_camera_system)
                        .run_if(camera::in_orbit_mode)
                        .run_if(teleport::teleport_closed),
                    camera::follow_train_camera
                        .run_if(camera::follow_train_camera_active)
                        .run_if(teleport::teleport_closed)
                        .after(train::update_train_markers)
                        .after(live::update_live_train_marker)
                        .after(rolling_stock_anim::update_consist_car_track_poses),
                    camera::fly_camera_system
                        .run_if(camera::in_fly_mode)
                        .run_if(camera::fly_camera_allowed)
                        .run_if(teleport::teleport_closed),
                    camera::constrain_exterior_camera_to_terrain
                        .after(camera::orbit_camera_system)
                        .after(camera::follow_train_camera)
                        .after(camera::fly_camera_system)
                        .after(floating_origin::apply_floating_origin)
                        .before(view_window::sync_view_window_from_train)
                        .run_if(live::live_mode_active),
                    camera_collision::update
                        .after(camera::constrain_exterior_camera_to_terrain)
                        .after(floating_origin::apply_floating_origin)
                        .before(view_window::sync_view_window_from_train)
                        .run_if(live::live_mode_active),
                )
                    .run_if(in_state(ViewerAppState::Playing)),
            );
    }
}

mod shared_geometry;

mod adaptive_graphics;

mod gamepad_controls;

mod train_presentation;

mod building_windows;

mod formation_builder;

mod service_builder;

mod clearance;

mod campaign_play;

mod weather_advection;

mod passenger_walk;
mod station_lighting;

mod physical_track;
