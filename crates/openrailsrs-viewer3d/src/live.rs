//! Live simulation bridge: `openrailsrs-sim` stepped each frame, train pose in 3D.

use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use openrailsrs_audio::{AudioCmd, AudioEngine};
use openrailsrs_scenarios::sound_regions::RegionTransition;
use openrailsrs_scenarios::{ScenarioFile, apply_scenario_runtime_overlay_dir};
use openrailsrs_sim::LiveDriveSession;

use crate::cab_view::{CabLeadVehicle, CabTrainParent, orts_3d_cab_for_consist_vehicle};
use crate::camera::{
    CHASE_PITCH, CameraFollowMode, LIVE_CHASE_DISTANCE, LiveDriverCab, OrbitDistanceLimit,
    OrbitState, PassengerSeatCatalog, PassengerViewpointAuthored,
    camera_transform_from_orbit_state, chase_yaw_from_train, clamp_distance_to_limit,
    msts_direction_to_look_offset, orbit_user_zoom_max, yaw_from_transform,
};
use crate::floating_origin::{FloatingOrigin, view_position};
use crate::launch::{LIVE_TRAIN_LOD_DISTANCE_M, ViewerSceneryMode, track_dev_render_enabled};
use crate::rolling_stock::TrainConsistScene;
use crate::shapes::{
    RouteAssets, load_shape_from_path, load_shape_render_asset_and_file_from_path,
    vehicle_cab_frame_and_exterior_scale, vehicle_shape_local_transform,
    vehicle_texture_search_dirs,
};
use crate::terrain::TerrainElevation;
use crate::track::TrackScene;
use crate::track_position::{TrackPositionResolver, vehicle_pose_on_graph_edge};
use crate::train::{TRAIN_COLORS, vehicle_local_transform};
use crate::train_diagnostics::{log_consist_diagnostic, log_vehicle_transform_if_enabled};
use crate::world::visible_radius_m;
use crate::{log_step, viewer_log};

/// When present, the viewer runs the physics sim in real time instead of CSV replay.
#[derive(Resource)]
pub struct LiveDrive {
    pub session: LiveDriveSession,
    pub traffic: openrailsrs_sim::LiveTraffic,
    pub audio: Option<AudioEngine>,
    pub paused: bool,
    /// Wall-clock start and visual season from the scenario, independent of elapsed physics time.
    pub start_clock_s: f64,
    pub season: String,
    render_frame_remainder_s: f64,
    scenario_dir: PathBuf,
    scenario_path: PathBuf,
    dispatch_network: Option<openrailsrs_track::TrackGraph>,
}

/// Initial close-chase framing derived from the player consist.
///
/// The focus sits just beyond the leading vehicle, so the eye remains above the
/// first two cars instead of moving outside a covered station to frame the whole
/// consist.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct LiveTrainCameraFrame {
    /// Train-local `X` offset from the head origin to the chase look-at point.
    pub focus_offset_m: f32,
    /// Close chase distance above the leading vehicles.
    pub chase_distance_m: f32,
}

impl Default for LiveTrainCameraFrame {
    fn default() -> Self {
        Self {
            focus_offset_m: 0.0,
            chase_distance_m: LIVE_CHASE_DISTANCE,
        }
    }
}

impl LiveTrainCameraFrame {
    pub fn from_vehicles(vehicles: &[crate::rolling_stock::ConsistVehicleVisual]) -> Self {
        let Some(first) = vehicles.first() else {
            return Self::default();
        };
        Self {
            // The authored origin is at the vehicle centre. Look slightly past
            // its nose so the body remains in the lower chase-camera foreground.
            focus_offset_m: first.offset_m + first.length_m.max(0.0) * 0.5 + 2.0,
            chase_distance_m: LIVE_CHASE_DISTANCE,
        }
    }

    pub fn focus_from_train(self, train: &Transform) -> Vec3 {
        train.translation + train.rotation * Vec3::X * self.focus_offset_m
    }
}

impl LiveDrive {
    pub fn compatible_control(&self, index: usize) -> Result<(), String> {
        if !self.traffic.couplings.is_empty() {
            return Err(
                "Finalizá la maniobra antes de transferir el mando de una formación unida".into(),
            );
        }
        let original =
            openrailsrs_scenarios::load_scenario(&self.scenario_path).map_err(|e| e.to_string())?;
        let entry = original
            .extra_trains
            .get(index)
            .ok_or("Servicio desconocido")?;
        let root = self
            .scenario_path
            .parent()
            .unwrap_or(std::path::Path::new("."));
        let own = root
            .join(&original.train.consist)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let other = root
            .join(&entry.consist)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if own != other
            || self.session.formation.cars.len()
                != self
                    .traffic
                    .services
                    .get(index)
                    .ok_or("Servicio desconocido")?
                    .session
                    .formation
                    .cars
                    .len()
        {
            return Err("El cambio de conductor requiere la misma formación instalada; otros modelos necesitan reconstruir sus cabinas y recursos".into());
        }
        Ok(())
    }
    pub fn take_control(&mut self, index: usize) -> Result<(), String> {
        self.compatible_control(index)?;
        self.traffic.take_control(&mut self.session, index)
    }
    pub fn from_scenario_path(path: &std::path::Path) -> Result<Self, String> {
        let scenario_dir = path
            .parent()
            .ok_or("scenario path has no parent directory")?;
        let mut scenario = openrailsrs_scenarios::load_scenario(path).map_err(|e| e.to_string())?;
        apply_scenario_runtime_overlay_dir(&mut scenario, scenario_dir)
            .map_err(|e| e.to_string())?;
        Self::from_scenario_with_paths(scenario_dir, path, &scenario)
    }

    pub fn from_scenario(
        scenario_dir: &std::path::Path,
        scenario: &ScenarioFile,
    ) -> Result<Self, String> {
        let scenario_path = scenario_dir.join("scenario.toml");
        Self::from_scenario_with_paths(scenario_dir, &scenario_path, scenario)
    }

    fn from_scenario_with_paths(
        scenario_dir: &std::path::Path,
        scenario_path: &std::path::Path,
        scenario: &ScenarioFile,
    ) -> Result<Self, String> {
        let mut session =
            LiveDriveSession::from_scenario(scenario_dir, scenario).map_err(|e| e.to_string())?;
        session.configure_tcs_from_env()?;
        // Optional time-compression for demos / headless capture (e.g. the ~29 km Chiltern run).
        if let Some(mul) = std::env::var("OPENRAILSRS_SPEED_MUL")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|m| *m >= 0.1 && *m <= 64.0)
        {
            session.speed_mul = mul;
            viewer_log!(
                "openrailsrs-viewer3d: live sim speed_mul = {mul:.1}x (OPENRAILSRS_SPEED_MUL)"
            );
        }
        // Native SMS/WAV playback is owned by the viewer's separate audio worker.
        let audio = None;
        let mut traffic = openrailsrs_sim::LiveTraffic::from_scenario(scenario_dir, scenario)?;
        traffic.initialize_pre_run_player(&mut session)?;
        Ok(Self {
            session,
            traffic,
            audio,
            paused: crate::capture::start_paused_for_actions(),
            start_clock_s: scenario
                .scenario
                .start_time_s
                .filter(|t| t.is_finite())
                .unwrap_or(12.0 * 3600.0),
            season: scenario
                .scenario
                .season
                .clone()
                .unwrap_or_else(|| "spring".into()),
            render_frame_remainder_s: 0.0,
            scenario_dir: scenario_dir.to_path_buf(),
            scenario_path: scenario_path.to_path_buf(),
            dispatch_network: None,
        })
    }

    /// Reset physics, gameplay and driver inputs to scenario start.
    pub fn reset(&mut self) -> Result<(), String> {
        let mut scenario =
            openrailsrs_scenarios::load_scenario(&self.scenario_path).map_err(|e| e.to_string())?;
        apply_scenario_runtime_overlay_dir(&mut scenario, &self.scenario_dir)
            .map_err(|e| e.to_string())?;
        self.session = LiveDriveSession::from_scenario(&self.scenario_dir, &scenario)
            .map_err(|e| e.to_string())?;
        self.traffic = openrailsrs_sim::LiveTraffic::from_scenario(&self.scenario_dir, &scenario)?;
        if let Some(network) = &self.dispatch_network {
            self.session.expand_dispatch_network(network, &scenario)?;
        }
        self.traffic.initialize_pre_run_player(&mut self.session)?;
        self.paused = crate::capture::start_paused_for_actions();
        self.start_clock_s = scenario
            .scenario
            .start_time_s
            .filter(|t| t.is_finite())
            .unwrap_or(12.0 * 3600.0);
        self.season = scenario
            .scenario
            .season
            .clone()
            .unwrap_or_else(|| "spring".into());
        self.render_frame_remainder_s = 0.0;
        Ok(())
    }

    pub fn visual_position_at_head_offset(&self, offset_m: f64) -> Option<(String, f64)> {
        self.visual_position_for_service(0, offset_m, 0.0)
    }

    pub fn session_for_track(&self, index: usize) -> Option<&LiveDriveSession> {
        if index == 0 {
            Some(&self.session)
        } else {
            self.traffic.services.get(index - 1).map(|s| &s.session)
        }
    }

    pub fn visual_position_for_service(
        &self,
        index: usize,
        offset: f64,
        car_offset: f64,
    ) -> Option<(String, f64)> {
        let session = self.session_for_track(index)?;
        session.presentation_position_for_car(offset, car_offset, self.render_frame_remainder_s)
    }

    pub fn visual_car_distance_for_service(&self, index: usize, offset: f64) -> f64 {
        self.session_for_track(index).map_or(0.0, |s| {
            s.presentation_chainage_for_car(0.0, offset, self.render_frame_remainder_s)
                - s.start_chainage_m
        })
    }

    pub fn visual_steam_motion(
        &self,
        track: usize,
        car: usize,
    ) -> Option<openrailsrs_sim::steam::SteamMotion> {
        self.session_for_track(track)?
            .steam_motion(car, self.render_frame_remainder_s)
    }

    pub fn visual_wheel_slip_distance_for_service(
        &self,
        track: usize,
        car: usize,
        steam_driver: bool,
    ) -> f64 {
        self.session_for_track(track).map_or(0., |s| {
            let steam = s
                .physics
                .rail_adhesion
                .as_ref()
                .and_then(|c| c.vehicles.get(car))
                .is_some_and(|c| c.steam);
            if steam && !steam_driver {
                0.
            } else {
                s.render_wheel_slip_distance_m(car, self.render_frame_remainder_s)
            }
        })
    }

    pub fn expand_dispatch_network(
        &mut self,
        network: openrailsrs_track::TrackGraph,
        scenario: &ScenarioFile,
    ) -> Result<(), String> {
        self.session.expand_dispatch_network(&network, scenario)?;
        self.dispatch_network = Some(network);
        Ok(())
    }

    pub fn visual_position_for_car(&self, offset: f64, car_offset: f64) -> Option<(String, f64)> {
        self.session.presentation_position_for_car(
            offset,
            car_offset,
            self.render_frame_remainder_s,
        )
    }

    pub fn visual_car_distance_m(&self, car_offset: f64) -> f64 {
        self.session
            .presentation_chainage_for_car(0.0, car_offset, self.render_frame_remainder_s)
            - self.session.start_chainage_m
    }

    pub fn scenario_path(&self) -> &Path {
        &self.scenario_path
    }

    pub fn reset_presentation_clock(&mut self) {
        self.render_frame_remainder_s = 0.0;
    }

    pub fn clock_time_s(&self) -> f64 {
        self.start_clock_s + self.session.time_s()
    }

    pub fn visual_distance_m(&self) -> f64 {
        self.session
            .render_head_chainage_m(self.render_frame_remainder_s)
            - self.session.start_chainage_m
    }
}

fn apply_region_transition(audio: &AudioEngine, t: &RegionTransition) {
    match t {
        RegionTransition::Enter {
            id,
            kind,
            base_volume,
        } => {
            audio.send(AudioCmd::EnterRegion {
                id: id.clone(),
                kind: kind.clone(),
                base_volume: *base_volume,
            });
        }
        RegionTransition::Leave { id } => audio.send(AudioCmd::LeaveRegion { id: id.clone() }),
    }
}

pub fn live_mode_active(live: Option<Res<LiveDrive>>) -> bool {
    live.is_some()
}

pub fn live_mode_inactive(live: Option<Res<LiveDrive>>) -> bool {
    live.is_none()
}

/// All vehicles and attached cameras sample the same presentation clock.
pub fn sync_live_render_clock(time: Res<Time<Fixed>>, mut live: ResMut<LiveDrive>) {
    if !live.paused {
        live.render_frame_remainder_s = time.overstep().as_secs_f64();
    }
}

/// Frame the camera on the live train at route start (chase). `OPENRAILSRS_FOLLOW` overrides.
#[allow(clippy::type_complexity)]
pub fn enable_live_defaults(
    mut follow: ResMut<CameraFollowMode>,
    mut prefer_3d: ResMut<crate::camera::Prefer3dCab>,
    scene: Res<crate::track::TrackScene>,
    focus: Res<crate::world::RouteFocus>,
    mode: Res<ViewerSceneryMode>,
    mut live: ResMut<LiveDrive>,
    framing: Option<Res<LiveTrainCameraFrame>>,
    mut limit: ResMut<OrbitDistanceLimit>,
    train: Query<&Transform, (With<LiveTrainMarker>, Without<Camera3d>)>,
    mut cam: Query<
        (&mut Transform, &mut OrbitState),
        (
            (With<Camera3d>, Without<crate::mirrors::MirrorCamera>),
            Without<LiveTrainMarker>,
        ),
    >,
) {
    if std::env::var("OPENRAILSRS_CAPTURE_WIPER").is_ok_and(|v| v == "1") {
        live.session.wiper_active = true;
    }
    // Always start in chase so the first view is the consist at the scenario *start*
    // (Paddington for Chiltern), not free-orbit far from the train / destination marker.
    *follow = CameraFollowMode::ChaseCam;
    // Optional override for demos / capture / free look.
    if let Ok(mode) = std::env::var("OPENRAILSRS_FOLLOW") {
        match mode.trim().to_ascii_lowercase().as_str() {
            "chase" => *follow = CameraFollowMode::ChaseCam,
            "driver" | "cab3d" => {
                *follow = CameraFollowMode::DriverCam;
                prefer_3d.0 = true;
            }
            "cab" | "cab2d" | "2d" => {
                *follow = CameraFollowMode::Cab2d;
                prefer_3d.0 = false;
            }
            "orbit" | "orbitfollow" => *follow = CameraFollowMode::OrbitFollow,
            "off" => *follow = CameraFollowMode::Off,
            _ => {}
        }
    }
    limit.max = scene
        .bounds
        .orbit_distance()
        .max(visible_radius_m())
        .min(orbit_user_zoom_max());
    let Ok((mut transform, mut orbit)) = cam.single_mut() else {
        return;
    };
    let frame = framing.as_deref().copied().unwrap_or_default();
    let (focus_pt, yaw) = if let Ok(train_tf) = train.single() {
        (
            frame.focus_from_train(train_tf) + Vec3::Y * 2.0,
            yaw_from_transform(train_tf),
        )
    } else {
        (focus.to_render_surface(focus.center), 0.0)
    };
    orbit.focus = focus_pt;
    orbit.yaw = chase_yaw_from_train(yaw);
    orbit.pitch = if mode.is_run_corridor() {
        0.12
    } else {
        CHASE_PITCH
    };
    orbit.distance = clamp_distance_to_limit(frame.chase_distance_m, orbit_user_zoom_max());
    *orbit = crate::camera::orbit_state_with_env_overrides(*orbit);
    *transform =
        camera_transform_from_orbit_state(orbit.focus, orbit.yaw, orbit.pitch, orbit.distance);
    let edge = live.session.current_edge_id().unwrap_or("?");
    let dest = live.session.gameplay.destination_node.as_str();
    viewer_log!(
        "openrailsrs-viewer3d: live camera chase over lead at route START edge {}+{:.0}m (dest {}, odo={:.0}m) focus=+{:.0}m dist={:.0}m",
        edge,
        live.session.pos_on_edge_m(),
        dest,
        live.session.state.odometer_m,
        frame.focus_offset_m,
        orbit.distance,
    );
}

pub fn advance_live_sim(
    mut recording: Option<ResMut<crate::incident_recording::IncidentRecording>>,
    loading: Option<Res<crate::route_bootstrap::ViewerLoadingScreen>>,
    time: Res<Time<Fixed>>,
    mut live: ResMut<LiveDrive>,
    settings: Option<Res<crate::player_settings::PlayerSettings>>,
    content: Option<Res<crate::player_launch::ActivePlayerContent>>,
    atmosphere: Option<Res<crate::weather_state::WeatherState>>,
    mut ui: Option<ResMut<crate::player_ui::PlayerUiState>>,
) {
    let _profile = crate::performance::profile_system("live_drive");
    if live.paused || loading.is_some() {
        return;
    }
    if let Some(settings) = settings {
        live.session.gameplay.quick_station_practice = settings.quick_station_practice;
        live.session.traffic_brake_assistance = settings.traffic_brake_assistance;
        live.session.gameplay.missed_stop_policy = if settings.strict_service {
            openrailsrs_sim::service::MissedStopPolicy::Fail
        } else {
            openrailsrs_sim::service::MissedStopPolicy::Continue
        };
    }
    if let Some(content) = content {
        use crate::player_launch::PlayerWeather;
        use openrailsrs_sim::adhesion::RailWeather;
        let weather = match content.weather {
            PlayerWeather::Rain => RailWeather::Rain,
            PlayerWeather::Storm => RailWeather::Storm,
            PlayerWeather::Snow => RailWeather::Snow,
            PlayerWeather::Fog => RailWeather::Fog,
            _ => RailWeather::Dry,
        };
        let set_weather = |session: &mut LiveDriveSession| {
            if let Some(atmosphere) = atmosphere.as_ref() {
                session.set_rail_weather_factor(weather, atmosphere.atmosphere.rail_factor());
                let a = &atmosphere.atmosphere;
                let input = openrailsrs_sim::surface_conditions::SurfaceWeather {
                    temperature_c: f64::from(a.temperature_c),
                    rain: f64::from(a.rain),
                    snow: f64::from(a.snow),
                    wind_mps: [f64::from(a.wind_mps.x), f64::from(a.wind_mps.z)],
                };
                session
                    .state
                    .surface_conditions
                    .get_or_insert_with(|| {
                        openrailsrs_sim::surface_conditions::SurfaceConditions::new(input)
                    })
                    .weather = input;
            } else {
                session.set_rail_weather(weather);
            }
        };
        set_weather(&mut live.session);
        for service in &mut live.traffic.services {
            set_weather(&mut service.session);
        }
    }
    let was_arrived = live.session.arrived;
    let missed_count = live.session.gameplay.missed_stops.len();
    let audio = live.audio.take();
    let mut on_transition = |t: &RegionTransition| {
        if let Some(ref a) = audio {
            apply_region_transition(a, t);
        }
    };
    if let Some(recording) = recording.as_mut() {
        recording.before(
            &live,
            time.delta_secs_f64(),
            autodrive_enabled().then(autodrive_notch),
        );
    }
    let live = &mut *live;
    live.traffic.advance(
        &mut live.session,
        time.delta_secs_f64(),
        autodrive_enabled().then(autodrive_notch),
        &mut on_transition,
    );
    live.audio = audio;
    if let Some(recording) = recording.as_mut() {
        recording.after(live);
    }
    if live.session.gameplay.missed_stops.len() > missed_count
        && let Some(stop) = live.session.gameplay.missed_stops.last()
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = format!(
            "Parada omitida: {} · +{:.0} puntos de penalización. Podés continuar.",
            stop.name, stop.penalty
        );
    }
    if live.session.arrived && !was_arrived {
        viewer_log!(
            "openrailsrs-viewer3d: train ARRIVED at destination \"{}\" — t={:.0}s, {:.0}m travelled",
            live.session.gameplay.destination,
            live.session.time_s(),
            live.session.state.odometer_m,
        );
    }
}

/// Autopilot for demos / headless capture: drives toward the destination holding a
/// target notch, easing off near the speed limit. Opt in with `OPENRAILSRS_AUTODRIVE`
/// (truthy, or a `0..1` notch). Lets the train reach the next station hands-free.
pub fn autodrive_enabled() -> bool {
    std::env::var_os("OPENRAILSRS_AUTODRIVE").is_some_and(|v| !v.is_empty() && v != "0")
}

fn autodrive_notch() -> f64 {
    std::env::var("OPENRAILSRS_AUTODRIVE")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0 && *v <= 1.0)
        .unwrap_or(1.0)
}

/// Engine / brake loops once per frame (independent of physics sub-steps).
pub fn live_audio_frame(live: Res<LiveDrive>) {
    let Some(ref audio) = live.audio else {
        return;
    };
    audio.send(AudioCmd::SetVelocity(live.session.velocity_mps()));
    audio.send(AudioCmd::SetBraking(live.session.driver_brake));
}

/// Driver controls — Open Rails default InputSettings:
/// **A/D** throttle · **;/'** train brake · **W/S** reverser · **Space** horn ·
/// **V** wiper · **Backspace** emergency · arrows kept as aliases.
pub fn live_driver_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut live: ResMut<LiveDrive>,
    settings: Option<Res<crate::player_settings::PlayerSettings>>,
    mut ui: Option<ResMut<crate::player_ui::PlayerUiState>>,
) {
    use crate::player_settings::{PlayerAction as A, PlayerSettings};
    if ui
        .as_ref()
        .is_some_and(|u| u.panel != crate::player_ui::PlayerPanel::None)
    {
        return;
    }
    let fallback = PlayerSettings::default();
    let settings = settings.as_deref().unwrap_or(&fallback);
    let pressed = |action| settings.just_pressed(&keys, action);
    // The UI owns pause in the game; standalone system tests retain the same control.
    if ui.is_none() && pressed(A::Pause) {
        live.paused = !live.paused;
    }
    if pressed(A::Reset)
        && let Err(err) = live.reset()
    {
        viewer_log!("openrailsrs-viewer3d: live reset failed: {err}");
    }
    if pressed(A::ThrottleUp) {
        live.session.driver_throttle = (live.session.driver_throttle + 0.1).min(1.0);
    }
    if pressed(A::ThrottleDown) {
        live.session.driver_throttle = (live.session.driver_throttle - 0.1).max(0.0);
    }
    if pressed(A::BrakeUp) {
        live.session.driver_brake = (live.session.driver_brake + 0.15).min(1.0);
    }
    if pressed(A::BrakeDown) {
        live.session.driver_brake = (live.session.driver_brake - 0.15).max(0.0);
    }
    if pressed(A::IndependentUp) || pressed(A::IndependentDown) {
        let delta = if pressed(A::IndependentUp) { 0.1 } else { -0.1 };
        let command = live.session.state.brake_system.independent_command + delta;
        if let Err(message) = live.session.set_independent_brake(command)
            && let Some(ui) = ui.as_mut()
        {
            ui.notice = message;
        }
    }
    if (pressed(A::GearUp) || pressed(A::GearDown))
        && let Err(message) = live
            .session
            .shift_gear(if pressed(A::GearUp) { 1 } else { -1 })
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::EmergencyReset)
        && let Err(message) = live.session.reset_emergency()
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::Emergency) {
        live.session.state.brake_system.emergency = true;
        live.session.driver_throttle = 0.0;
        live.session.driver_brake = 1.0;
    }
    if pressed(A::Forward)
        && let Err(message) = live.session.step_direction(true)
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::Reverse)
        && let Err(message) = live.session.step_direction(false)
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::Neutral) {
        let _ = live.session.set_direction(0.5);
    }
    if pressed(A::NextCab) {
        match live.session.cycle_cab() {
            Ok(index) => {
                if let Some(ui) = ui.as_mut() {
                    ui.notice = format!("Puesto activo: vehículo {}", index + 1);
                }
            }
            Err(message) => {
                if let Some(ui) = ui.as_mut() {
                    ui.notice = message;
                }
            }
        }
    }
    if keys.pressed(settings.key(A::Horn)) {
        live.session.trigger_horn(0.08);
        if let Some(ref audio) = live.audio {
            audio.send(AudioCmd::Horn);
        }
    }
    if pressed(A::Wiper) {
        live.session.toggle_wiper();
    }
    if pressed(A::Headlights) {
        live.session.headlights = (live.session.headlights + 1) % 3;
    }
    if pressed(A::CabLight) {
        live.session.cab_light = !live.session.cab_light;
    }
    if pressed(A::Sander)
        && let Err(message) = live.session.toggle_sander()
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::Pantograph)
        && let Err(message) = live.session.toggle_pantograph()
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::CircuitBreaker)
        && let Err(message) = live.session.toggle_circuit_breaker()
        && let Some(ui) = ui.as_mut()
    {
        ui.notice = message;
    }
    if pressed(A::Doors) {
        live.session.toggle_doors();
    }
    if pressed(A::DieselEngine)
        && let Some(car) = live.session.physics.diesel.cars.first()
    {
        let vehicle = car.vehicle;
        if let Err(message) = live.session.toggle_diesel_engine(vehicle)
            && let Some(ui) = ui.as_mut()
        {
            ui.notice = message;
        }
    }
    if pressed(A::Faster) {
        live.session.speed_mul = (live.session.speed_mul * 2.0).min(16.0);
    }
    if pressed(A::Slower) {
        live.session.speed_mul = (live.session.speed_mul / 2.0).max(0.25);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_live_train_marker(
    scene: Res<TrackScene>,
    offset: Res<crate::world::RouteWorldOffset>,
    focus: Res<crate::world::RouteFocus>,
    assets: Res<RouteAssets>,
    resolver_cache: Res<crate::track_position::TrackPositionResolverCache>,
    live: Res<LiveDrive>,
    terrain: Option<Res<TerrainElevation>>,
    origin: Res<FloatingOrigin>,
    mut query: Query<&mut Transform, With<LiveTrainMarker>>,
) {
    if let Some(mut pose) = crate::yard_scene::car_pose(&live, 0, 0, offset.delta, &focus, &origin)
    {
        pose.translation -=
            pose.rotation * Vec3::X * live.session.formation.center_offset_m(0) as f32;
        for mut transform in &mut query {
            *transform = pose;
        }
        return;
    }
    let Some((edge, position)) = live.visual_position_at_head_offset(0.0) else {
        return;
    };
    let tdb_resolver = assets
        .track_db()
        .map(|tdb| resolver_cache.resolver(tdb, Some(assets.tsection())));
    let Some((pos, rot)) = vehicle_pose_on_graph_edge(
        &scene.graph,
        &edge,
        position,
        tdb_resolver.as_ref(),
        &scene,
        offset.delta,
        &focus,
        terrain.as_deref(),
    ) else {
        return;
    };
    let pos = view_position(pos, &origin);
    for mut transform in &mut query {
        transform.translation = pos;
        transform.rotation = rot;
    }
}

#[derive(Component)]
pub struct LiveTrainMarker;

/// Visual mesh under the live train (hidden in driver view).
#[derive(Component)]
pub struct LiveTrainBody;

/// Consist car index for passenger camera attach (OR camera 5).
#[derive(Component, Clone, Copy, Debug)]
pub struct LiveTrainCar {
    pub index: usize,
}

/// Tracks the last driver-cam state to emit the diagnostic log only once per transition.
#[derive(Resource, Default)]
pub struct DriverCamState {
    /// `true` when driver view was active on the previous frame.
    pub was_driver: bool,
}

/// Force cab interior meshes visible when the driver camera is active (after late spawn).
pub fn ensure_cab_parts_visible_in_driver_view(
    follow: &CameraFollowMode,
    cab_parts: &mut Query<&mut Visibility, With<crate::cab_view::CabInteriorMarker>>,
) -> usize {
    if *follow != CameraFollowMode::DriverCam {
        return 0;
    }
    let mut count = 0usize;
    for mut vis in cab_parts.iter_mut() {
        if *vis != Visibility::Visible {
            *vis = Visibility::Visible;
        }
        count += 1;
    }
    count
}

/// Hide the consist mesh in first-person driver view (cab interior stays visible).
///
/// CAB-P2: traverses the **full** `LiveTrainBody` hierarchy (including children
/// of children) so that any mesh entity under the consist root is hidden.  Only
/// entities carrying [`CabInteriorMarker`] remain visible in driver view.
///
/// Emits a single diagnostic log line each time the view mode changes.
pub fn update_driver_train_visibility(
    follow: Res<CameraFollowMode>,
    mut cam_state: ResMut<DriverCamState>,
    bodies: Query<
        Entity,
        (
            With<LiveTrainBody>,
            Without<crate::cab_view::CabInteriorMarker>,
        ),
    >,
    added_bodies: Query<
        Entity,
        (
            With<LiveTrainBody>,
            Added<LiveTrainBody>,
            Without<crate::cab_view::CabInteriorMarker>,
        ),
    >,
    children_query: Query<&Children>,
    mut visibility_query: Query<&mut Visibility, Without<crate::cab_view::CabInteriorMarker>>,
    mut cab_parts: Query<&mut Visibility, With<crate::cab_view::CabInteriorMarker>>,
    added_cab_parts: Query<
        Entity,
        (
            With<crate::cab_view::CabInteriorMarker>,
            Added<crate::cab_view::CabInteriorMarker>,
        ),
    >,
) {
    let hide = *follow == CameraFollowMode::DriverCam || follow.is_cab2d();
    let mode_changed = hide != cam_state.was_driver;
    cam_state.was_driver = hide;
    if !mode_changed && added_bodies.is_empty() && added_cab_parts.is_empty() {
        return;
    }

    let visibility = if hide {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };

    let mut exterior_count = 0usize;
    for entity in &bodies {
        set_visibility_recursive(
            entity,
            visibility,
            &children_query,
            &mut visibility_query,
            &mut exterior_count,
        );
    }

    // Cab2d: ACE panel replaces the 3D cab mesh (despawned in cab_view); do not
    // force leftover interior parts visible or they fill the window alpha.
    let mut cab_count = 0usize;
    if *follow == CameraFollowMode::DriverCam {
        for mut vis in &mut cab_parts {
            vis.set_if_neq(Visibility::Visible);
            cab_count += 1;
        }
    } else if follow.is_cab2d() {
        for mut vis in &mut cab_parts {
            vis.set_if_neq(Visibility::Hidden);
            cab_count += 1;
        }
    }

    if mode_changed {
        if follow.is_cab2d() {
            viewer_log!(
                "openrailsrs-viewer3d: cab2d view → {exterior_count} exterior hidden, \
                 {cab_count} cab parts hidden (ACE overlay)"
            );
        } else if hide {
            viewer_log!(
                "openrailsrs-viewer3d: driver view → {exterior_count} exterior hidden, \
                 {cab_count} cab parts visible"
            );
        } else {
            viewer_log!("openrailsrs-viewer3d: chase view → {exterior_count} exterior visible");
        }
    }
}

fn set_visibility_recursive(
    entity: Entity,
    visibility: Visibility,
    children_query: &Query<&Children>,
    visibility_query: &mut Query<&mut Visibility, Without<crate::cab_view::CabInteriorMarker>>,
    count: &mut usize,
) {
    if let Ok(mut vis) = visibility_query.get_mut(entity) {
        if *vis != visibility {
            *vis = visibility;
        }
        *count += 1;
    }
    if let Ok(children) = children_query.get(entity) {
        for &child in children {
            set_visibility_recursive(child, visibility, children_query, visibility_query, count);
        }
    }
}

pub(crate) fn driver_cab_from_lead_vehicle(
    vehicle: &crate::rolling_stock::ConsistVehicleVisual,
    shape_dirs: &[&std::path::Path],
    route_dir: &std::path::Path,
    lead_mesh: &bevy::mesh::Mesh,
) -> LiveDriverCab {
    let head_len = vehicle.length_m;
    let placement = crate::shapes::cab_shape_placement_transform(
        lead_mesh,
        vehicle.offset_m,
        vehicle.length_m,
        vehicle.flipped,
    );
    let mut cab = LiveDriverCab {
        back_m: (head_len * 0.15).clamp(1.8, 4.5),
        height_m: (head_len * 0.14).clamp(2.4, 3.2),
        interior_placement: placement,
        ..Default::default()
    };
    if let Some(orts) = orts_3d_cab_for_consist_vehicle(shape_dirs, vehicle, route_dir) {
        let mut eyepoints = Vec::new();
        for vp in &orts.viewpoints {
            eyepoints.push(crate::camera::DriverEyepoint {
                head_msts: vp.head_pos_msts,
                look_pitch: vp.look_pitch,
                look_yaw: vp.look_yaw,
                pitch_limit: vp.pitch_limit,
                yaw_limit: vp.yaw_limit,
                slot: crate::camera::DriverViewSlot::CabViewpoint,
            });
        }
        for head in &orts.head_out_msts {
            eyepoints.push(crate::camera::DriverEyepoint {
                head_msts: *head,
                look_pitch: 0.0,
                look_yaw: 0.0,
                pitch_limit: None,
                yaw_limit: None,
                slot: crate::camera::DriverViewSlot::HeadOut,
            });
        }
        cab.eyepoints = eyepoints;
        cab.eyepoint_index = 0;
        if let Some(eye) = cab.eyepoints.first().copied() {
            cab.apply_eyepoint(eye, placement);
        } else {
            cab.head_msts = Some(orts.head_pos_msts);
            let head_bevy = crate::shapes::msts_shape_vec3_to_bevy(orts.head_pos_msts);
            cab.head_lead_local = Some(head_bevy);
            cab.head_pos_train = Some(placement.transform_point(head_bevy));
            cab.look_pitch = orts.look_pitch;
            cab.look_yaw = orts.look_yaw;
            if let Some(p) = orts.pitch_limit {
                cab.pitch_limit = p;
            }
            if let Some(y) = orts.yaw_limit {
                cab.yaw_limit = y;
            }
        }
    }
    cab
}

fn authored_passenger_viewpoint(
    vp: &openrailsrs_formats::PassengerViewpoint,
) -> PassengerViewpointAuthored {
    let look = msts_direction_to_look_offset(vp.start_direction_deg);
    PassengerViewpointAuthored {
        head_msts: Vec3::new(
            vp.head_pos_m[0] as f32,
            vp.head_pos_m[1] as f32,
            vp.head_pos_m[2] as f32,
        ),
        look_pitch: look.pitch,
        look_yaw: look.yaw,
        pitch_limit: vp
            .rotation_limit_deg
            .map(|l| (l[0] as f32).to_radians().abs()),
        yaw_limit: vp
            .rotation_limit_deg
            .map(|l| (l[1] as f32).to_radians().abs()),
    }
}

fn parse_passenger_views_from_vehicle_file(path: &Path) -> Vec<PassengerViewpointAuthored> {
    let Ok(text) = openrailsrs_formats::read_msts_file_to_string(path) else {
        return Vec::new();
    };
    // Prefer trailing-tolerant parse: many `.wag` files are not a single clean sexp.
    let mut views = Vec::new();
    if let Ok(ast) = openrailsrs_formats::parse_first_from_first_paren(&text) {
        views.extend(
            openrailsrs_formats::parse_passenger_viewpoints(&ast)
                .iter()
                .map(authored_passenger_viewpoint),
        );
    }
    if views.is_empty() {
        // Scan for `Inside (` blocks (MSTS `Wagon ( name … Inside ( … ) )`).
        let lower = text.to_ascii_lowercase();
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find("inside") {
            let abs = search_from + rel;
            let slice = &text[abs..];
            if let Ok(ast) = openrailsrs_formats::parse_first_from_first_paren(slice) {
                views.extend(
                    openrailsrs_formats::parse_passenger_viewpoints(&ast)
                        .iter()
                        .map(authored_passenger_viewpoint),
                );
            }
            search_from = abs + 6;
        }
    }
    views
}

/// Resolve `Inside` passenger seats for a vehicle shape (`.wag` then `.eng`).
pub(crate) fn passenger_viewpoints_for_vehicle(
    shape_dirs: &[&Path],
    shape_file: &str,
    route_dir: &Path,
) -> Vec<PassengerViewpointAuthored> {
    let Some(stem) = Path::new(shape_file).file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let try_roots = |roots: &[PathBuf]| -> Vec<PassengerViewpointAuthored> {
        for root in roots {
            for ext in ["wag", "eng"] {
                let path = root.join(format!("{stem}.{ext}"));
                let views = parse_passenger_views_from_vehicle_file(&path);
                if !views.is_empty() {
                    return views;
                }
                if let Some(resolved) = openrailsrs_formats::resolve_path_case_insensitive(&path) {
                    let views = parse_passenger_views_from_vehicle_file(&resolved);
                    if !views.is_empty() {
                        return views;
                    }
                }
            }
        }
        Vec::new()
    };
    if let Some(name) = crate::shapes::trainset_name_from_shape_search(shape_dirs, shape_file) {
        let roots = crate::shapes::or_content_trainset_roots(route_dir, &name);
        let views = try_roots(&roots);
        if !views.is_empty() {
            return views;
        }
    }
    let local: Vec<PathBuf> = shape_dirs.iter().map(|p| p.to_path_buf()).collect();
    try_roots(&local)
}

pub(crate) fn build_passenger_seat_catalog(
    vehicles: &[crate::rolling_stock::ConsistVehicleVisual],
    shape_dirs: &[&Path],
    route_dir: &Path,
) -> PassengerSeatCatalog {
    let by_car = vehicles
        .iter()
        .map(|v| {
            if let Some(stock) = &v.stock_file {
                parse_passenger_views_from_vehicle_file(stock)
            } else {
                match v.shape_file.as_deref() {
                    Some(shape) => passenger_viewpoints_for_vehicle(shape_dirs, shape, route_dir),
                    None => Vec::new(),
                }
            }
        })
        .collect();
    let catalog = PassengerSeatCatalog { by_car };
    let seats = catalog.seat_cars().len();
    if seats > 0 {
        viewer_log!("openrailsrs-viewer3d: passenger seats on {seats} car(s) (key 5)");
    }
    catalog
}

pub(crate) fn live_driver_cab_from_vehicles(
    vehicles: &[crate::rolling_stock::ConsistVehicleVisual],
    shape_dirs: &[&std::path::Path],
    route_dir: &std::path::Path,
) -> LiveDriverCab {
    let head_len = vehicles.first().map(|v| v.length_m).unwrap_or(20.0);
    let mut cab = LiveDriverCab {
        back_m: (head_len * 0.15).clamp(1.8, 4.5),
        height_m: (head_len * 0.14).clamp(2.4, 3.2),
        ..Default::default()
    };
    if let Some(vehicle) = vehicles.first() {
        if let Some(shape_path) =
            crate::rolling_stock::resolve_consist_vehicle_shape_path(shape_dirs, vehicle, route_dir)
            && let Some(loaded) = load_shape_from_path(&shape_path, Some(LIVE_TRAIN_LOD_DISTANCE_M))
        {
            return driver_cab_from_lead_vehicle(vehicle, shape_dirs, route_dir, &loaded.mesh);
        }
        if let Some(orts) = orts_3d_cab_for_consist_vehicle(shape_dirs, vehicle, route_dir) {
            cab.look_pitch = orts.look_pitch;
            cab.look_yaw = orts.look_yaw;
            if let Some(p) = orts.pitch_limit {
                cab.pitch_limit = p;
            }
            if let Some(y) = orts.yaw_limit {
                cab.yaw_limit = y;
            }
        }
    }
    cab
}

/// Spawn the player consist (reuses rolling-stock mesh path from `spawn_train_markers`).
#[allow(clippy::too_many_arguments)]
pub fn spawn_live_train(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    scene: Res<TrackScene>,
    offset: Res<crate::world::RouteWorldOffset>,
    focus: Res<crate::world::RouteFocus>,
    consist: Res<TrainConsistScene>,
    assets: Res<RouteAssets>,
    mode: Res<ViewerSceneryMode>,
    terrain: Option<Res<TerrainElevation>>,
    live: Res<LiveDrive>,
    mut shared: ResMut<crate::traffic::TrainRenderCache>,
) {
    viewer_log!("openrailsrs-viewer3d: spawning live train");
    let spawn_start = Instant::now();

    let terrain_ref = terrain.as_deref();
    let tdb_resolver = assets
        .track_db()
        .map(|tdb| TrackPositionResolver::from_track_scene(tdb, Some(assets.tsection()), &scene));
    let edge = live.session.current_edge_id().unwrap_or(
        scene
            .graph
            .edges_iter()
            .next()
            .map(|(id, _)| id)
            .unwrap_or(""),
    );
    let Some((pos, rot)) = vehicle_pose_on_graph_edge(
        &scene.graph,
        edge,
        live.session.pos_on_edge_m(),
        tdb_resolver.as_ref(),
        &scene,
        offset.delta,
        &focus,
        terrain_ref,
    ) else {
        viewer_log!(
            "openrailsrs-viewer3d: train start edge '{}' is outside loaded 3D tiles; skipping train spawn",
            edge
        );
        log_step("skipped live train (out of bounds)", spawn_start);
        return;
    };
    let (yaw, _, _) = rot.to_euler(EulerRot::YXZ);

    viewer_log!(
        "openrailsrs-viewer3d: live start placement — render {pos:?}, native {:?}, terrain {:?}, offset {:?}, height origin {:.3}",
        Vec3::new(
            pos.x + focus.center.x,
            pos.y + focus.height_origin,
            pos.z + focus.center.z
        ),
        terrain_ref.and_then(
            |terrain| terrain.sample_world_y(pos.x + focus.center.x, pos.z + focus.center.z)
        ),
        offset.delta,
        focus.height_origin,
    );

    let vehicles = consist.vehicles_for("primary");
    commands.insert_resource(LiveTrainCameraFrame::from_vehicles(vehicles));
    let shape_dir_bufs = consist.shape_search_dirs(&assets.route_dir);
    let shape_dirs: Vec<&std::path::Path> = shape_dir_bufs.iter().map(|p| p.as_path()).collect();
    let driver_cab = live_driver_cab_from_vehicles(vehicles, &shape_dirs, &assets.route_dir);
    commands.insert_resource(driver_cab.clone());
    commands.insert_resource(build_passenger_seat_catalog(
        vehicles,
        &shape_dirs,
        &assets.route_dir,
    ));

    if mode.is_track_dev() && !track_dev_render_enabled() {
        let unit = meshes.add(Cuboid::new(2.0, 2.5, 14.0));
        let material = materials.add(StandardMaterial {
            base_color: TRAIN_COLORS[0],
            emissive: LinearRgba::from(TRAIN_COLORS[0]) * 0.5,
            ..default()
        });
        commands.spawn((
            LiveTrainMarker,
            LiveTrainBody,
            Mesh3d(unit),
            MeshMaterial3d(material),
            Transform::from_translation(pos).with_rotation(rot),
            Name::new("train:live:track_dev"),
        ));
        viewer_log!("openrailsrs-viewer3d: track_dev — live train as box (no Pullman meshes)");
        log_step("spawned live train (track_dev box)", spawn_start);
        return;
    }

    if let Some(head) = driver_cab.head_pos_train {
        viewer_log!(
            "openrailsrs-viewer3d: ORTS cab head train-local ({:.2}, {:.2}, {:.2}) pitch={:.1}°",
            head.x,
            head.y,
            head.z,
            driver_cab.look_pitch.to_degrees(),
        );
    } else {
        viewer_log!(
            "openrailsrs-viewer3d: cab fallback eye back={:.1}m height={:.1}m (no ORTS3DCabHeadPos)",
            driver_cab.back_m,
            driver_cab.height_m,
        );
    }
    if vehicles.is_empty() {
        let unit = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
        let material = materials.add(StandardMaterial {
            base_color: TRAIN_COLORS[0],
            emissive: LinearRgba::from(TRAIN_COLORS[0]) * 0.85,
            ..default()
        });
        commands.spawn((
            LiveTrainMarker,
            LiveTrainBody,
            Mesh3d(unit),
            MeshMaterial3d(material),
            Transform::from_translation(pos).with_rotation(rot),
            Name::new("train:live:fallback"),
        ));
        viewer_log!("openrailsrs-viewer3d: live mode — consist mesh missing, using cube");
        log_step("spawned live train (fallback cube)", spawn_start);
        return;
    }

    let head = Transform::from_translation(pos).with_rotation(rot);
    if let (Some(scenario_dir), Some(consist_rel)) = (
        consist.scenario_dir.as_deref(),
        consist.primary_consist_rel.as_deref(),
    ) {
        log_consist_diagnostic(scenario_dir, consist_rel, vehicles, pos, yaw.to_degrees());
    }
    const TRAIN_SHAPE_FALLBACK: Color = Color::srgb(0.55, 0.58, 0.62);
    let mut texture_cache = std::mem::take(&mut shared.textures);
    let mut shape_cars = 0usize;
    let mut train_shape_cache = std::mem::take(&mut shared.shapes);
    let mut fallback_cars = 0usize;
    let mut shape_parts = 0usize;
    let mut textured_parts = 0usize;

    commands
        .spawn((
            LiveTrainMarker,
            CabTrainParent,
            head,
            Visibility::default(),
            Name::new("train:live"),
        ))
        .with_children(|train| {
            for (vi, vehicle) in vehicles.iter().enumerate() {
                if let Some(_shape_name) = vehicle
                    .shape_file
                    .as_deref()
                    .filter(|s| !s.eq_ignore_ascii_case("test.s"))
                    && let Some(shape_path) =
                        crate::rolling_stock::resolve_consist_vehicle_shape_path(
                            &shape_dirs,
                            vehicle,
                            &assets.route_dir,
                        )
                {
                    let tex_dirs_owned =
                        vehicle_texture_search_dirs(&shape_path, &assets.route_dir);
                    let tex_dirs: Vec<&Path> = tex_dirs_owned.iter().map(|p| p.as_path()).collect();
                    if let Some((asset, shape_file)) = train_shape_cache
                        .entry(shape_path.clone())
                        .or_insert_with(|| {
                            load_shape_render_asset_and_file_from_path(
                                &shape_path,
                                &tex_dirs,
                                Some(LIVE_TRAIN_LOD_DISTANCE_M),
                                &mut meshes,
                                &mut images,
                                &mut materials,
                                &mut texture_cache,
                                TRAIN_SHAPE_FALLBACK,
                                true,
                            )
                            .map(|(asset, shape)| (asset, std::sync::Arc::new(shape)))
                        })
                        .clone()
                    {
                        shape_cars += 1;
                        shape_parts += asset.parts.len();
                        textured_parts +=
                            asset.parts.iter().filter(|part| part.has_texture).count();
                        let is_lead = vi == 0;
                        let mesh_ref = meshes.get(&asset.combined_mesh);
                        let wheel_radius = mesh_ref
                            .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
                            .and_then(|a| a.as_float3())
                            .map(|pos| {
                                let mut min_y = f32::MAX;
                                let mut max_y = f32::MIN;
                                for p in pos {
                                    min_y = min_y.min(p[1]);
                                    max_y = max_y.max(p[1]);
                                }
                                ((max_y - min_y) * 0.25).clamp(0.25, 0.75)
                            })
                            .unwrap_or(crate::rolling_stock_anim::DEFAULT_WHEEL_RADIUS_M);
                        // Unit mesh scale (Open Rails): `length_m` / Size only for consist spacing.
                        let car_transform = mesh_ref
                            .map(|m| {
                                if is_lead {
                                    vehicle_cab_frame_and_exterior_scale(
                                        m,
                                        vehicle.offset_m,
                                        vehicle.length_m,
                                        vehicle.flipped,
                                    )
                                    .0
                                } else {
                                    vehicle_shape_local_transform(
                                        m,
                                        vehicle.offset_m,
                                        vehicle.length_m,
                                        vehicle.flipped,
                                    )
                                }
                            })
                            .unwrap_or_else(|| {
                                vehicle_local_transform(&scene, vehicle.offset_m, vehicle.length_m)
                            });
                        let mut car = train.spawn((
                            car_transform,
                            Visibility::default(),
                            LiveTrainCar { index: vi },
                            crate::rolling_stock::ConsistCarIndex(vi),
                            crate::rolling_stock_anim::TrainCarSupports::from_shape(
                                Some(&shape_file),
                                vehicle.length_m,
                            ),
                            crate::rolling_stock_anim::TrainCarTrackOffset {
                                offset_m: vehicle.offset_m,
                                track_index: 0,
                                flipped: vehicle.flipped,
                            },
                            Name::new(format!("train:live:car:{vi}")),
                        ));
                        log_vehicle_transform_if_enabled(vi, vehicle, &car_transform, &head);
                        if is_lead {
                            car.insert(CabLeadVehicle);
                        }
                        car.with_children(|car| {
                            let spawn_parts = |parent: &mut ChildSpawnerCommands<'_>,
                                                   parts: &[crate::shapes::ShapePartAsset]| {
                                    for (pi, part) in parts.iter().enumerate() {
                                        let mut entity = parent.spawn((
                                            LiveTrainBody,
                                            Mesh3d(part.mesh.clone()),
                                            MeshMaterial3d(part.material.clone()),
                                            crate::surface_weather::SnowReceiver,
                                            Transform::default(),
                                            Visibility::default(),
                                            Name::new(format!(
                                                "train:live:car:{vi}:part:{pi}:{}",
                                                part.prim_state_idx
                                            )),
                                        ));
                                        #[cfg(feature = "dev-inspector")]
                                        entity.insert(crate::dev_inspector::NativePrimitive::from_shape(&shape_file,part.prim_state_idx,&shape_path));
                                        if !crate::train::train_part_casts_shadow(
                                            part.is_transparent,
                                        ) {
                                            entity.insert(NotShadowCaster);
                                        }
                                        crate::destination_boards::mark(&mut entity,&shape_file,part.prim_state_idx,0);
                                        // Exterior only (`LiveTrainBody`); cab interior is separate.
                                        crate::rolling_stock_anim::insert_part_anim(
                                            &mut entity,
                                            &shape_file,
                                            part.prim_state_idx,
                                            wheel_radius,
                                        );
                                    }
                                };
                            spawn_parts(car, &asset.parts);
                        });
                        continue;
                    }
                }
                let is_lead = vi == 0;
                let is_last = vi == vehicles.len() - 1;
                let body_color = if is_lead {
                    Color::srgb(0.55, 0.08, 0.12) // Crimson Red / Burgundy
                } else if vi % 2 == 1 {
                    Color::srgb(0.12, 0.28, 0.18) // Dark Forest Green
                } else {
                    Color::srgb(0.10, 0.22, 0.38) // Midnight Blue
                };

                let body_material = materials.add(StandardMaterial {
                    base_color: body_color,
                    perceptual_roughness: 0.45,
                    metallic: 0.3,
                    ..default()
                });

                let roof_material = materials.add(StandardMaterial {
                    base_color: Color::srgb(0.15, 0.16, 0.17),
                    perceptual_roughness: 0.6,
                    metallic: 0.5,
                    ..default()
                });

                let glass_material = materials.add(StandardMaterial {
                    base_color: Color::srgb(0.02, 0.05, 0.1),
                    perceptual_roughness: 0.1,
                    metallic: 0.9,
                    ..default()
                });

                let metal_material = materials.add(StandardMaterial {
                    base_color: Color::srgb(0.12, 0.12, 0.13),
                    perceptual_roughness: 0.8,
                    metallic: 0.2,
                    ..default()
                });

                let wheel_material = materials.add(StandardMaterial {
                    base_color: Color::srgb(0.65, 0.66, 0.68),
                    perceptual_roughness: 0.2,
                    metallic: 0.9,
                    ..default()
                });

                let headlight_material = materials.add(StandardMaterial {
                    base_color: Color::srgb(1.0, 1.0, 0.85),
                    emissive: LinearRgba::new(3.0, 3.0, 1.5, 1.0),
                    perceptual_roughness: 0.1,
                    ..default()
                });

                let taillight_material = materials.add(StandardMaterial {
                    base_color: Color::srgb(1.0, 0.15, 0.15),
                    emissive: LinearRgba::new(3.0, 0.3, 0.3, 1.0),
                    perceptual_roughness: 0.1,
                    ..default()
                });

                let main_mesh = meshes.add(Cuboid::new(1.0, 0.8, 0.95));
                let roof_mesh = meshes.add(Cuboid::new(1.0, 0.15, 0.95));
                let window_mesh = meshes.add(Cuboid::new(0.06, 0.22, 1.01));
                let bogey_mesh = meshes.add(Cuboid::new(0.2, 0.08, 0.8));
                let wheel_mesh = meshes.add(Sphere::new(0.08));
                let light_mesh = meshes.add(Sphere::new(0.035));
                let windshield_mesh = meshes.add(Cuboid::new(0.12, 0.28, 0.96));

                let real_width = 3.0_f32;
                let real_height = 3.6_f32;
                let real_length = vehicle.length_m.max(4.0);
                let local = crate::shapes::vehicle_authored_frame_transform(
                    vehicle.offset_m,
                    vehicle.flipped,
                );
                fallback_cars += 1;

                let mut fallback = train.spawn((
                    local,
                    Visibility::default(),
                    LiveTrainCar { index: vi },
                    crate::rolling_stock::ConsistCarIndex(vi),
                    crate::rolling_stock_anim::TrainCarSupports {
                        front_m: real_length * 0.3,
                        rear_m: -real_length * 0.3,
                    },
                    crate::rolling_stock_anim::TrainCarTrackOffset {
                        offset_m: vehicle.offset_m,
                        track_index: 0,
                        flipped: vehicle.flipped,
                    },
                    Name::new(format!("train:live:car:{vi}:fallback")),
                ));
                if is_lead {
                    fallback.insert(CabLeadVehicle);
                }

                fallback.with_children(|car| {
                    // Keep the car root in the same unscaled native frame as
                    // original shapes. Track poses can then park and turn each
                    // car independently without erasing its visual dimensions.
                    let geometry = Transform::from_xyz(0.0, real_height * 0.5, 0.0)
                        .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
                        .with_scale(Vec3::new(real_length, real_height, real_width));
                    car.spawn((
                        geometry,
                        Visibility::default(),
                        Name::new("fallback-geometry"),
                    ))
                    .with_children(|parent| {
                    // 1. Main body
                    parent.spawn((
                        LiveTrainBody,
                        Mesh3d(main_mesh.clone()),
                        MeshMaterial3d(body_material.clone()),
                        Transform::from_xyz(0.0, -0.05, 0.0),
                        Visibility::default(),
                        Name::new("body"),
                    ));

                    // 2. Roof
                    parent.spawn((
                        LiveTrainBody,
                        Mesh3d(roof_mesh.clone()),
                        MeshMaterial3d(roof_material.clone()),
                        Transform::from_xyz(0.0, 0.425, 0.0),
                        Visibility::default(),
                        Name::new("roof"),
                    ));

                    // 3. Side Windows
                    for &x_pos in &[-0.32_f32, -0.16_f32, 0.0_f32, 0.16_f32, 0.32_f32] {
                        if is_lead && x_pos > 0.25 {
                            continue; // Leave room for cab
                        }
                        parent.spawn((
                            LiveTrainBody,
                            NotShadowCaster,
                            Mesh3d(window_mesh.clone()),
                            MeshMaterial3d(glass_material.clone()),
                            Transform::from_xyz(x_pos, 0.1, 0.0),
                            Visibility::default(),
                            Name::new("window"),
                        ));
                    }

                    // 5. Locomotive features (lead)
                    if is_lead {
                        // Windshield
                        parent.spawn((
                            LiveTrainBody,
                            NotShadowCaster,
                            Mesh3d(windshield_mesh.clone()),
                            MeshMaterial3d(glass_material.clone()),
                            Transform::from_xyz(0.42, 0.2, 0.0),
                            Visibility::default(),
                            Name::new("windshield"),
                        ));

                        // Glowing Headlights
                        parent.spawn((
                            LiveTrainBody,
                            Mesh3d(light_mesh.clone()),
                            MeshMaterial3d(headlight_material.clone()),
                            Transform::from_xyz(0.505, -0.1, -0.28),
                            Visibility::default(),
                            Name::new("headlight_l"),
                        ));
                        parent.spawn((
                            LiveTrainBody,
                            Mesh3d(light_mesh.clone()),
                            MeshMaterial3d(headlight_material.clone()),
                            Transform::from_xyz(0.505, -0.1, 0.28),
                            Visibility::default(),
                            Name::new("headlight_r"),
                        ));
                        parent.spawn((
                            LiveTrainBody,
                            Mesh3d(light_mesh.clone()),
                            MeshMaterial3d(headlight_material.clone()),
                            Transform::from_xyz(0.505, 0.3, 0.0),
                            Visibility::default(),
                            Name::new("headlight_top"),
                        ));
                    }

                    // 6. Taillights (last car)
                    if is_last {
                        parent.spawn((
                            LiveTrainBody,
                            Mesh3d(light_mesh.clone()),
                            MeshMaterial3d(taillight_material.clone()),
                            Transform::from_xyz(-0.505, 0.0, -0.28),
                            Visibility::default(),
                            Name::new("taillight_l"),
                        ));
                        parent.spawn((
                            LiveTrainBody,
                            Mesh3d(light_mesh.clone()),
                            MeshMaterial3d(taillight_material.clone()),
                            Transform::from_xyz(-0.505, 0.0, 0.28),
                            Visibility::default(),
                            Name::new("taillight_r"),
                        ));
                    }
                    });
                    // Keep rail contacts outside the body's scaled geometry.
                    // Suspension compensation then rotates/translates them in
                    // the unscaled native frame without introducing shear.
                    for &bogey_x in &[-0.3_f32, 0.3_f32] {
                        car.spawn((
                            LiveTrainBody,
                            crate::rolling_stock_anim::TrainExteriorAnimPart,
                            crate::train_motion::FallbackRunningGear,
                            Mesh3d(bogey_mesh.clone()),
                            MeshMaterial3d(metal_material.clone()),
                            geometry * Transform::from_xyz(bogey_x, -0.4, 0.0),
                            Visibility::default(),
                            Name::new("bogey"),
                        ));
                        for &wheel_z in &[-0.239_f32, 0.239_f32] {
                            for &wheel_offset_x in &[-0.06_f32, 0.06_f32] {
                                car.spawn((
                                    LiveTrainBody,
                                    crate::rolling_stock_anim::TrainExteriorAnimPart,
                                    crate::train_motion::FallbackRunningGear,
                                    Mesh3d(wheel_mesh.clone()),
                                    MeshMaterial3d(wheel_material.clone()),
                                    geometry * Transform::from_xyz(bogey_x + wheel_offset_x, -0.5, wheel_z),
                                    Visibility::default(),
                                    Name::new("wheel"),
                                ));
                            }
                        }
                    }
                });
            }
        });

    viewer_log!(
        "openrailsrs-viewer3d: live drive — {} vehicle(s) ({} shape / {} fallback, {} textured part(s) / {}), dt={:.2}s, audio={}, cab back={:.1}m height={:.1}m",
        vehicles.len(),
        shape_cars,
        fallback_cars,
        textured_parts,
        shape_parts,
        live.session.dt,
        live.audio.is_some(),
        driver_cab.back_m,
        driver_cab.height_m,
    );
    log_step("spawned live train", spawn_start);
    shared.shapes = train_shape_cache;
    shared.textures = texture_cache;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rolling_stock::ConsistVehicleVisual;
    use crate::rolling_stock::TrainConsistScene;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn sanding_key_is_exclusive_rebindable_and_weather_consumes_only_on_sim_ticks() {
        use crate::player_settings::{PlayerAction, PlayerSettings};
        use openrailsrs_sim::adhesion::RailWeather;
        let live =
            LiveDrive::from_scenario_path(&crate::test_harness::smoke_scenario_path()).unwrap();
        let mut app = App::new();
        app.insert_resource(live)
            .init_resource::<PlayerSettings>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time<Fixed>>()
            .insert_resource(crate::player_launch::ActivePlayerContent {
                weather: crate::player_launch::PlayerWeather::Snow,
                ..Default::default()
            });
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyX);
        app.world_mut().run_system_once(live_driver_input).unwrap();
        let s = &app.world().resource::<LiveDrive>().session;
        assert!(s.state.rail_adhesion.as_ref().unwrap().sander_command);
        assert_eq!(
            s.state.rail_adhesion.as_ref().unwrap().cars[0].consumed_sand_m3,
            0.
        );
        assert_eq!(s.driver_throttle, 0.);
        app.world_mut()
            .resource_mut::<Time<Fixed>>()
            .advance_by(std::time::Duration::from_secs(1));
        app.world_mut().run_system_once(advance_live_sim).unwrap();
        let r = app
            .world()
            .resource::<LiveDrive>()
            .session
            .state
            .rail_adhesion
            .as_ref()
            .unwrap();
        assert_eq!(r.weather, RailWeather::Snow);
        assert!(r.weather_factor < 1. && r.weather_factor > 0.5);
        assert!(r.cars[0].consumed_sand_m3 > 0.);
        let before = serde_json::to_value(r).unwrap();
        app.world_mut().resource_mut::<LiveDrive>().paused = true;
        app.world_mut().run_system_once(advance_live_sim).unwrap();
        assert_eq!(
            serde_json::to_value(
                &app.world()
                    .resource::<LiveDrive>()
                    .session
                    .state
                    .rail_adhesion,
            )
            .unwrap(),
            before
        );
        app.world_mut()
            .resource_mut::<PlayerSettings>()
            .rebind(PlayerAction::Sander, KeyCode::KeyY)
            .unwrap();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyX);
        app.world_mut().run_system_once(live_driver_input).unwrap();
        assert!(
            app.world()
                .resource::<LiveDrive>()
                .session
                .state
                .rail_adhesion
                .as_ref()
                .unwrap()
                .sander_command
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyY);
        app.world_mut().run_system_once(live_driver_input).unwrap();
        assert!(
            !app.world()
                .resource::<LiveDrive>()
                .session
                .state
                .rail_adhesion
                .as_ref()
                .unwrap()
                .sander_command
        );
    }

    #[test]
    fn live_camera_frame_stays_close_to_the_leading_cars() {
        let vehicles: Vec<_> = (0..8)
            .map(|i| ConsistVehicleVisual {
                name: format!("car-{i}"),
                shape_file: None,
                asset_dir: None,
                stock_file: None,
                length_m: 20.0,
                offset_m: -10.0 - (i as f32) * 20.0,
                flipped: false,
            })
            .collect();
        let frame = LiveTrainCameraFrame::from_vehicles(&vehicles);
        assert!((frame.focus_offset_m - 2.0).abs() < 1e-4);
        assert!((frame.chase_distance_m - LIVE_CHASE_DISTANCE).abs() < 1e-4);
        let train = Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        let focus = frame.focus_from_train(&train);
        assert!(
            (focus.z + 2.0).abs() < 1e-3 && focus.x.abs() < 1e-3,
            "lead focus offset must rotate with train-local +X: {focus:?}"
        );
    }

    #[test]
    fn pullman_dmbsa_driver_cab_from_stub_eng() {
        let dir = tempfile::tempdir().unwrap();
        let route = dir.path().to_owned();
        let train = route.join("trains/RF_Blue_Pullman");
        std::fs::create_dir_all(train.join("SHAPES")).unwrap();
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::fs::copy(
            repo.join("crates/openrailsrs-formats/tests/fixtures/minimal.s"),
            train.join("SHAPES/RF_WP_DMBSA.s"),
        )
        .unwrap();
        std::fs::copy(
            repo.join("examples/chiltern/trains/RF_Blue_Pullman/RF_WP_DMBSA.eng"),
            train.join("RF_WP_DMBSA.eng"),
        )
        .unwrap();
        let mut consist = TrainConsistScene::default();
        consist.set_scenario_dir(route.clone());
        let shape_dirs_bufs = consist.shape_search_dirs(&route);
        let shape_dirs: Vec<&Path> = shape_dirs_bufs.iter().map(|p| p.as_path()).collect();
        let cab = live_driver_cab_from_vehicles(
            &[ConsistVehicleVisual {
                name: "DMBSA".into(),
                shape_file: Some("RF_WP_DMBSA.s".into()),
                asset_dir: None,
                stock_file: None,
                length_m: 20.879,
                offset_m: 0.0,
                flipped: false,
            }],
            &shape_dirs,
            &route,
        );
        assert!(
            cab.back_m >= 1.8 && cab.back_m <= 4.5,
            "back={}",
            cab.back_m
        );
        assert!(
            cab.height_m >= 2.4 && cab.height_m <= 3.2,
            "height={}",
            cab.height_m
        );
        assert!((cab.back_m - 3.13).abs() < 0.2);
        let head = cab.head_pos_train.expect("ORTS3DCabHeadPos from stub eng");
        assert!(head.y > 2.0 && head.y < 4.5, "head height={head:?}");
        assert!(head.x.abs() < 12.0, "head forward={head:?}");
        assert!((cab.pitch_limit - 10f32.to_radians()).abs() < 1e-3);
        assert!((cab.yaw_limit - 90f32.to_radians()).abs() < 1e-3);
        assert!(!cab.eyepoints.is_empty());
    }
}
