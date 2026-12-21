//! Persisted player preferences and a single, validated key map.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FogQuality {
    #[default]
    Auto,
    Distance,
    Volumetric32,
    Volumetric64,
}
impl FogQuality {
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Distance,
            Self::Distance => Self::Volumetric32,
            Self::Volumetric32 => Self::Volumetric64,
            Self::Volumetric64 => Self::Auto,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automática · haces con niebla",
            Self::Distance => "Atmosférica (liviana)",
            Self::Volumetric32 => "Volumétrica · 32 pasos",
            Self::Volumetric64 => "Volumétrica · 64 pasos",
        }
    }
    pub fn steps(self) -> Option<u32> {
        match self {
            Self::Auto => Some(32),
            Self::Distance => None,
            Self::Volumetric32 => Some(32),
            Self::Volumetric64 => Some(64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerAction {
    ThrottleUp,
    ThrottleDown,
    BrakeUp,
    BrakeDown,
    Forward,
    Reverse,
    Neutral,
    Horn,
    Wiper,
    Headlights,
    CabLight,
    Pantograph,
    CircuitBreaker,
    DieselEngine,
    GearUp,
    GearDown,
    Sander,
    TractionControls,
    Doors,
    NextCab,
    Emergency,
    IndependentUp,
    IndependentDown,
    EmergencyReset,
    Pause,
    Reset,
    Faster,
    Slower,
    TrackMonitor,
    DrivingHud,
    SpeedUnits,
    Help,
    Notebook,
    AdvancedHud,
    Formation,
    Map,
    Settings,
    OrbitCamera,
    FlyCamera,
    DriverCamera,
    ExteriorCamera,
    OrbitView,
    CabPanel,
    DebugHud,
}

impl PlayerAction {
    pub const ALL: [Self; 44] = [
        Self::ThrottleUp,
        Self::ThrottleDown,
        Self::BrakeUp,
        Self::BrakeDown,
        Self::Forward,
        Self::Reverse,
        Self::Neutral,
        Self::Horn,
        Self::Wiper,
        Self::Headlights,
        Self::CabLight,
        Self::Pantograph,
        Self::CircuitBreaker,
        Self::DieselEngine,
        Self::GearUp,
        Self::GearDown,
        Self::Sander,
        Self::TractionControls,
        Self::Doors,
        Self::NextCab,
        Self::Emergency,
        Self::IndependentUp,
        Self::IndependentDown,
        Self::EmergencyReset,
        Self::Pause,
        Self::Reset,
        Self::Faster,
        Self::Slower,
        Self::TrackMonitor,
        Self::DrivingHud,
        Self::SpeedUnits,
        Self::Help,
        Self::Notebook,
        Self::AdvancedHud,
        Self::Formation,
        Self::Map,
        Self::Settings,
        Self::OrbitCamera,
        Self::FlyCamera,
        Self::DriverCamera,
        Self::ExteriorCamera,
        Self::OrbitView,
        Self::CabPanel,
        Self::DebugHud,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::ThrottleUp => "Subir regulador",
            Self::ThrottleDown => "Bajar regulador",
            Self::BrakeUp => "Aplicar freno",
            Self::BrakeDown => "Soltar freno",
            Self::Forward => "Inversor: un paso hacia adelante",
            Self::Reverse => "Inversor: un paso hacia atrás",
            Self::Neutral => "Inversor neutro",
            Self::Horn => "Bocina",
            Self::Wiper => "Limpiaparabrisas",
            Self::Headlights => "Faros: apagados / bajos / altos",
            Self::CabLight => "Luz de cabina",
            Self::Pantograph => "Subir / bajar pantógrafo",
            Self::CircuitBreaker => "Abrir / cerrar disyuntor",
            Self::DieselEngine => "Arrancar / detener motor diésel",
            Self::GearUp => "Subir marcha de la caja",
            Self::GearDown => "Bajar marcha / neutro de la caja",
            Self::Sander => "Activar / desactivar arenado",
            Self::TractionControls => "Controles de vapor y diésel",
            Self::Doors => "Puertas",
            Self::NextCab => "Cambiar puesto de conducción (detenido y neutro)",
            Self::Emergency => "Emergencia",
            Self::IndependentUp => "Aplicar freno independiente",
            Self::IndependentDown => "Soltar freno independiente",
            Self::EmergencyReset => "Rearmar emergencia (detenido)",
            Self::Pause => "Pausar / continuar",
            Self::Reset => "Reiniciar servicio",
            Self::Faster => "Acelerar tiempo",
            Self::Slower => "Reducir tiempo",
            Self::TrackMonitor => "Monitor de vía",
            Self::DrivingHud => "HUD de conducción",
            Self::SpeedUnits => "Velocidad: km/h / mph",
            Self::Help => "Ayuda",
            Self::Notebook => "Libreta del servicio",
            Self::AdvancedHud => "HUD avanzado",
            Self::Formation => "Operaciones de formación",
            Self::Map => "Mapa / despachador",
            Self::Settings => "Ajustes",
            Self::OrbitCamera => "Cámara orbital",
            Self::FlyCamera => "Cámara libre",
            Self::DriverCamera => "Cabina (Alt cambia 2D/3D)",
            Self::ExteriorCamera => "Vista exterior",
            Self::OrbitView => "Seguir en órbita",
            Self::CabPanel => "Panel digital de cabina",
            Self::DebugHud => "Diagnóstico",
        }
    }
    fn default_key(self) -> KeyCode {
        match self {
            Self::ThrottleUp => KeyCode::KeyD,
            Self::ThrottleDown => KeyCode::KeyA,
            Self::BrakeUp => KeyCode::Quote,
            Self::BrakeDown => KeyCode::Semicolon,
            Self::Forward => KeyCode::KeyW,
            Self::Reverse => KeyCode::KeyS,
            Self::Neutral => KeyCode::Backslash,
            Self::Horn => KeyCode::Space,
            Self::Wiper => KeyCode::KeyV,
            Self::Headlights => KeyCode::KeyH,
            Self::CabLight => KeyCode::KeyI,
            Self::Pantograph => KeyCode::KeyO,
            Self::CircuitBreaker => KeyCode::KeyJ,
            Self::DieselEngine => KeyCode::KeyK,
            Self::GearUp => KeyCode::KeyE,
            Self::GearDown => KeyCode::KeyZ,
            Self::Sander => KeyCode::KeyX,
            Self::TractionControls => KeyCode::KeyB,
            Self::Doors => KeyCode::KeyQ,
            Self::NextCab => KeyCode::KeyL,
            Self::Emergency => KeyCode::Backspace,
            Self::IndependentUp => KeyCode::BracketRight,
            Self::IndependentDown => KeyCode::BracketLeft,
            Self::EmergencyReset => KeyCode::KeyN,
            Self::Pause => KeyCode::KeyP,
            Self::Reset => KeyCode::KeyR,
            Self::Faster => KeyCode::Equal,
            Self::Slower => KeyCode::Minus,
            Self::TrackMonitor => KeyCode::F4,
            Self::DrivingHud => KeyCode::F5,
            Self::SpeedUnits => KeyCode::KeyU,
            Self::Help => KeyCode::F6,
            Self::Notebook => KeyCode::F7,
            Self::AdvancedHud => KeyCode::F8,
            Self::Formation => KeyCode::F9,
            Self::Map => KeyCode::KeyM,
            Self::Settings => KeyCode::F10,
            Self::OrbitCamera => KeyCode::F1,
            Self::FlyCamera => KeyCode::F2,
            Self::DriverCamera => KeyCode::Digit1,
            Self::ExteriorCamera => KeyCode::Digit2,
            Self::OrbitView => KeyCode::Digit3,
            Self::CabPanel => KeyCode::KeyC,
            Self::DebugHud => KeyCode::F3,
        }
    }
}

#[derive(Resource, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerSettings {
    pub journey_setup: crate::journey_setup::JourneySetup,
    pub braking_coach: bool,
    pub view_distance_m: f32,
    pub projected_lod: bool,
    pub quality_limits: crate::adaptive_graphics::QualityLimits,
    pub light_budget: usize,
    pub lod_pixels_cab: f32,
    pub lod_pixels_exterior: f32,
    pub cab_fov_deg: f32,
    pub shadows: bool,
    pub improved_transparency: bool,
    pub automatic_cant: bool,
    pub fog: bool,
    pub fog_quality: FogQuality,
    pub weather_execution: crate::weather_execution::WeatherExecution,
    pub weather_profile: crate::weather_state::WeatherProfile,
    pub weather_seed: u32,
    pub weather_track: openrailsrs_scenarios::weather_track::WeatherTrack,
    pub animated_water: bool,
    pub water_quality: crate::water::WaterQuality,
    pub contact_shadow_quality: u8,
    pub water_flows: BTreeMap<String, crate::water::WaterFlow>,
    pub vehicle_profiles: BTreeMap<String, openrailsrs_core::vehicle_profile::VehicleProfile>,
    pub weather_pace: crate::weather_journey::WeatherPace,
    pub weather_quality: crate::weather_execution::WeatherQuality,
    pub weather_particle_budget: usize,
    pub train_effects_enabled: bool,
    pub scenery_profile: crate::enhanced_scenery::SceneryProfile,
    pub scenery_quality: crate::enhanced_scenery::SceneryQuality,
    pub train_effect_execution: crate::weather_execution::WeatherExecution,
    pub train_motion: crate::train_motion::MotionLevel,
    pub head_motion: f32,
    pub desk_motion: f32,
    pub tunnel_exposure_ev: f32,
    pub renderer: crate::weather_execution::RendererSelection,
    pub environment: crate::environment::EnvironmentSelection,
    pub lightning: bool,
    pub ambient_temperature_c: Option<f32>,
    pub sky_date: String,
    pub ui_scale: f32,
    pub mph: bool,
    pub audio_enabled: bool,
    pub audio_volume: f32,
    pub audio_mix: openrailsrs_audio::mix::SoundMix,
    /// Short boarding and no booked-departure wait; distinct from normal service.
    pub quick_station_practice: bool,
    /// Missed stations normally incur a penalty; strict mode ends the activity.
    pub strict_service: bool,
    /// Conventional stock is driven manually unless the player requests this aid.
    pub traffic_brake_assistance: bool,
    /// Stable choice identities; incomplete content can also be a favorite.
    pub library_favorites: BTreeSet<String>,
    pub cab_profiles: BTreeMap<String, crate::cab_profile::CabProfile>,
    pub shared_installations: Vec<PathBuf>,
    pub gamepad: crate::gamepad_controls::GamepadPreferences,
    pub keys: BTreeMap<PlayerAction, String>,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            journey_setup: Default::default(),
            braking_coach: false,
            view_distance_m: 2000.0,
            projected_lod: true,
            quality_limits: default(),
            light_budget: 40,
            lod_pixels_cab: 96.,
            lod_pixels_exterior: 72.,
            cab_fov_deg: 60.0,
            shadows: true,
            improved_transparency: true,
            automatic_cant: true,
            fog: true,
            fog_quality: FogQuality::Auto,
            weather_execution: crate::weather_execution::WeatherExecution::Auto,
            weather_profile: default(),
            weather_seed: 1,
            weather_track: default(),
            animated_water: true,
            water_quality: default(),
            water_flows: default(),
            vehicle_profiles: default(),
            contact_shadow_quality: 1,
            weather_pace: default(),
            weather_quality: default(),
            weather_particle_budget: 8192,
            train_effects_enabled: true,
            scenery_profile: default(),
            scenery_quality: default(),
            train_effect_execution: crate::weather_execution::WeatherExecution::Auto,
            train_motion: crate::train_motion::MotionLevel::Soft,
            head_motion: 0.5,
            desk_motion: 0.25,
            tunnel_exposure_ev: 1.5,
            renderer: crate::weather_execution::RendererSelection::Auto,
            environment: default(),
            lightning: true,
            ambient_temperature_c: None,
            sky_date: "2026-10-11".into(),
            ui_scale: 1.0,
            mph: false,
            audio_enabled: true,
            audio_volume: 0.4,
            audio_mix: default(),
            quick_station_practice: false,
            strict_service: false,
            traffic_brake_assistance: false,
            library_favorites: BTreeSet::new(),
            cab_profiles: BTreeMap::new(),
            shared_installations: vec![],
            gamepad: default(),
            keys: PlayerAction::ALL
                .into_iter()
                .map(|a| (a, format!("{:?}", a.default_key())))
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifficultyProfile {
    Guided,
    Practice,
    Timetable,
    Strict,
}
impl DifficultyProfile {
    pub const ALL: [Self; 4] = [Self::Guided, Self::Practice, Self::Timetable, Self::Strict];
    pub fn label(self) -> &'static str {
        match self {
            Self::Guided => "Guiado",
            Self::Practice => "Práctica",
            Self::Timetable => "Horario normal",
            Self::Strict => "Actividad estricta",
        }
    }
    pub fn apply(self, s: &mut PlayerSettings) {
        s.quick_station_practice = matches!(self, Self::Guided | Self::Practice);
        s.traffic_brake_assistance = self == Self::Guided;
        s.strict_service = self == Self::Strict;
    }
    pub fn selected(s: &PlayerSettings) -> Option<Self> {
        Self::ALL.into_iter().find(|p| {
            let mut candidate = s.clone();
            p.apply(&mut candidate);
            (
                candidate.quick_station_practice,
                candidate.traffic_brake_assistance,
                candidate.strict_service,
            ) == (
                s.quick_station_practice,
                s.traffic_brake_assistance,
                s.strict_service,
            )
        })
    }
}

impl PlayerSettings {
    pub fn toggle_speed_units(&mut self) {
        self.mph = !self.mph;
    }
    pub fn speed_unit_label(&self) -> &'static str {
        if self.mph { "mph" } else { "km/h" }
    }
    pub fn display_speed_kmh(&self, kmh: f64) -> f64 {
        if self.mph { kmh / 1.609344 } else { kmh }
    }
    pub fn display_speed_mps(&self, mps: f64) -> f64 {
        self.display_speed_kmh(mps * 3.6)
    }
    pub fn key(&self, action: PlayerAction) -> KeyCode {
        self.keys
            .get(&action)
            .and_then(|s| parse_key(s))
            .unwrap_or_else(|| action.default_key())
    }
    pub fn just_pressed(&self, keys: &ButtonInput<KeyCode>, action: PlayerAction) -> bool {
        keys.just_pressed(self.key(action))
    }
    pub fn key_label(&self, action: PlayerAction) -> String {
        key_label(self.key(action))
    }
    pub fn rebind(&mut self, action: PlayerAction, key: KeyCode) -> Result<(), String> {
        if parse_key(&format!("{key:?}")).is_none() || reserved_key(key) {
            return Err("Tecla reservada para navegación, cámara o edición".into());
        }
        if let Some(other) = PlayerAction::ALL
            .into_iter()
            .find(|a| *a != action && self.key(*a) == key)
        {
            return Err(format!("{} ya usa {}", other.label(), key_label(key)));
        }
        self.keys.insert(action, format!("{key:?}"));
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.shared_installations.len() > 8
            || self
                .shared_installations
                .iter()
                .any(|p| !p.is_absolute() || p.to_string_lossy().len() > 4096)
        {
            return Err("Instalaciones compartidas inválidas".into());
        }
        if !self.gamepad.valid() {
            return Err("Perfil de mando inválido".into());
        }
        if !self.quality_limits.valid() {
            return Err("Límites de calidad inválidos".into());
        }
        if !(4..=64).contains(&self.light_budget) {
            return Err("El presupuesto de luces debe ser de 4 a 64".into());
        }
        if ![self.lod_pixels_cab, self.lod_pixels_exterior]
            .iter()
            .all(|p| p.is_finite() && (24. ..=512.).contains(p))
        {
            return Err("Umbral de LOD inválido".into());
        }
        if self.vehicle_profiles.len() > 256
            || self
                .vehicle_profiles
                .iter()
                .any(|(key, p)| !p.valid() || key != &p.source_sha256)
        {
            return Err("Perfiles de vehículos inválidos".into());
        }
        if !self.journey_setup.valid() {
            return Err("Preparación de partida inválida".into());
        }
        if !self.weather_track.valid() {
            return Err("Perfil meteorológico inválido".into());
        }
        if self.contact_shadow_quality > 2 {
            return Err("Detalle de sombras de contacto inválido".into());
        }
        if self.water_flows.len() > 4096
            || self
                .water_flows
                .iter()
                .any(|(k, v)| k.len() > 4096 || !v.valid())
        {
            return Err("Corrientes de agua inválidas".into());
        }
        if self
            .sky_date
            .parse::<jiff::civil::Date>()
            .ok()
            .is_none_or(|d| !(1900..=2100).contains(&d.year()))
            || !self.view_distance_m.is_finite()
            || !(500.0..=4000.0).contains(&self.view_distance_m)
            || !self.cab_fov_deg.is_finite()
            || !(35.0..=90.0).contains(&self.cab_fov_deg)
            || !self.ui_scale.is_finite()
            || !(0.8..=1.5).contains(&self.ui_scale)
            || !self.audio_volume.is_finite()
            || !(0.0..=1.0).contains(&self.audio_volume)
            || self
                .ambient_temperature_c
                .is_some_and(|x| !x.is_finite() || !(-45.0..=45.0).contains(&x))
            || !self.audio_mix.valid()
            || !(128..=8192).contains(&self.weather_particle_budget)
        {
            return Err("Ajustes gráficos fuera del rango permitido".into());
        }
        if [self.head_motion, self.desk_motion]
            .iter()
            .any(|x| !x.is_finite() || !(0.0..=1.0).contains(x))
            || !self.tunnel_exposure_ev.is_finite()
            || !(0.0..=3.0).contains(&self.tunnel_exposure_ev)
        {
            return Err("Movimiento o exposición fuera del rango permitido".into());
        }
        if self.cab_profiles.values().any(|p| {
            !p.seat_height_m.is_finite()
                || !(-0.4..=0.4).contains(&p.seat_height_m)
                || !p.seat_back_m.is_finite()
                || !(-0.4..=0.4).contains(&p.seat_back_m)
                || !p.look_yaw.is_finite()
                || p.look_yaw.abs() > std::f32::consts::PI
                || !p.look_pitch.is_finite()
                || p.look_pitch.abs() > 1.4
                || [p.instrument_light, p.console_light, p.interior_light]
                    .iter()
                    .any(|x| !x.is_finite() || !(0.0..=1.0).contains(x))
                || !p.wipe_scale.is_finite()
                || !(0.6..=1.4).contains(&p.wipe_scale)
        }) {
            return Err("Ajustes de cabina fuera del rango permitido".into());
        }
        let mut used = BTreeMap::new();
        for action in PlayerAction::ALL {
            let name = self
                .keys
                .get(&action)
                .ok_or("Falta una asignación de controles")?;
            let key = parse_key(name).ok_or("Tecla desconocida")?;
            if reserved_key(key) || used.insert(name, action).is_some() {
                return Err("Controles repetidos o reservados".into());
            }
        }
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let mut s: Self = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        // Upgrade old preference files without losing the user's key assignments.
        for action in PlayerAction::ALL {
            if s.keys.contains_key(&action) {
                continue;
            }
            let preferred = format!("{:?}", action.default_key());
            let key = std::iter::once(preferred)
                .chain(('A'..='Z').map(|c| format!("Key{c}")))
                .find(|name| {
                    !s.keys.values().any(|used| used == name)
                        && parse_key(name).is_some_and(|key| !reserved_key(key))
                })
                .ok_or("No queda una tecla libre para el control nuevo")?;
            s.keys.insert(action, key);
        }
        s.validate()?;
        Ok(s)
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        atomic_write(
            path,
            &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
    }
}

/// Fixed navigation remains exclusive even after rebinding driving commands.
fn reserved_key(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::Escape
            | KeyCode::Enter
            | KeyCode::Tab
            | KeyCode::Delete
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::ArrowUp
            | KeyCode::ArrowDown
            | KeyCode::ArrowLeft
            | KeyCode::ArrowRight
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::Comma
            | KeyCode::Period
            | KeyCode::KeyF
            | KeyCode::KeyG
            | KeyCode::KeyT
            | KeyCode::Pause
            | KeyCode::Digit5
            | KeyCode::Digit8
            | KeyCode::F11
            | KeyCode::F12
    )
}

pub fn parse_key(s: &str) -> Option<KeyCode> {
    // String representation deliberately avoids enabling serde for the entire engine.
    Some(match s {
        "KeyA" => KeyCode::KeyA,
        "KeyB" => KeyCode::KeyB,
        "KeyC" => KeyCode::KeyC,
        "KeyD" => KeyCode::KeyD,
        "KeyE" => KeyCode::KeyE,
        "KeyF" => KeyCode::KeyF,
        "KeyG" => KeyCode::KeyG,
        "KeyH" => KeyCode::KeyH,
        "KeyI" => KeyCode::KeyI,
        "KeyJ" => KeyCode::KeyJ,
        "KeyK" => KeyCode::KeyK,
        "KeyL" => KeyCode::KeyL,
        "KeyM" => KeyCode::KeyM,
        "KeyN" => KeyCode::KeyN,
        "KeyO" => KeyCode::KeyO,
        "KeyP" => KeyCode::KeyP,
        "KeyQ" => KeyCode::KeyQ,
        "KeyR" => KeyCode::KeyR,
        "KeyS" => KeyCode::KeyS,
        "KeyT" => KeyCode::KeyT,
        "KeyU" => KeyCode::KeyU,
        "KeyV" => KeyCode::KeyV,
        "KeyW" => KeyCode::KeyW,
        "KeyX" => KeyCode::KeyX,
        "KeyY" => KeyCode::KeyY,
        "KeyZ" => KeyCode::KeyZ,
        "Digit0" => KeyCode::Digit0,
        "Digit1" => KeyCode::Digit1,
        "Digit2" => KeyCode::Digit2,
        "Digit3" => KeyCode::Digit3,
        "Digit4" => KeyCode::Digit4,
        "Digit6" => KeyCode::Digit6,
        "Digit7" => KeyCode::Digit7,
        "Digit9" => KeyCode::Digit9,
        "F1" => KeyCode::F1,
        "F2" => KeyCode::F2,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "F10" => KeyCode::F10,
        "Space" => KeyCode::Space,
        "Pause" => KeyCode::Pause,
        "Quote" => KeyCode::Quote,
        "Semicolon" => KeyCode::Semicolon,
        "Backslash" => KeyCode::Backslash,
        "BracketLeft" => KeyCode::BracketLeft,
        "BracketRight" => KeyCode::BracketRight,
        "Backspace" => KeyCode::Backspace,
        "Equal" => KeyCode::Equal,
        "Minus" => KeyCode::Minus,
        _ => return None,
    })
}

pub fn key_label(key: KeyCode) -> String {
    match key {
        KeyCode::BracketLeft => "[".into(),
        KeyCode::BracketRight => "]".into(),
        KeyCode::Space => "Espacio".into(),
        KeyCode::Pause => "Pause".into(),
        KeyCode::Backspace => "Retroceso".into(),
        KeyCode::Quote => "'".into(),
        KeyCode::Semicolon => ";".into(),
        KeyCode::Backslash => "\\".into(),
        KeyCode::Equal => "+".into(),
        KeyCode::Minus => "−".into(),
        _ => format!("{key:?}")
            .trim_start_matches("Key")
            .trim_start_matches("Digit")
            .to_string(),
    }
}

pub fn player_data_dir() -> PathBuf {
    static MIGRATION: std::sync::Once = std::sync::Once::new();
    let directory = openrailsrs_content::data_dir();
    MIGRATION.call_once(|| {
        openrailsrs_content::migrate_player_files(
            &directory,
            &openrailsrs_content::legacy_data_dirs(),
        )
    });
    directory
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("Archivo sin directorio")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .ok_or("Archivo sin nombre")?
            .to_string_lossy(),
        std::process::id()
    ));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| e.to_string())?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, path).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controls_remain_exclusive_and_persist() {
        let mut s = PlayerSettings::default();
        s.validate().unwrap();
        assert!(s.rebind(PlayerAction::Doors, KeyCode::KeyW).is_err());
        assert!(s.rebind(PlayerAction::Doors, KeyCode::ArrowUp).is_err());
        assert!(s.rebind(PlayerAction::Doors, KeyCode::KeyZ).is_err());
        s.rebind(PlayerAction::Doors, KeyCode::KeyY).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        s.save(&path).unwrap();
        assert_eq!(
            PlayerSettings::load(&path)
                .unwrap()
                .key(PlayerAction::Doors),
            KeyCode::KeyY
        );
    }
    #[test]
    fn new_gear_commands_preserve_old_custom_keys_without_collisions() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let mut old = PlayerSettings::default();
        old.keys.remove(&PlayerAction::GearUp);
        old.keys.remove(&PlayerAction::GearDown);
        old.keys.insert(PlayerAction::Doors, "KeyZ".into());
        old.keys.insert(PlayerAction::Horn, "KeyE".into());
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let loaded = PlayerSettings::load(&path).unwrap();
        loaded.validate().unwrap();
        assert_eq!(loaded.key(PlayerAction::Doors), KeyCode::KeyZ);
        assert_eq!(loaded.key(PlayerAction::Horn), KeyCode::KeyE);
        assert_ne!(loaded.key(PlayerAction::GearDown), KeyCode::KeyZ);
        assert_ne!(loaded.key(PlayerAction::GearUp), KeyCode::KeyE);
    }
    #[test]
    fn plume_execution_upgrades_old_settings_and_saves_separately_from_weather() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let mut old = serde_json::to_value(PlayerSettings::default()).unwrap();
        old.as_object_mut()
            .unwrap()
            .remove("train_effect_execution");
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let mut settings = PlayerSettings::load(&path).unwrap();
        assert_eq!(
            settings.train_effect_execution,
            crate::weather_execution::WeatherExecution::Auto
        );
        settings.train_effect_execution = crate::weather_execution::WeatherExecution::Cpu;
        settings.weather_execution = crate::weather_execution::WeatherExecution::Gpu;
        settings.save(&path).unwrap();
        let restored = PlayerSettings::load(&path).unwrap();
        assert_eq!(
            restored.train_effect_execution,
            crate::weather_execution::WeatherExecution::Cpu
        );
        assert_eq!(
            restored.weather_execution,
            crate::weather_execution::WeatherExecution::Gpu
        );
    }
    #[test]
    fn adding_lights_preserves_legacy_custom_controls_without_collisions() {
        let mut old = PlayerSettings::default();
        old.keys.remove(&PlayerAction::Headlights);
        old.keys.remove(&PlayerAction::CabLight);
        old.keys.insert(PlayerAction::Doors, "KeyH".into());
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let upgraded = PlayerSettings::load(&path).unwrap();
        assert_eq!(upgraded.key(PlayerAction::Doors), KeyCode::KeyH);
        assert_ne!(upgraded.key(PlayerAction::Headlights), KeyCode::KeyH);
        upgraded.validate().unwrap();
    }
    #[test]
    fn adding_speed_units_preserves_legacy_u_binding_and_unit_preference() {
        let mut old = PlayerSettings::default();
        old.keys.remove(&PlayerAction::SpeedUnits);
        old.keys.insert(PlayerAction::Doors, "KeyU".into());
        old.mph = true;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let upgraded = PlayerSettings::load(&path).unwrap();
        assert_eq!(upgraded.key(PlayerAction::Doors), KeyCode::KeyU);
        assert_ne!(upgraded.key(PlayerAction::SpeedUnits), KeyCode::KeyU);
        assert!(upgraded.mph);
        upgraded.validate().unwrap();
        upgraded.save(&path).unwrap();
        let saved = PlayerSettings::load(&path).unwrap();
        assert!(saved.mph);
        assert_eq!(saved.keys, upgraded.keys);
    }

    #[test]
    fn plan30_difficulty_and_independent_audio_levels_persist_without_touching_graphics() {
        let mut settings = PlayerSettings::default();
        settings.audio_mix.gains = [0.1, 0.2, 0.3, 0.4, 0.5];
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        for profile in DifficultyProfile::ALL {
            profile.apply(&mut settings);
            assert_eq!(DifficultyProfile::selected(&settings), Some(profile));
            settings.save(&path).unwrap();
            let restored = PlayerSettings::load(&path).unwrap();
            assert_eq!(DifficultyProfile::selected(&restored), Some(profile));
            assert_eq!(restored.audio_mix.gains, settings.audio_mix.gains);
            assert_eq!(restored.view_distance_m, 2000.);
            let saved = crate::saved_game::SavedPlayerOptions::capture(&restored);
            let mut altered = restored.clone();
            altered.quick_station_practice = !altered.quick_station_practice;
            saved.apply(&mut altered);
            assert_eq!(DifficultyProfile::selected(&altered), Some(profile));
        }
        settings.quick_station_practice = true;
        settings.strict_service = true;
        settings.traffic_brake_assistance = false;
        assert!(DifficultyProfile::selected(&settings).is_none());
        settings.audio_mix.gains[0] = f32::NAN;
        assert!(settings.validate().is_err());
    }
}
