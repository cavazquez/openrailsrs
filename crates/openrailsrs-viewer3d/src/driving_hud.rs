//! Compact Open Rails-style information panels, using retained Bevy UI.

use bevy::prelude::*;
use openrailsrs_sim::ServicePhase;
use openrailsrs_track::SignalAspect;

use crate::live::LiveDrive;
use crate::player_settings::{PlayerAction, PlayerSettings};

const TEXT: Color = Color::srgb(0.94, 0.96, 0.98);
const MUTED: Color = Color::srgb(0.68, 0.73, 0.78);
const GOOD: Color = Color::srgb(0.48, 0.91, 0.64);
const CAUTION: Color = Color::srgb(1.0, 0.79, 0.30);
const ALERT: Color = Color::srgb(1.0, 0.40, 0.36);

pub struct DrivingHudPlugin;

impl Plugin for DrivingHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DrivingHudVisibility>()
            .add_systems(
                OnEnter(crate::route_bootstrap::ViewerAppState::Playing),
                spawn_driving_hud.run_if(resource_exists::<LiveDrive>),
            )
            .add_systems(
                Update,
                (
                    toggle_driving_hud.run_if(crate::player_ui::world_input_available),
                    update_driving_hud,
                )
                    .chain()
                    .run_if(crate::teleport::teleport_closed),
            );
    }
}

#[derive(Resource)]
pub(crate) struct DrivingHudVisibility {
    driving: bool,
    monitor: bool,
    pub(crate) debug: bool,
}

impl Default for DrivingHudVisibility {
    fn default() -> Self {
        Self {
            driving: true,
            monitor: true,
            debug: false,
        }
    }
}

#[derive(Component, Clone, Copy)]
enum HudPanel {
    Driving,
    Monitor,
}

#[derive(Component, Clone, Copy)]
enum HudField {
    Status,
    Speed,
    Limit,
    Controls,
    Brakes,
    Doors,
    ElectricSupply,
    TractionStatus,
    Adhesion,
    Lights,
    Clock,
    Station,
    Distance,
    Signal,
    Progress,
    Schedule,
    Instruction,
    DrivingKeys,
    MonitorKeys,
}

fn spawn_driving_hud(mut commands: Commands) {
    // ViewerPlugin installs the bundled Spanish-capable font once at this UUID.
    // New font IDs on every route retain separate glyph atlases indefinitely.
    let font = Handle::<Font>::default();
    for (kind, right, width, fields) in [
        (
            HudPanel::Driving,
            false,
            248.0,
            vec![
                (HudField::Status, 12.0),
                (HudField::Speed, 24.0),
                (HudField::Limit, 13.0),
                (HudField::Controls, 13.0),
                (HudField::Brakes, 13.0),
                (HudField::Doors, 13.0),
                (HudField::ElectricSupply, 12.0),
                (HudField::TractionStatus, 12.0),
                (HudField::Adhesion, 12.0),
                (HudField::Lights, 12.0),
                (HudField::DrivingKeys, 11.),
            ],
        ),
        (
            HudPanel::Monitor,
            true,
            284.0,
            vec![
                (HudField::Clock, 12.0),
                (HudField::Station, 16.0),
                (HudField::Distance, 22.0),
                (HudField::Signal, 14.0),
                (HudField::Schedule, 12.0),
                (HudField::Progress, 12.0),
                (HudField::Instruction, 13.0),
                (HudField::MonitorKeys, 11.),
            ],
        ),
    ] {
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: if right { Val::Auto } else { Val::Px(12.0) },
                    right: if right { Val::Px(12.0) } else { Val::Auto },
                    top: Val::Px(12.0),
                    width: Val::Px(width),
                    max_width: Val::Percent(42.0),
                    padding: UiRect::all(Val::Px(10.0)),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(5.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.02, 0.03, 0.04, 0.72)),
                Visibility::Hidden,
                ZIndex(110),
                kind,
                crate::player_ui::ScreenHud,
            ))
            .with_children(|panel| {
                for (field, size) in fields {
                    panel.spawn((
                        Text::new(""),
                        TextFont {
                            font: bevy::text::FontSource::Handle(font.clone()),
                            font_size: FontSize::Px(size),
                            ..default()
                        },
                        TextColor(TEXT),
                        field,
                    ));
                }
            });
    }
}

/// Derive hints from the current cab and actual key assignments. Never change
/// control state, authorize departure or override the service instructions.
pub(super) fn cab_hint(
    session: &openrailsrs_sim::LiveDriveSession,
    settings: &PlayerSettings,
) -> String {
    use PlayerAction::*;
    use openrailsrs_sim::exterior::DoorState;
    let cab = session.cab_telemetry();
    let key = |action| settings.key_label(action);
    if session.gameplay.is_finished() {
        return format!("{} · reiniciar el recorrido", key(Reset));
    }
    if cab.emergency {
        return format!(
            "Emergencia activa · {} para rearmar al detenerte",
            key(EmergencyReset)
        );
    }
    if session.braking_intervention().is_some()
        || session.shunting_instruction().is_some()
        || session.operational_status().is_some()
        || session.gameplay.phase == ServicePhase::Boarding
        || session.exterior.door != DoorState::Closed
    {
        return service_instruction(session).replace("Q ·", &format!("{} ·", key(Doors)));
    }
    if session
        .next_signal_ahead()
        .is_some_and(|(_, aspect)| aspect == SignalAspect::Stop)
    {
        return "Próxima señal en alto · detenete antes de la señal".into();
    }
    if cab.speed_kmh.abs() > 0.5 {
        return format!(
            "{} · aplicar freno   {} · aflojar",
            key(BrakeUp),
            key(BrakeDown)
        );
    }
    if (0.25..0.75).contains(&cab.direction) {
        return format!(
            "Inversor en neutro · {} adelante · {} atrás",
            key(Forward),
            key(Reverse)
        );
    }
    if cab.brake_pct > 0.5 || cab.independent_brake_pct > 0.5 {
        let release = if cab.brake_pct > 0.5 {
            BrakeDown
        } else {
            IndependentDown
        };
        return format!(
            "Freno aplicado · {} para soltarlo con salida autorizada",
            key(release)
        );
    }
    if cab.engine_failure
        || session
            .state
            .electric
            .cars
            .iter()
            .any(|car| !car.main_power)
        || session
            .state
            .diesel
            .cars
            .iter()
            .any(|car| car.phase != openrailsrs_sim::diesel_operation::EnginePhase::Running)
    {
        return format!(
            "Sin tracción · {} para revisar el equipo",
            key(TractionControls)
        );
    }
    format!(
        "Regulador · {} subir · {} bajar",
        key(ThrottleUp),
        key(ThrottleDown)
    )
}

fn toggle_driving_hud(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<crate::player_settings::PlayerSettings>,
    mut visibility: ResMut<DrivingHudVisibility>,
) {
    if settings.just_pressed(&keys, crate::player_settings::PlayerAction::DrivingHud) {
        visibility.driving = !visibility.driving;
    }

    if settings.just_pressed(&keys, crate::player_settings::PlayerAction::DebugHud) {
        visibility.debug = !visibility.debug;
    }
}

pub fn service_instruction(session: &openrailsrs_sim::LiveDriveSession) -> String {
    use openrailsrs_sim::exterior::DoorState;
    let gp = &session.gameplay;
    if !gp.is_finished()
        && let Some(stop) = gp.missed_stops.last()
        && session.time_s() - stop.time_s < 15.0
    {
        return format!(
            "Omitida: {} · +{:.0} puntos\nContinuar hacia la próxima parada",
            stop.name, stop.penalty
        );
    }
    if let Some(instruction) = session.shunting_instruction() {
        return instruction;
    }
    if let Some(instruction) = session.operational_status() {
        return instruction;
    }
    match gp.phase {
        ServicePhase::Boarding
            if session.exterior.door == DoorState::Closed && gp.remaining_boarding_s() > 0.0 =>
        {
            "Q · abrir puertas para embarcar".into()
        }
        ServicePhase::Boarding if gp.remaining_boarding_s() > 0.0 => format!(
            "{} · pasajeros {:.0} s · horario {:.0} s",
            if gp.quick_station_practice {
                "Práctica"
            } else {
                "Embarque"
            },
            gp.remaining_boarding_s(),
            gp.remaining_schedule_s(session.time_s())
        ),
        ServicePhase::Boarding => format!(
            "Pasajeros listos · salida en {:.0} s · F10 práctica rápida",
            gp.remaining_schedule_s(session.time_s())
        ),
        ServicePhase::ReadyToDepart if session.exterior.door == DoorState::Closed => {
            "Salida autorizada".into()
        }
        ServicePhase::ReadyToDepart => "Q · cerrar puertas para salir".into(),
        ServicePhase::Completed => "Servicio completado · R reinicia".into(),
        ServicePhase::Failed => gp
            .failure
            .clone()
            .unwrap_or_else(|| "Servicio fallido · R reinicia".into()),
        ServicePhase::Approaching if session.next_stop_label().is_none() => {
            "Conducir hasta el destino".into()
        }
        ServicePhase::Approaching => "Detenerse en el punto de parada".into(),
    }
}

fn clock_label(seconds: f64) -> String {
    let seconds = seconds.floor().rem_euclid(86400.0) as u32;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn distance_label(metres: f64) -> String {
    if metres >= 1000.0 {
        format!("{:.2} km", metres / 1000.0)
    } else {
        format!("{metres:.0} m")
    }
}

fn monitor_distance_label(session: &openrailsrs_sim::LiveDriveSession) -> String {
    if session.gameplay.phase == ServicePhase::Completed {
        return "Destino alcanzado".into();
    }
    distance_label(session.distance_to_next_stop_m().unwrap_or_else(|| {
        (session.path_data.total_length_m() - session.head_chainage_m()).max(0.0)
    }))
}

fn monitor_schedule_label(
    session: &openrailsrs_sim::LiveDriveSession,
    start_clock_s: f64,
) -> String {
    session
        .gameplay
        .stop_targets
        .get(session.gameplay.next_stop_idx)
        .map(|stop| {
            format!(
                "Llegada prevista {}",
                clock_label(start_clock_s + stop.arrive_s)
            )
        })
        .unwrap_or_else(|| {
            if session.gameplay.phase == ServicePhase::Completed {
                "Fin del recorrido".into()
            } else {
                "Sin paradas programadas".into()
            }
        })
}

fn signal_label(aspect: SignalAspect) -> (&'static str, Color) {
    match aspect {
        SignalAspect::Clear => ("Vía libre", GOOD),
        SignalAspect::Caution => ("Precaución", CAUTION),
        SignalAspect::Stop => ("Alto", ALERT),
    }
}

fn update_driving_hud(
    live: Option<Res<LiveDrive>>,
    settings: Option<Res<crate::player_settings::PlayerSettings>>,
    visibility: Res<DrivingHudVisibility>,
    mut fields: Query<(&HudField, &mut Text, &mut TextColor)>,
    mut panels: Query<(&HudPanel, &mut Visibility), Without<crate::hud::HudRoot>>,
    mut debug: Query<&mut Visibility, (With<crate::hud::HudRoot>, Without<HudPanel>)>,
    time: Res<Time>,
    mut elapsed: Local<f32>,
    capture: Option<Res<crate::issue_report::PendingCapture>>,
) {
    if capture.is_some() {
        return;
    }
    *elapsed += time.delta_secs();
    if *elapsed < 0.05
        && !visibility.is_changed()
        && settings.as_ref().is_none_or(|s| !s.is_changed())
    {
        return;
    }
    *elapsed = 0.0;
    let Some(live) = live else { return };
    for (kind, mut shown) in &mut panels {
        let enabled = match kind {
            HudPanel::Driving => visibility.driving,
            HudPanel::Monitor => visibility.monitor,
        };
        shown.set_if_neq(if enabled {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    for mut shown in &mut debug {
        shown.set_if_neq(if visibility.debug {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    let session = &live.session;
    let cab = session.cab_telemetry();
    let door_key = settings
        .as_ref()
        .map(|s| s.key_label(crate::player_settings::PlayerAction::Doors))
        .unwrap_or_else(|| "Q".into());
    let unit = settings.as_ref().map_or("km/h", |s| s.speed_unit_label());
    let display_speed = |kmh| settings.as_ref().map_or(kmh, |s| s.display_speed_kmh(kmh));
    for (field, mut text, mut color) in &mut fields {
        let (content, tint) = match field {
            HudField::DrivingKeys | HudField::MonitorKeys => {
                use PlayerAction::*;
                if !settings.as_ref().is_some_and(|s| s.is_changed()) && !text.0.is_empty() {
                    continue;
                }
                let Some(keys) = settings.as_ref() else {
                    continue;
                };
                let key = |a| keys.key_label(a);
                let hint = if matches!(field, HudField::DrivingKeys) {
                    format!(
                        "{} conducción · {} ayuda · {} diagnóstico",
                        key(DrivingHud),
                        key(Help),
                        key(DebugHud)
                    )
                } else {
                    format!(
                        "{} vía · {} servicio · {} mapa",
                        key(TrackMonitor),
                        key(Notebook),
                        key(Map)
                    )
                };
                (hint, MUTED)
            }
            HudField::Status => (
                if live.paused {
                    "PAUSA".into()
                } else if session.speed_mul != 1.0 {
                    format!("CONDUCCIÓN · tiempo ×{:.2}", session.speed_mul)
                } else {
                    "CONDUCCIÓN".into()
                },
                if live.paused { CAUTION } else { MUTED },
            ),
            HudField::Speed => (
                format!("{:.1} {unit}", display_speed(cab.speed_kmh)),
                if cab.speed_kmh > cab.limit_kmh + 5.0 {
                    ALERT
                } else if cab.speed_kmh > cab.limit_kmh + 0.5 {
                    CAUTION
                } else {
                    TEXT
                },
            ),
            HudField::Limit => (
                format!("Límite  {:.0} {unit}", display_speed(cab.limit_kmh)),
                MUTED,
            ),
            HudField::Controls => {
                let direction = if cab.direction >= 0.75 {
                    "Adelante"
                } else if cab.direction <= 0.25 {
                    "Atrás"
                } else {
                    "Neutro"
                };
                let mut controls = format!(
                    "Regulador {:>3.0}% · {direction}\nFreno de tren {:>3.0}%",
                    cab.throttle_pct, cab.brake_pct
                );
                if let Some(reason) = session.braking_intervention() {
                    controls += &format!("\n{reason} · freno {:.0}%", session.state.brake * 100.0);
                }
                (
                    controls,
                    if session.braking_intervention().is_some() {
                        CAUTION
                    } else {
                        TEXT
                    },
                )
            }
            HudField::Brakes => (
                if cab.vacuum_brake {
                    format!(
                        "Vacío tubo {:>4.1} inHg\nVacío cil. {:>4.1} inHg",
                        cab.brake_pipe_bar / 0.03386389,
                        cab.brake_cyl_bar / 0.03386389
                    )
                } else {
                    format!(
                        "Tubería   {:>4.2} bar\nCilindro  {:>4.2} bar",
                        cab.brake_pipe_bar, cab.brake_cyl_bar
                    )
                },
                MUTED,
            ),
            HudField::Doors => {
                use openrailsrs_sim::exterior::DoorState;
                let (label, tint) = match session.exterior.door {
                    DoorState::Closed => ("Cerradas", TEXT),
                    DoorState::Opening => ("Abriendo", CAUTION),
                    DoorState::Open => ("Abiertas", CAUTION),
                    DoorState::Closing => ("Cerrando", CAUTION),
                };
                (format!("Puertas  {label}"), tint)
            }
            HudField::Lights => (
                format!(
                    "Faros {} · cabina {}\nLimpiaparabrisas {}",
                    match cab.headlights {
                        0 => "apagados",
                        1 => "bajos",
                        _ => "altos",
                    },
                    if cab.cab_light { "Sí" } else { "No" },
                    cab.wiper_mode.label(),
                ),
                MUTED,
            ),
            HudField::Adhesion => {
                let content = session
                    .state
                    .rail_adhesion
                    .as_ref()
                    .map_or_else(String::new, |r| {
                        format!(
                            "{} · agarre {:.0}%{}\nArena: {}",
                            r.weather.label(),
                            r.weather_factor
                                * session
                                    .state
                                    .surface_conditions
                                    .as_ref()
                                    .map_or(1., |s| s.grip_multiplier())
                                * 100.,
                            if cab.wheel_slip { " · PATINA" } else { "" },
                            r.sander_status()
                        )
                    });
                (
                    content,
                    if cab.wheel_slip {
                        ALERT
                    } else if cab.sander_on {
                        CAUTION
                    } else {
                        MUTED
                    },
                )
            }
            HudField::ElectricSupply => (
                session.electric_status().unwrap_or_default(),
                if session.state.electric.cars.iter().any(|c| !c.main_power) {
                    CAUTION
                } else {
                    TEXT
                },
            ),
            HudField::Clock => (
                format!("MONITOR DE VÍA   {}", clock_label(live.clock_time_s())),
                MUTED,
            ),
            HudField::TractionStatus => (
                session.traction_status().unwrap_or_default(),
                if session.state.boiler_state.as_ref().is_some_and(|b| {
                    b.low_water_failure || b.tender_water_kg <= 0. || b.coal_kg <= 0.
                }) || session.state.diesel.cars.iter().any(|c| {
                    c.phase != openrailsrs_sim::diesel_operation::EnginePhase::Running
                        || c.fuel_l <= 0.
                }) {
                    CAUTION
                } else {
                    TEXT
                },
            ),
            HudField::Station => (
                session
                    .next_stop_label()
                    .unwrap_or(&session.gameplay.destination)
                    .to_string(),
                TEXT,
            ),
            HudField::Distance => (monitor_distance_label(session), TEXT),
            HudField::Signal => session
                .next_signal_ahead()
                .map(|(distance, aspect)| {
                    let (label, color) = signal_label(aspect);
                    (format!("● {label} · {}", distance_label(distance)), color)
                })
                .unwrap_or_else(|| ("Señal  —".into(), MUTED)),
            HudField::Schedule => (monitor_schedule_label(session, live.start_clock_s), MUTED),
            HudField::Progress => (
                format!(
                    "Paradas {}/{} · omitidas {} · recorrido {:.0}%",
                    session.gameplay.passed_stops.len(),
                    session.gameplay.stop_targets.len(),
                    session.gameplay.missed_stops.len(),
                    session.route_progress() * 100.0
                ),
                MUTED,
            ),
            HudField::Instruction => (
                {
                    let mut instruction =
                        service_instruction(session).replace("Q ·", &format!("{door_key} ·"));
                    if let Some(settings) = &settings {
                        instruction = instruction
                            .replace(
                                "F10 práctica",
                                &format!("{} práctica", settings.key_label(PlayerAction::Settings)),
                            )
                            .replace(
                                "R reinicia",
                                &format!("{} reinicia", settings.key_label(PlayerAction::Reset)),
                            );
                        if session.state.odometer_m < 1.0
                            && !live.paused
                            && !crate::live::autodrive_enabled()
                            && (instruction == "Salida autorizada"
                                || instruction == "Conducir hasta el destino")
                        {
                            instruction += &format!("\n{}", cab_hint(session, settings));
                        }
                    }
                    instruction
                },
                match session.gameplay.phase {
                    ServicePhase::Completed | ServicePhase::ReadyToDepart => GOOD,
                    ServicePhase::Failed => ALERT,
                    _ => TEXT,
                },
            ),
        };
        if text.0 != content {
            text.0 = content;
        }
        color.set_if_neq(TextColor(tint));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_hud_recreation_reuses_one_bundled_font_asset() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.init_resource::<Assets<Font>>();
        world
            .resource_mut::<Assets<Font>>()
            .insert(
                bevy::asset::AssetId::<Font>::default(),
                Font::from_bytes(include_bytes!("../assets/fonts/DejaVuSansMono.ttf").to_vec()),
            )
            .unwrap();
        for _ in 0..5 {
            world.run_system_once(spawn_driving_hud).unwrap();
            assert_eq!(world.resource::<Assets<Font>>().len(), 1);
            for font in world.query::<&TextFont>().iter(&world) {
                assert_eq!(font.font, bevy::text::FontSource::Handle(Handle::default()));
            }
            let roots: Vec<_> = world
                .query_filtered::<Entity, With<crate::player_ui::ScreenHud>>()
                .iter(&world)
                .collect();
            for root in roots {
                world.despawn(root);
            }
        }
    }

    #[test]
    fn bug_capture_keeps_panel_backgrounds_hidden_until_restoration() {
        let mut app = App::new();
        app.insert_resource(
            LiveDrive::from_scenario_path(&crate::test_harness::smoke_scenario_path()).unwrap(),
        )
        .insert_resource(Time::<()>::default())
        .insert_resource(DrivingHudVisibility::default())
        .insert_resource(crate::player_settings::PlayerSettings::default())
        .insert_resource(crate::issue_report::PendingCapture::new(
            "unused.png".into(),
        ))
        .add_systems(Update, update_driving_hud);
        let panel = app
            .world_mut()
            .spawn((HudPanel::Driving, Visibility::Hidden))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<Visibility>(panel),
            Some(&Visibility::Hidden)
        );
        app.world_mut()
            .remove_resource::<crate::issue_report::PendingCapture>();
        app.world_mut()
            .resource_mut::<DrivingHudVisibility>()
            .driving = true;
        app.update();
        assert_eq!(
            app.world().get::<Visibility>(panel),
            Some(&Visibility::Inherited)
        );
    }

    #[test]
    fn activity_without_scheduled_stops_only_announces_arrival_when_completed() {
        let mut live =
            LiveDrive::from_scenario_path(&crate::test_harness::smoke_scenario_path()).unwrap();
        let session = &mut live.session;
        session.gameplay.stop_targets.clear();
        session.gameplay.next_stop_idx = 0;
        session.gameplay.phase = ServicePhase::Approaching;
        assert_ne!(monitor_distance_label(session), "Destino alcanzado");
        assert_eq!(
            monitor_schedule_label(session, 0.0),
            "Sin paradas programadas"
        );
        assert_eq!(service_instruction(session), "Conducir hasta el destino");
        session.gameplay.phase = ServicePhase::Completed;
        assert_eq!(monitor_distance_label(session), "Destino alcanzado");
        assert_eq!(monitor_schedule_label(session, 0.0), "Fin del recorrido");
    }

    #[test]
    fn cab_guide_uses_rebound_keys_and_preserves_service_state() {
        let mut live =
            LiveDrive::from_scenario_path(&crate::test_harness::smoke_scenario_path()).unwrap();
        let mut settings = PlayerSettings::default();
        settings.rebind(PlayerAction::Reset, KeyCode::KeyY).unwrap();
        let session = &mut live.session;
        session.gameplay.phase = ServicePhase::Completed;
        let before = session.cab_telemetry();
        assert_eq!(cab_hint(session, &settings), "Y · reiniciar el recorrido");
        assert_eq!(before, session.cab_telemetry());
        session.gameplay.phase = ServicePhase::Approaching;
        session.state.brake_system.emergency = true;
        assert!(cab_hint(session, &settings).contains("Emergencia activa"));
    }

    #[test]
    fn clock_wraps_at_midnight_without_resetting_elapsed_service_time() {
        assert_eq!(clock_label(35700.0 + 390.0), "10:01:30");
        assert_eq!(clock_label(86401.0), "00:00:01");
    }

    #[test]
    fn signal_status_is_translated_and_keeps_the_safety_color() {
        assert_eq!(signal_label(SignalAspect::Stop), ("Alto", ALERT));
        assert_eq!(signal_label(SignalAspect::Caution), ("Precaución", CAUTION));
        assert_eq!(signal_label(SignalAspect::Clear), ("Vía libre", GOOD));
    }
}
