//! Player menus and railway tools built with retained Bevy UI.
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::{picking::hover::Hovered, ui::Pressed, ui_widgets::Button};
use openrailsrs_sim::{CarOperation, LiveDriveSession, ServicePhase};
use openrailsrs_track::{NodeKind, SignalAspect};

use crate::camera::{CameraFollowMode, DriverLookOffset, OrbitState};
use crate::live::LiveDrive;
use crate::player_launch::{
    ActivePlayerContent, PlayerLaunchMenu, PlayerLaunchQueue, PlayerWeather, cycle,
};
use crate::player_settings::{PlayerAction, PlayerSettings, player_data_dir};
use crate::route_bootstrap::ViewerAppState;
use crate::saved_game::{SavedCamera, SavedGame, slot_path};
use crate::weather_journey::WeatherMode;
use crate::weather_state::WeatherProfile;

mod campaigns;
mod choices;
mod formation_editor;
mod launcher;
mod library;
mod menu_country;
mod operational_yards;
mod physical_train;
mod previews;
mod recommendations;
mod service_editor;
mod study;
mod train_selection;
mod vehicle_profiles;
mod weather_editor;
use choices::{ChoiceKind, ChoiceSearch, choice_keys};
use launcher::{LibraryTab, NewGameStep, SettingsTab};

const BG: Color = Color::srgb(0.045, 0.065, 0.095);
const FIELD: Color = Color::srgb(0.10, 0.15, 0.21);
const TEXT: Color = Color::srgb(0.93, 0.95, 0.98);
const MUTED: Color = Color::srgb(0.66, 0.74, 0.83);
const ACCENT: Color = Color::srgb(0.32, 0.78, 0.94);
const GOOD: Color = Color::srgb(0.32, 0.9, 0.55);
const BAD: Color = Color::srgb(1.0, 0.37, 0.32);
const CAUTION: Color = Color::srgb(1.0, 0.77, 0.23);
const ADVANCED_PAGES: [&str; 10] = [
    "General",
    "Formación",
    "Locomotora",
    "Potencia distribuida",
    "Alimentación",
    "Frenos",
    "Fuerzas",
    "Despachador",
    "Clima",
    "Diagnóstico",
];

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct EnvironmentControls;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct UiPointerCaptureSet;

pub struct PlayerUiPlugin;
impl Plugin for PlayerUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlayerUiState>()
            .init_resource::<crate::player_study::PlayerStudy>()
            .init_resource::<crate::library_tools::LibraryTools>()
            .init_resource::<crate::issue_report::Reports>()
            .init_resource::<PlayerSettings>()
            .init_resource::<crate::service_builder::ServiceBuilder>()
            .init_resource::<crate::campaign_play::CampaignPlay>()
            .init_resource::<crate::incident_recording::IncidentRecording>()
            .add_systems(Update, crate::incident_recording::poll)
            .add_systems(
                OnEnter(ViewerAppState::Menu),
                crate::campaign_play::enter.after(enter_menu),
            )
            .add_systems(
                Update,
                crate::campaign_play::update
                    .after(crate::live::enable_live_defaults)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .init_resource::<crate::formation_builder::FormationBuilder>()
            .init_resource::<crate::building_windows::WindowSchedules>()
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                crate::building_windows::prepare,
            )
            .add_systems(
                Update,
                crate::building_windows::update
                    .after(crate::world::update_world_scenery_lod)
                    .run_if(crate::live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .init_resource::<crate::train_presentation::TrainPresentation>()
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                crate::train_presentation::prepare,
            )
            .add_systems(
                PostUpdate,
                crate::train_presentation::update
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(crate::live::live_mode_active)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .init_resource::<crate::gamepad_controls::AnalogControls>()
            .add_systems(
                PreUpdate,
                crate::gamepad_controls::configure.before(bevy::input::InputSystems),
            )
            .add_systems(
                Update,
                crate::gamepad_controls::update
                    .after(crate::live::live_driver_input)
                    .run_if(crate::multiplayer::standalone_controls),
            )
            .init_resource::<crate::adaptive_graphics::AdaptiveGraphics>()
            .add_systems(Update, crate::adaptive_graphics::update)
            .init_resource::<crate::save_history::SaveHistory>()
            .init_resource::<PlayerLaunchMenu>()
            .init_resource::<previews::Previews>()
            .init_resource::<crate::save_history::SaveHistory>()
            .init_resource::<crate::official_content::OfficialContent>()
            .init_resource::<bevy_clipboard::Clipboard>()
            .init_resource::<PlayerLaunchQueue>()
            .init_resource::<ActivePlayerContent>()
            .init_resource::<UiPointerCapture>()
            .add_systems(Startup, (spawn_ui_camera, activate_resource_links))
            .add_systems(
                Update,
                activate_resource_links.run_if(resource_changed::<PlayerSettings>),
            )
            .add_systems(Update, target_screen_hud_camera)
            .add_systems(
                Update,
                align_diagnostics_above_toolbar.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(Update, prepare_capture_editor.before(previews::update))
            .add_systems(
                OnEnter(ViewerAppState::Menu),
                (
                    enter_menu,
                    |mut study: ResMut<crate::player_study::PlayerStudy>| {
                        *study = default();
                    },
                ),
            )
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                (spawn_toolbar, apply_settings)
                    .chain()
                    .after(crate::camera::spawn_camera)
                    .after(crate::scene::spawn_ground_and_lights),
            )
            .add_systems(OnEnter(ViewerAppState::Playing), apply_weather)
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                |mut menu: ResMut<PlayerLaunchMenu>| menu.cancel_unused_audits(),
            )
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                study::spawn_hud.after(spawn_toolbar),
            )
            .add_systems(
                Update,
                (
                    crate::player_study::activate,
                    crate::player_study::checkpoint,
                    study::update_hud,
                )
                    .chain()
                    .after(crate::live::enable_live_defaults)
                    .run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                apply_weather.run_if(in_state(ViewerAppState::Playing)),
            )
            .add_systems(
                Update,
                (
                    player_keys,
                    choice_keys,
                    library::input_keys,
                    crate::save_history::history_keys,
                    crate::save_history::poll_history,
                    poll_content_download,
                    library::poll,
                    poll_menu_audits,
                    handle_buttons.in_set(EnvironmentControls),
                    capture_ui_pointer.in_set(UiPointerCaptureSet),
                    previews::update,
                    build_panel,
                    update_panel_text,
                    scroll_panel,
                    update_monitor,
                )
                    .chain()
                    .before(crate::live::live_driver_input)
                    .before(crate::camera::toggle_mode_system)
                    .before(crate::camera::cycle_follow_mode)
                    .before(crate::camera::orbit_camera_system)
                    .before(crate::camera::fly_camera_system)
                    .before(crate::cab_mouse::cab_mouse_controls),
            )
            .add_systems(
                Update,
                apply_settings.run_if(resource_changed::<PlayerSettings>),
            )
            .add_systems(
                Update,
                crate::saved_game::restore_camera
                    .after(crate::live::enable_live_defaults)
                    .before(crate::camera::follow_train_camera)
                    .run_if(in_state(ViewerAppState::Playing)),
            );
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerPanel {
    #[default]
    None,
    Menu,
    NewGame,
    Continue,
    Content,
    MissingResources,
    Pause,
    Notebook,
    Formation,
    Yard,
    Map,
    Advanced,
    Traction,
    Settings,
    Help,
    Practice,
    Report,
    WeatherEditor,
    Water,
    IssueReport,
    VehicleProfile,
    FormationEditor,
    ServiceEditor,
    Campaigns,
}
#[derive(Clone, Debug, PartialEq)]
enum MapSelection {
    Signal(String),
    Switch(String),
}
#[derive(Resource)]
pub struct PlayerUiState {
    pub panel: PlayerPanel,
    pub monitor: bool,
    pub awaiting_key: Option<PlayerAction>,
    notebook_tab: usize,
    advanced_page: usize,
    selected_car: usize,
    map_selection: Option<MapSelection>,
    map_center: Vec2,
    map_scale: f32,
    map_initialized: bool,
    pause_before: bool,
    in_start_menu: bool,
    navigation: Vec<PlayerPanel>,
    new_game_step: NewGameStep,
    country_chosen: bool,
    new_game_advanced: bool,
    compact_layout: bool,
    choice_search: [ChoiceSearch; 3],
    choice_focus: Option<ChoiceKind>,
    library_focus: Option<usize>,
    library_url: String,
    library_folder: String,
    route_picker: ChoiceKind,
    library_tab: LibraryTab,
    settings_tab: SettingsTab,
    pub(crate) notice: String,
    pub(crate) gamepad_devices: Vec<String>,
    pub(crate) rebuild: bool,
    pub(crate) history_focus: bool,
    pub(crate) history_query: String,
    weather_phase: usize,
    profile_car: usize,
    weather_preview_s: f64,
    history_filter: crate::save_history::Filter,
    root: Option<Entity>,
    camera: Option<Entity>,
}
impl Default for PlayerUiState {
    fn default() -> Self {
        Self {
            panel: PlayerPanel::None,
            monitor: false,
            awaiting_key: None,
            notebook_tab: 1,
            advanced_page: 0,
            selected_car: 0,
            map_selection: None,
            map_center: Vec2::ZERO,
            map_scale: 0.05,
            map_initialized: false,
            pause_before: false,
            in_start_menu: false,
            navigation: Vec::new(),
            new_game_step: NewGameStep::Country,
            country_chosen: false,
            new_game_advanced: false,
            compact_layout: false,
            choice_search: default(),
            choice_focus: None,
            library_focus: None,
            library_url: String::new(),
            library_folder: String::new(),
            route_picker: ChoiceKind::Route,
            library_tab: LibraryTab::Installed,
            settings_tab: SettingsTab::General,
            notice: String::new(),
            gamepad_devices: vec![],
            rebuild: true,
            history_focus: false,
            history_query: String::new(),
            weather_phase: 0,
            profile_car: 0,
            weather_preview_s: 0.,
            history_filter: default(),
            root: None,
            camera: None,
        }
    }
}
#[derive(Resource, Default)]
pub struct UiPointerCapture(pub bool);
/// Called after a scene's entities are retired and before another route loads.
/// Keep the global UI camera and player preferences; drop scene image handles.
pub fn reset_scene_ui(world: &mut World) {
    if let Some(mut ui) = world.get_resource_mut::<PlayerUiState>() {
        ui.root = None;
        ui.panel = PlayerPanel::None;
        ui.navigation.clear();
        ui.rebuild = true;
        ui.map_initialized = false;
        ui.map_selection = None;
        ui.in_start_menu = false;
        ui.pause_before = false;
    }
    if world.contains_resource::<previews::Previews>() {
        world.insert_resource(previews::Previews::default());
    }
    if let Some(mut pointer) = world.get_resource_mut::<UiPointerCapture>() {
        pointer.0 = false;
    }
}
pub fn world_input_available(
    ui: Option<Res<PlayerUiState>>,
    network: Option<Res<crate::multiplayer::MultiplayerState>>,
    #[cfg(feature = "dev-inspector")] inspector: Option<Res<crate::dev_inspector::InspectorState>>,
) -> bool {
    #[cfg(feature = "dev-inspector")]
    if inspector.is_some_and(|s| s.enabled) {
        return false;
    }
    ui.is_none_or(|u| u.panel == PlayerPanel::None) && network.is_none_or(|n| !n.open)
}
pub fn camera_input_available(
    ui: Option<Res<PlayerUiState>>,
    network: Option<Res<crate::multiplayer::MultiplayerState>>,
    pointer: Option<Res<UiPointerCapture>>,
    cab: Option<Res<crate::cab_mouse::CabMouseState>>,
) -> bool {
    let available = ui.is_none_or(|u| u.panel == PlayerPanel::None);
    available
        && network.is_none_or(|n| !n.open)
        && pointer.is_none_or(|p| !p.0)
        && cab.is_none_or(|c| !c.pointer_captured)
}
#[derive(Component)]
struct PlayerUiCamera;
/// Screen information renders after cab/weather postprocessing.
#[derive(Component)]
pub(crate) struct ScreenHud;
#[derive(Component)]
struct PlayerToolbar;
#[derive(Component)]
struct PlayerScroll;
#[derive(Component, Clone, Copy)]
enum DynamicText {
    IssueReport,
    Status,
    Content,
    Notebook,
    Advanced,
    Traction,
    ActivityFreight,
    Car,
    Map,
    Help,
}
#[derive(Component, Clone, Copy)]
struct TrackMonitorRoot;
#[derive(Component, Clone, Copy)]
struct TrackMonitorBody;
#[derive(Component, Clone, Debug)]
enum UiCommand {
    CoupleService(usize, openrailsrs_sim::sections::CouplingEnd),
    SplitService(String),
    LibraryFocus(usize),
    LibraryPaste(usize),
    LibraryUrlInspect,
    LibraryUrlInstall(bool),
    LibraryBrowse,
    LibraryDirectory(usize),
    LibraryParent,
    LibraryStorage,
    ContentFolder(Option<usize>),
    CopyContentDiagnostics,
    Open(PlayerPanel),
    Close,
    Start,
    QuickStart,
    Exit,
    ReturnMenu,
    Save(usize),
    Load(usize),
    ResumeHistory(usize),
    HistorySearch,
    HistoryFilter(crate::save_history::Filter),
    HistoryRefresh,
    SelectRoute(usize),
    SelectCountry(usize),
    SelectChoice(ChoiceKind, usize),
    PreviewRotate(f32),
    PreviewZoom(f32),
    PreviewCar(i32),
    PreviewAll,
    PreviewRouteView,
    ShowChoices(ChoiceKind),
    FocusSearch(ChoiceKind),
    ClearSearch(ChoiceKind),
    ChoicePage(ChoiceKind, i32),
    TrainChoicePage(usize, i32),
    ChoiceSort(ChoiceKind),
    ChoiceFilter(ChoiceKind, choices::ChoiceFilter),
    ToggleFavorite(ChoiceKind, usize),
    NewGameStep(NewGameStep),
    NewGameAdvanced,
    LibraryTab(LibraryTab),
    SettingsTab(SettingsTab),
    Cycle(MenuField, i32),
    NoteTab(usize),
    Advanced(usize),
    SelectCar(usize),
    Car(CarOperation),
    Yard(openrailsrs_sim::operational_yards::YardCommand),
    MultiplayerOpen,
    DieselEngine(usize),
    EquipmentMotor(
        usize,
        usize,
        openrailsrs_sim::engine_equipment::MotorOperation,
    ),
    TractionSource(
        usize,
        openrailsrs_scenarios::vehicle_systems::TractionSource,
    ),
    ElectricBrake(f64),
    Pantograph(usize, usize),
    Sander,
    Steam(openrailsrs_sim::steam::SteamCommand),
    SteamVehicle(usize, openrailsrs_sim::steam::SteamCommand),
    SteamRegulator(usize, Option<f64>),
    RackEngage(usize, bool),
    Derailment(bool),
    Irregularities(bool),
    BeginRefill,
    BeginUnload,
    CancelRefill,
    SecureTail,
    IndependentApply,
    IndependentRelease,
    Gear(i32),
    EmergencyReset,
    HotelMode,
    Uncouple,
    Recouple,
    RecoupleSection(String, openrailsrs_sim::sections::CouplingEnd),
    MapPick(MapSelection),
    DispatchSignal(Option<SignalAspect>),
    DispatchSwitch,
    Zoom(f32),
    Pan(Vec2),
    FitMap,
    Setting(SettingField, f32),
    Rebind(PlayerAction),
    DefaultKeys,
    SaveSettings,
    ContentCycle(i32),
    ContentDownload,
    ContentAudit(usize),
    ContentCancel,
    QueueCancel(u64),
    QueueResume,
    QueueClear,
    RecordStart,
    RecordStop,
    RecordVerify,
    CampaignSelect(usize),
    CampaignStart(usize),
    ServiceEditorStart,
    ServiceChoice(bool, i32),
    ServiceStation(bool, usize),
    ServiceStopEdit(usize, u8, f64),
    ServiceToggleStop(usize),
    ServiceGenerate,
    ItineraryPoint(String),
    ItineraryReverse,
    ItineraryWait(f64),
    ShuntAuthority,
    DepotWork(String),
    TakeControl(usize),
    ServiceUndo,
    ServiceSave,
    FormationEditorStart,
    FormationEdit(u8, usize),
    FormationCatalogue(i32),
    FormationUndo,
    FormationSave,
    BackupExport,
    PortableExport,
    LinkInstallation(usize),
    LinkInstallationFolder,
    BackupImport(usize),
    ApplyBackupSettings,
    InspectRemoval(usize),
    RemoveSelected,
    RestoreContent(usize),
    VersionBase(usize),
    VersionCompare(usize),
    BugPrepare,
    BugCapture,
    BugShare,
    BugCopy,
    ProfileCar(i32),
    ProfileAdjust(u8, f64),
    ProfileReset,
    ContentCatalogue,
    MissingOrigin,
    MissingUpdate,
    MissingAudit,
    PlayMode(crate::journey_setup::PlayMode),
    Lesson(openrailsrs_sim::learning::Lesson),
    PracticeStop(i32),
    PracticeApproach,
    PracticeTraffic,
    Incident(openrailsrs_sim::rail_operations::IncidentChoice),
    RepeatLesson(bool),
    RewindPractice(f64),
    GamepadEnable,
    GamepadProfile,
    GamepadDevice(i32),
    GamepadAxis(usize, u8, f32),
    Coach,
    DispatchPriority(usize, i8),
    WeatherPhase(i32),
    WeatherEdit(weather_editor::Field, f64),
    WeatherAdd,
    WeatherRemove,
    WeatherPreview(f64),
    WeatherProfileFile(bool),
    WeatherActivate(bool),
    Cab(openrailsrs_sim::cab_equipment::CabOperation),
    WaterAnimate,
    WaterQuality,
    WaterFlow(String, u8, f32),
}
#[derive(Clone, Copy, Debug)]
enum MenuField {
    Path,
    Time,
    Season,
    Weather,
    TimeSource,
    WeatherSource,
    WeatherIntensity,
    WeatherPace,
    WeatherSeed,
}
#[derive(Clone, Copy, Debug)]
enum SettingField {
    ImprovedTransparency,
    LightBudget,
    ContactShadows,
    ProjectedLod,
    AdaptiveGraphics,
    QualityTarget,
    QualityMin,
    QualityMax,
    CabLodPixels,
    ExteriorLodPixels,
    QuickStations,
    Difficulty(crate::player_settings::DifficultyProfile),
    Temperature,
    TemperatureAuto,
    SkyDate,
    CabZone(u8),
    StrictService,
    TrafficBrakeAssistance,
    SeatHeight,
    SeatBack,
    WipeScale,
    CabReset,
    Distance,
    Fov,
    Scale,
    Shadows,
    AutomaticCant,
    Fog,
    FogQuality,
    WeatherExecution,
    WeatherProfile,
    WeatherPace,
    WeatherSeed,
    WeatherQuality,
    WeatherBudget,
    TrainEffectExecution,
    TrainEffectsEnabled,
    SceneryProfile,
    SceneryQuality,
    TrainMotion,
    HeadMotion,
    DeskMotion,
    TunnelExposure,
    TimeSource,
    WeatherSource,
    ManualWeather,
    Lightning,
    Renderer,
    Audio,
    Volume,
    AudioGroup(openrailsrs_audio::mix::SoundGroup),
    Units,
}

fn label(
    p: &mut ChildSpawnerCommands<'_>,
    value: impl Into<String>,
    size: f32,
    color: Color,
) -> Entity {
    p.spawn((
        Text::new(value),
        Node {
            flex_shrink: 0.0,
            ..default()
        },
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    ))
    .id()
}
fn button(
    p: &mut ChildSpawnerCommands<'_>,
    value: impl Into<String>,
    command: UiCommand,
) -> Entity {
    button_node(p, value, command, false)
}
fn wrapped_button(
    p: &mut ChildSpawnerCommands<'_>,
    value: impl Into<String>,
    command: UiCommand,
) -> Entity {
    button_node(p, value, command, true)
}
fn button_node(
    p: &mut ChildSpawnerCommands<'_>,
    value: impl Into<String>,
    command: UiCommand,
    wrapped: bool,
) -> Entity {
    p.spawn((
        Button,
        Hovered::default(),
        Node {
            width: if wrapped {
                Val::Percent(100.0)
            } else {
                Val::Auto
            },
            min_width: Val::Px(0.0),
            padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)),
            min_height: Val::Px(32.0),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(FIELD),
        Name::new(format!("ui-{command:?}")),
        command,
    ))
    .with_children(|p| {
        let text = label(p, value, 13.0, TEXT);
        if wrapped {
            p.commands()
                .entity(text)
                .entry::<Node>()
                .and_modify(|mut node| {
                    // The selector button has a finite width; give its text the
                    // content width instead of an auto flex basis of zero.
                    node.width = Val::Percent(100.0);
                    node.min_width = Val::Px(0.0);
                    node.flex_shrink = 1.0;
                });
        }
    })
    .id()
}
fn row(p: &mut ChildSpawnerCommands<'_>, f: impl FnOnce(&mut ChildSpawnerCommands<'_>)) {
    p.spawn(Node {
        flex_shrink: 0.0,
        min_width: Val::Px(0.0),
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(8.0),
        row_gap: Val::Px(6.0),
        align_items: AlignItems::Center,
        flex_wrap: FlexWrap::Wrap,
        ..default()
    })
    .with_children(f);
}
fn dynamic(p: &mut ChildSpawnerCommands<'_>, kind: DynamicText, size: f32) -> Entity {
    p.spawn((
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(TEXT),
        kind,
    ))
    .id()
}
fn spawn_ui_camera(mut commands: Commands, mut ui: ResMut<PlayerUiState>) {
    ui.camera = Some(
        commands
            .spawn((
                Camera2d,
                Msaa::Off,
                Camera {
                    order: 50,
                    clear_color: ClearColorConfig::None,
                    ..default()
                },
                PlayerUiCamera,
                Name::new("player-ui-camera"),
            ))
            .id(),
    );
}
fn target_screen_hud_camera(
    mut commands: Commands,
    ui: Res<PlayerUiState>,
    roots: Query<Entity, (With<ScreenHud>, Without<UiTargetCamera>)>,
) {
    let Some(camera) = ui.camera else {
        return;
    };
    for entity in &roots {
        commands.entity(entity).insert(UiTargetCamera(camera));
    }
}
fn enter_menu(mut ui: ResMut<PlayerUiState>, mut menu: ResMut<PlayerLaunchMenu>) {
    // Start at the first playable choice, retaining Home as the Back target.
    ui.panel = PlayerPanel::NewGame;
    ui.in_start_menu = true;
    ui.new_game_step = NewGameStep::Country;
    ui.country_chosen = false;
    ui.new_game_advanced = false;
    ui.navigation = vec![PlayerPanel::Menu];
    // Deterministic screenshots use the same screen builders as normal play.
    // This override is ignored outside an explicitly armed menu capture.
    if crate::capture::capture_enabled()
        && std::env::var("OPENRAILSRS_SCREENSHOT_MENU").is_ok_and(|v| v == "1")
        && let Ok(page) = std::env::var("OPENRAILSRS_SCREENSHOT_MENU_PAGE")
    {
        launcher::capture_page(&mut ui, &page);
        if let Ok(name) = std::env::var("OPENRAILSRS_SCREENSHOT_MENU_CONSIST")
            && let Some(index) = menu.consists.iter().position(|path| {
                path.file_stem()
                    .is_some_and(|stem| stem.eq_ignore_ascii_case(&name))
            })
        {
            choices::select(&mut menu, ChoiceKind::Consist, index);
            ui.choice_search[ChoiceKind::Consist.slot()].query = name;
        }
    }
    ui.rebuild = true;
}
fn prepare_capture_editor(
    mut ui: ResMut<PlayerUiState>,
    mut menu: ResMut<PlayerLaunchMenu>,
    mut formation: ResMut<crate::formation_builder::FormationBuilder>,
    mut service: ResMut<crate::service_builder::ServiceBuilder>,
    mut initialized: Local<bool>,
) {
    if *initialized
        || !crate::capture::capture_enabled()
        || std::env::var("OPENRAILSRS_SCREENSHOT_MENU").is_err()
    {
        return;
    }
    if !matches!(
        ui.panel,
        PlayerPanel::FormationEditor | PlayerPanel::ServiceEditor
    ) {
        return;
    }
    let source = menu
        .project_path()
        .join("examples/player_lab/scenario.toml");
    if let Some(index) = menu.services.iter().position(|s| s.source == source)
        && menu.service != index
    {
        menu.service = index;
        menu.route = menu
            .routes
            .iter()
            .position(|r| r == "route")
            .unwrap_or(menu.route);
        menu.refresh_choices();
    }
    let result = if ui.panel == PlayerPanel::FormationEditor {
        formation.load(&menu)
    } else {
        service.load(&menu)
    };
    if result.is_ok() {
        *initialized = true;
        ui.rebuild = true;
    }
}

const TOOLBAR_BOTTOM: f32 = 8.0;

/// Use the measured height, including any wrapped rows, in logical UI pixels.
fn align_diagnostics_above_toolbar(
    toolbar: Query<&ComputedNode, With<PlayerToolbar>>,
    mut roots: Query<&mut Node, With<crate::hud::HudRoot>>,
) {
    let bottom = toolbar.single().map_or(0.0, |bar| {
        TOOLBAR_BOTTOM + bar.size().y * bar.inverse_scale_factor() + 6.0
    });
    for mut root in &mut roots {
        if root.bottom != Val::Px(bottom) {
            root.bottom = Val::Px(bottom);
        }
    }
}

fn spawn_toolbar(
    mut commands: Commands,
    mut ui: ResMut<PlayerUiState>,
    live: Option<Res<LiveDrive>>,
    settings: Res<PlayerSettings>,
) {
    ui.in_start_menu = false;
    ui.navigation.clear();
    if live.is_none() {
        return;
    }
    ui.panel = if live.is_some_and(|l| l.paused) {
        PlayerPanel::Pause
    } else {
        PlayerPanel::None
    };
    ui.rebuild = true;
    let Some(camera) = ui.camera else { return };
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(12.0),
                bottom: Val::Px(TOOLBAR_BOTTOM),
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                max_width: Val::Percent(90.0),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
            UiTargetCamera(camera),
            ZIndex(800),
            PlayerToolbar,
        ))
        .with_children(|p| {
            for (panel, action) in [
                (PlayerPanel::Pause, PlayerAction::Pause),
                (PlayerPanel::Notebook, PlayerAction::Notebook),
                (PlayerPanel::Formation, PlayerAction::Formation),
                (PlayerPanel::Traction, PlayerAction::TractionControls),
                (PlayerPanel::Map, PlayerAction::Map),
                (PlayerPanel::Settings, PlayerAction::Settings),
            ] {
                button(
                    p,
                    format!(
                        "{} · {}",
                        settings.key_label(action),
                        match panel {
                            PlayerPanel::Pause => "Pausa",
                            PlayerPanel::Notebook => "Servicio",
                            PlayerPanel::Formation => "Formación",
                            PlayerPanel::Traction => "Tracción",
                            PlayerPanel::Map => "Mapa",
                            _ => "Ajustes",
                        }
                    ),
                    UiCommand::Open(panel),
                );
            }
            button(
                p,
                "km/h ↔ mph",
                UiCommand::Setting(SettingField::Units, 0.0),
            );
        });
    commands.spawn((
        crate::environment::EnvironmentBadge,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(12.0),
            ..default()
        },
        TextColor(TEXT),
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(12.0),
            bottom: Val::Px(12.0),
            max_width: Val::Px(430.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.03, 0.05, 0.08, 0.85)),
        UiTargetCamera(camera),
        ZIndex(800),
        Visibility::Hidden,
    ));
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(12.0),
                bottom: Val::Px(58.0),
                width: Val::Px(280.0),
                height: Val::Px(300.0),
                padding: UiRect::all(Val::Px(10.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.08, 0.92)),
            UiTargetCamera(camera),
            ZIndex(500),
            TrackMonitorRoot,
            Visibility::Hidden,
        ))
        .with_children(|p| {
            label(p, "MONITOR DE VÍA · próximos 5 km", 12.0, MUTED);
            p.spawn((
                Node {
                    height: Val::Px(264.0),
                    width: Val::Percent(100.0),
                    ..default()
                },
                TrackMonitorBody,
            ));
        });
}
fn open_panel(ui: &mut PlayerUiState, live: &mut Option<ResMut<LiveDrive>>, panel: PlayerPanel) {
    if ui.panel == panel {
        if panel != PlayerPanel::Menu {
            close_panel(ui, live);
        }
        return;
    }
    if ui.panel == PlayerPanel::None
        || (panel == PlayerPanel::Traction && ui.panel == PlayerPanel::Pause)
    {
        ui.pause_before = live.as_ref().is_some_and(|l| l.paused);
    }
    if panel == PlayerPanel::Menu {
        ui.navigation.clear();
    } else if let Some(index) = ui.navigation.iter().position(|p| *p == panel) {
        ui.navigation.truncate(index);
    } else if ui.panel != PlayerPanel::None {
        ui.navigation.push(ui.panel);
    }
    ui.panel = panel;
    ui.rebuild = true;
    ui.awaiting_key = None;
    ui.choice_focus = None;
    ui.library_focus = None;
    ui.notice.clear();
    if let Some(l) = live {
        l.paused = if panel == PlayerPanel::Traction {
            ui.pause_before
        } else {
            true
        };
    }
}
fn close_panel(ui: &mut PlayerUiState, live: &mut Option<ResMut<LiveDrive>>) {
    let was_pause = ui.panel == PlayerPanel::Pause;
    ui.panel = if let Some(parent) = ui.navigation.pop() {
        parent
    } else if ui.in_start_menu {
        PlayerPanel::Menu
    } else {
        PlayerPanel::None
    };
    ui.awaiting_key = None;
    ui.choice_focus = None;
    ui.library_focus = None;
    ui.notice.clear();
    ui.rebuild = true;
    if let Some(l) = live {
        l.paused = if ui.panel == PlayerPanel::None {
            if was_pause { false } else { ui.pause_before }
        } else if ui.panel == PlayerPanel::Traction {
            ui.pause_before
        } else {
            true
        };
    }
}
fn player_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut ui: ResMut<PlayerUiState>,
    mut live: Option<ResMut<LiveDrive>>,
    mut settings: ResMut<PlayerSettings>,
    state: Res<State<ViewerAppState>>,
    teleport: Res<crate::teleport::TeleportDialog>,
    network: Option<Res<crate::multiplayer::MultiplayerState>>,
) {
    if network.as_ref().is_some_and(|n| n.open) {
        return;
    }
    let shared = network.as_ref().is_some_and(|n| n.active());
    let paused = live.as_ref().is_some_and(|l| l.paused);
    if teleport.open {
        return;
    }
    if ui.history_focus {
        return;
    }
    if ui.library_focus.is_some() {
        if keys.just_pressed(KeyCode::Escape) {
            ui.library_focus = None;
            ui.rebuild = true;
        }
        return;
    }
    if ui.choice_focus.is_some() {
        if keys.just_pressed(KeyCode::Escape) {
            ui.choice_focus = None;
            ui.rebuild = true;
        }
        return;
    }
    if let Some(action) = ui.awaiting_key {
        if keys.just_pressed(KeyCode::Escape) {
            ui.awaiting_key = None;
            ui.notice = "Cambio de tecla cancelado".into();
            ui.rebuild = true;
            return;
        }
        if let Some(key) = keys.get_just_pressed().copied().next() {
            match settings.rebind(action, key) {
                Ok(()) => {
                    ui.awaiting_key = None;
                    ui.notice =
                        "Control actualizado; Guardar ajustes lo conserva para la próxima partida"
                            .into();
                }
                Err(e) => ui.notice = e,
            }
            ui.rebuild = true;
        }
        return;
    }
    if *state.get() == ViewerAppState::Menu
        && keys.just_pressed(KeyCode::Escape)
        && ui.panel != PlayerPanel::Menu
    {
        close_panel(&mut ui, &mut live);
        return;
    }
    if *state.get() != ViewerAppState::Playing || live.is_none() {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if ui.panel != PlayerPanel::None {
            close_panel(&mut ui, &mut live)
        } else {
            open_panel(&mut ui, &mut live, PlayerPanel::Pause)
        }
        if shared && let Some(live) = live.as_mut() {
            live.paused = paused;
        }
        return;
    }
    for (action, panel) in [
        (PlayerAction::Pause, PlayerPanel::Pause),
        (PlayerAction::Notebook, PlayerPanel::Notebook),
        (PlayerAction::AdvancedHud, PlayerPanel::Advanced),
        (PlayerAction::TractionControls, PlayerPanel::Traction),
        (PlayerAction::Formation, PlayerPanel::Formation),
        (PlayerAction::Map, PlayerPanel::Map),
        (PlayerAction::Settings, PlayerPanel::Settings),
        (PlayerAction::Help, PlayerPanel::Help),
    ] {
        if settings.just_pressed(&keys, action)
            || (action == PlayerAction::Pause && keys.just_pressed(KeyCode::Pause))
        {
            open_panel(&mut ui, &mut live, panel);
            if shared && let Some(live) = live.as_mut() {
                live.paused = paused;
            }
            return;
        }
    }
    if settings.just_pressed(&keys, PlayerAction::TrackMonitor) {
        ui.monitor = !ui.monitor;
    }
    if settings.just_pressed(&keys, PlayerAction::SpeedUnits) {
        settings.toggle_speed_units();
        ui.rebuild = true;
    }
}

#[derive(SystemParam)]
struct CameraForSave<'w, 's> {
    follow: Res<'w, CameraFollowMode>,
    look: ResMut<'w, DriverLookOffset>,
    origin: Res<'w, crate::floating_origin::FloatingOrigin>,
    mode: Res<'w, crate::camera::CameraMode>,
    driver: Res<'w, crate::camera::LiveDriverCab>,
    passenger: Res<'w, crate::camera::PassengerCamState>,
    cab2d: Res<'w, crate::cab_cvf_overlay::CabCvfOverlayState>,
    cameras: Query<
        'w,
        's,
        (
            &'static OrbitState,
            &'static crate::camera::FlyState,
            &'static Transform,
        ),
        (With<Camera3d>, Without<crate::mirrors::MirrorCamera>),
    >,
}
#[derive(SystemParam)]
struct MenuOptions<'w> {
    network: Option<ResMut<'w, crate::multiplayer::MultiplayerState>>,
    settings: ResMut<'w, PlayerSettings>,
    previews: ResMut<'w, previews::Previews>,
    history: ResMut<'w, crate::save_history::SaveHistory>,
    study: ResMut<'w, crate::player_study::PlayerStudy>,
    tools: ResMut<'w, crate::library_tools::LibraryTools>,
    reports: ResMut<'w, crate::issue_report::Reports>,
    formation: ResMut<'w, crate::formation_builder::FormationBuilder>,
    campaigns: ResMut<'w, crate::campaign_play::CampaignPlay>,
    recording: ResMut<'w, crate::incident_recording::IncidentRecording>,
    service: ResMut<'w, crate::service_builder::ServiceBuilder>,
}
fn handle_buttons(
    mut commands: Commands,
    buttons: Query<&UiCommand, Added<Pressed>>,
    mut ui: ResMut<PlayerUiState>,
    mut live: Option<ResMut<LiveDrive>>,
    mut menu: ResMut<PlayerLaunchMenu>,
    options: MenuOptions,
    mut launch: ResMut<PlayerLaunchQueue>,
    mut content: ResMut<ActivePlayerContent>,
    mut downloads: ResMut<crate::official_content::OfficialContent>,
    mut clipboard: Option<ResMut<bevy_clipboard::Clipboard>>,
    mut camera: CameraForSave,
    mut exit: MessageWriter<AppExit>,
    mouse: Res<ButtonInput<MouseButton>>,
    cab: Res<crate::cab_cvf::CabCvfState>,
    refills: Option<Res<crate::world_operations::RefillTargets>>,
    mut weather: Option<ResMut<crate::weather_state::WeatherState>>,
) {
    let MenuOptions {
        mut network,
        mut settings,
        mut previews,
        mut history,
        mut study,
        mut tools,
        mut reports,
        mut formation,
        mut service,
        mut campaigns,
        mut recording,
    } = options;
    for command in &buttons {
        if !mouse.just_pressed(MouseButton::Left) {
            continue;
        }
        if let Some(reason) = crate::multiplayer::deny_local_mutation(network.as_deref())
            && !network_read_only_command(command)
        {
            ui.notice = reason.into();
            ui.rebuild = true;
            continue;
        }
        let shared = network.as_ref().is_some_and(|n| n.active());
        let paused = live.as_ref().is_some_and(|l| l.paused);
        let result:Result<(),String>=match command {
            UiCommand::MultiplayerOpen=>{
                close_panel(&mut ui,&mut live);
                ui.navigation.clear();ui.panel=if live.is_some(){PlayerPanel::None}else{PlayerPanel::Menu};
                if let Some(live)=live.as_mut(){live.paused=ui.pause_before;}
                if let Some(network)=network.as_mut(){network.open=true;Ok(())}else{Err("Multijugador no disponible".into())}
            },
            UiCommand::ContentCycle(delta)=>{downloads.cycle(*delta);Ok(())},
            UiCommand::ContentFolder(index)=>{
                let path=match index {Some(i)=>downloads.installed.get(*i).cloned(),None=>menu.current().map(|s|s.scenery_root.clone().unwrap_or_else(||s.route_dir.clone()))};
                path.ok_or("No hay una carpeta seleccionada".into()).and_then(|p|crate::official_content::open_folder(&p))
            },
            UiCommand::CopyContentDiagnostics=>clipboard.as_mut().ok_or("Portapapeles no disponible".into()).and_then(|c|c.set_text(crate::official_content::diagnostic_text(&menu)).map_err(|e|format!("No se pudo copiar: {e}"))).map(|()|{ui.notice="Diagnóstico copiado: incluye los faltantes y sus ubicaciones".into();}),
            UiCommand::ContentDownload=>downloads.start(),
            UiCommand::LibraryFocus(field)=>{ui.library_focus=Some(*field);Ok(())},
            UiCommand::LibraryPaste(field)=>clipboard.as_mut().ok_or("Portapapeles no disponible".into()).and_then(|c|library::clipboard_text(c)).map(|value|{
                let value=value.chars().take(2048).collect();
                if *field==0 {ui.library_url=value;}else{ui.library_folder=value;}
            }),
            UiCommand::LibraryUrlInspect=>{ui.library_focus=None;downloads.inspect_url(&ui.library_url)},
            UiCommand::LibraryUrlInstall(confirm)=>downloads.install_url(*confirm),
            UiCommand::LibraryBrowse=>{
                ui.library_focus=None;
                let path=if ui.library_folder.is_empty(){player_data_dir()}else{std::path::PathBuf::from(&ui.library_folder)};
                tools.request(crate::library_tools::Action::Browse(path))
            },
            UiCommand::LibraryDirectory(index)=>tools.folder.as_ref().and_then(|(_,dirs)|dirs.get(*index)).cloned().ok_or("Carpeta no disponible".into()).and_then(|path|{ui.library_folder=path.to_string_lossy().into_owned();tools.request(crate::library_tools::Action::Browse(path))}),
            UiCommand::LibraryParent=>tools.folder.as_ref().and_then(|(p,_)|p.parent()).map(std::path::Path::to_path_buf).ok_or("Esta carpeta no tiene padre".into()).and_then(|path|{ui.library_folder=path.to_string_lossy().into_owned();tools.request(crate::library_tools::Action::Browse(path))}),
            UiCommand::LibraryStorage=>{
                if downloads.busy() || downloads.queue.entries.iter().any(|e|e.phase.pending()) {
                    Err("Terminá o cancelá las descargas antes de cambiar la carpeta".into())
                }else if tools.folder.is_none(){Err("Abrí la carpeta elegida para comprobarla".into())}
                else {let path=tools.folder.as_ref().unwrap().0.clone();tools.request(crate::library_tools::Action::Storage(path))}
            },
            UiCommand::ContentAudit(index)=>downloads.reaudit(*index),
            UiCommand::ContentCancel=>downloads.cancel(),
            UiCommand::QueueCancel(id)=>downloads.cancel_job(*id),
            UiCommand::BugPrepare=>{let audit=menu.consists.get(menu.consist).and_then(|p|menu.consist_audits.get(p));let diagnostic=crate::issue_report::Diagnostic::capture(&settings,live.as_deref(),audit);reports.prepare(diagnostic)},
            UiCommand::BugCopy=>clipboard.as_mut().ok_or("Portapapeles no disponible".into()).and_then(|c|c.set_text(reports.preview.clone()).map_err(|e|e.to_string())),
            UiCommand::BugShare=>reports.open_issue(),
            UiCommand::BugCapture=>{if live.is_none(){Err("La captura requiere una partida activa".into())}else{reports.directory.as_ref().map(|p|p.join("screenshot.png")).ok_or("Prepará primero el informe".into()).map(|path|{close_panel(&mut ui,&mut live);commands.insert_resource(crate::issue_report::PendingCapture::new(path));})}},
            UiCommand::ProfileCar(delta)=>{let n=vehicle_profiles::stocks(&menu).len();ui.profile_car=cycle(ui.profile_car,n,*delta);Ok(())},
            UiCommand::ProfileAdjust(field,delta)=>vehicle_profiles::adjust(&menu,&mut settings,ui.profile_car,Some((*field,*delta))).map(|()|{ui.notice="Perfil propio para la próxima partida. Guardá ajustes para conservarlo.".into();}),
            UiCommand::ProfileReset=>vehicle_profiles::adjust(&menu,&mut settings,ui.profile_car,None),
            UiCommand::QueueResume=>{downloads.resume_queue();Ok(())},
            UiCommand::QueueClear=>downloads.queue.clear_finished(),
            UiCommand::RecordStart=>live.as_deref().ok_or("Iniciá una partida para grabar".into()).and_then(|l|recording.start(l)),
            UiCommand::RecordStop=>recording.stop(),
            UiCommand::RecordVerify=>recording.verify(),
            UiCommand::CampaignSelect(index)=>campaigns.select(*index),
            UiCommand::CampaignStart(index)=>{if live.is_some(){Err("Volvé al menú para iniciar una jornada".into())}else{campaigns.start(*index,&menu).map(|request|{launch.0=Some(request);ui.panel=PlayerPanel::None;})}},
            UiCommand::ServiceEditorStart=>{if live.is_some(){Err("Volvé al menú principal para editar servicios".into())}else{service.load(&menu).map(|()|open_panel(&mut ui,&mut live,PlayerPanel::ServiceEditor))}},
            UiCommand::ServiceStation(origin,index)=>{if *index>=service.candidates.len(){Err("Estación no disponible".into())}else{if *origin{service.origin= *index;}else{service.destination= *index;}Ok(())}},
            UiCommand::ServiceChoice(origin,delta)=>{let n=service.candidates.len();if *origin{service.origin=cycle(service.origin,n,*delta);}else{service.destination=cycle(service.destination,n,*delta);}Ok(())},
            UiCommand::ServiceStopEdit(i,field,delta)=>service.edit_stop(*i,*field,*delta),
            UiCommand::ServiceToggleStop(i)=>service.toggle_stop(*i),
            UiCommand::ServiceGenerate=>service.generate(),
            UiCommand::ItineraryPoint(node)=>service.itinerary_point(node),
            UiCommand::ItineraryReverse=>service.itinerary_reverse(),
            UiCommand::ItineraryWait(delta)=>service.itinerary_wait(*delta),
            UiCommand::ShuntAuthority=>if let Some(MapSelection::Signal(id))=ui.map_selection.clone(){live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.authorize_shunting(&id,200.))}else{Err("Seleccioná la señal de maniobra en el mapa".into())},
            UiCommand::DepotWork(id)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.begin_depot_work(id)),
            UiCommand::TakeControl(index)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|{
                l.traffic.validate_control(&l.session,*index)?;
                let id=l.traffic.services[*index].id.clone();
                let (orbit,_,_)=camera.cameras.single().map_err(|_|"Cámara no disponible")?;
                let saved=SavedCamera::capture(*camera.follow,orbit,&camera.look,&camera.origin);
                let path=crate::player_settings::player_data_dir().join("driver-transfer.json");
                SavedGame::save(l,&content,saved,&path,weather.as_deref(),Some(&settings))?;
                SavedGame::queue_control(&path,&id)?;launch.0=Some(SavedGame::prepare_resume(&path)?);Ok(())
            }),
            UiCommand::CoupleService(index,end)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l| {
                let (orbit,_,_) = camera.cameras.single().map_err(|_|"Cámara no disponible")?;
                let saved = SavedCamera::capture(*camera.follow,orbit,&camera.look,&camera.origin);
                let path = crate::player_settings::player_data_dir().join("formation-transfer.json");
                l.traffic.validate_coupling_at(&l.session,*index,*end)?;
                let id=l.traffic.services[*index].id.clone();
                SavedGame::save(l,&content,saved,&path,weather.as_deref(),Some(&settings))?;
                SavedGame::queue_coupling_at(&path,&id,*end)?;
                launch.0=Some(SavedGame::prepare_resume(&path)?);
                Ok(())
            }),
            UiCommand::SplitService(id)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l| {
                let (orbit,_,_) = camera.cameras.single().map_err(|_|"Cámara no disponible")?;
                let saved=SavedCamera::capture(*camera.follow,orbit,&camera.look,&camera.origin);
                let path=crate::player_settings::player_data_dir().join("formation-transfer.json");
                SavedGame::save(l,&content,saved,&path,weather.as_deref(),Some(&settings))?;
                SavedGame::queue_service_split(&path,id)?;
                launch.0=Some(SavedGame::prepare_resume(&path)?);Ok(())
            }),
            UiCommand::ServiceUndo=>service.undo(),
            UiCommand::ServiceSave=>service.save(&player_data_dir()).map(|_|menu.refresh_installed_content()),
            UiCommand::FormationEditorStart=>{
                if live.is_some(){Err("Volvé al menú principal para armar una nueva formación".into())}else{formation.load(&menu).map(|()|{ui.new_game_step=NewGameStep::Train;open_panel(&mut ui,&mut live,PlayerPanel::FormationEditor);})}
            },
            UiCommand::FormationCatalogue(delta)=>{formation.selected=cycle(formation.selected,formation.catalogue.len(),*delta);Ok(())},
            UiCommand::FormationEdit(operation,index)=>formation.edit(*operation,*index).and_then(|()|formation.save(&player_data_dir())).map(|path|menu.select_custom_consist(path)),
            UiCommand::FormationUndo=>formation.undo().and_then(|()|formation.save(&player_data_dir())).map(|path|menu.select_custom_consist(path)),
            UiCommand::FormationSave=>formation.save(&player_data_dir()).map(|path|menu.select_custom_consist(path)),
            UiCommand::LinkInstallationFolder=>{
                let root=std::path::PathBuf::from(ui.library_folder.trim());
                if !root.is_absolute(){Err("Indicá la ruta absoluta de tu instalación original".into())}else{root.canonicalize().map_err(|e|e.to_string()).and_then(|root|{
                    let mut roots=settings.shared_installations.clone();if !roots.contains(&root){roots.push(root);}
                    openrailsrs_formats::resource_links::configure(&roots)?;settings.shared_installations=roots;menu.refresh_installed_content();ui.notice="Instalación original vinculada. Guardá los ajustes en F10 para conservarla.".into();Ok(())
                })}
            },
            UiCommand::LinkInstallation(index)=>menu.original_installations().get(*index).map(|(root,_)|root.clone()).ok_or("Instalación no disponible".into()).and_then(|root|{
                let mut roots=settings.shared_installations.clone();if let Some(i)=roots.iter().position(|r|r==&root){roots.remove(i);}else{roots.push(root);}
                openrailsrs_formats::resource_links::configure(&roots)?;settings.shared_installations=roots;menu.refresh_installed_content();Ok(())
            }),
            UiCommand::PortableExport=>{let mut roots=menu.original_installations().into_iter().map(|(r,_)|r).collect::<Vec<_>>();roots.push(menu.project_path().join("examples"));roots.extend(settings.shared_installations.clone());tools.request(crate::library_tools::Action::ExportPortable(roots))},
            UiCommand::BackupExport=>tools.request(crate::library_tools::Action::Export),
            UiCommand::BackupImport(index)=>tools.backups.get(*index).cloned().ok_or("Respaldo inexistente".into()).and_then(|path|{let mut roots=menu.original_installations().into_iter().map(|(r,_)|r).collect::<Vec<_>>();roots.push(menu.project_path().join("examples"));roots.extend(settings.shared_installations.clone());tools.request(crate::library_tools::Action::ImportPortable(path,roots))}),
            UiCommand::ApplyBackupSettings=>tools.imported_settings.take().ok_or("No hay ajustes importados".into()).map(|s|{*settings=s;ui.notice="Ajustes restaurados en esta sesión. Guardalos en F10 si querés conservarlos.".into();}),
            UiCommand::InspectRemoval(index)=>downloads.installed.get(*index).cloned().ok_or("Copia inexistente".into()).and_then(|path|tools.request(crate::library_tools::Action::Inspect(path))),
            UiCommand::RemoveSelected=>{if live.is_some(){Err("Volvé al menú principal antes de retirar contenido".into())}else if downloads.busy() || downloads.queue.entries.iter().any(|e|e.phase.pending()){Err("Esperá que termine la cola de descargas y la auditoría".into())}else{tools.plan.as_ref().map(|p|p.path.clone()).ok_or("Revisá primero las dependencias".into()).and_then(|path|tools.request(crate::library_tools::Action::Remove(path))) }},
            UiCommand::RestoreContent(index)=>tools.trash.get(*index).cloned().ok_or("Copia recuperable inexistente".into()).and_then(|entry|tools.request(crate::library_tools::Action::Restore(entry))),
            UiCommand::VersionBase(index)=>downloads.installed.get(*index).cloned().ok_or("Copia inexistente".into()).map(|path|{tools.compare_base=Some(path);}),
            UiCommand::VersionCompare(index)=>tools.compare_base.clone().zip(downloads.installed.get(*index).cloned()).ok_or("Elegí primero la versión de referencia".into()).and_then(|(a,b)|tools.request(crate::library_tools::Action::Compare(a,b))),
            UiCommand::ContentCatalogue=>crate::official_content::open_catalogue(),
            UiCommand::MissingOrigin=>crate::official_content::missing_source(&menu).ok_or("No hay un origen verificado".to_string()).and_then(|s|crate::official_content::open_source_url(&s.page)),
            UiCommand::MissingAudit=>menu.reaudit_selected().map(|message|{ui.notice=message;}),
            UiCommand::MissingUpdate=>crate::official_content::missing_source(&menu).map(|s|s.package_id).and_then(|id|downloads.packages.iter().position(|p|p.id()==id)).ok_or("No hay una descarga automática verificada para este origen".to_string()).and_then(|index|{downloads.selected=index;downloads.start().map(|()|open_panel(&mut ui,&mut live,PlayerPanel::Content))}),
            UiCommand::Open(panel) => {
                if *panel == PlayerPanel::Continue {
                    history.request(crate::player_settings::player_data_dir());
                }
                if *panel == PlayerPanel::NewGame {
                    ui.new_game_step = NewGameStep::Country;
                    ui.country_chosen = false;
                    ui.new_game_advanced = false;
                }
                open_panel(&mut ui, &mut live, *panel);
                Ok(())
            },
            UiCommand::Close=>{close_panel(&mut ui,&mut live);Ok(())},
            UiCommand::Exit => { exit.write(AppExit::Success); Ok(()) },
            UiCommand::ReturnMenu => {
                std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| {
                    let mut child = std::process::Command::new(exe);
                    child.arg("--menu").arg("--wait-parent").arg(std::process::id().to_string());
                    if let Some(root) = &content.route_root { child.arg("--route-root").arg(root); }
                    child.spawn().map_err(|e| e.to_string())?;
                    exit.write(AppExit::Success);
                    Ok(())
                })
            },
            UiCommand::QuickStart|UiCommand::Start=>{
                if matches!(command,UiCommand::QuickStart) && (ui.panel!=PlayerPanel::Menu || !menu.quick_trip()) {
                    ui.notice="El viaje cambió. Elegí otra salida en Nueva partida.".into();
                    ui.rebuild=true;
                    continue;
                }
                if ui.panel == PlayerPanel::NewGame && !menu_country::route_available(&ui, &menu) {
                    ui.new_game_step = if ui.country_chosen {NewGameStep::Route} else {NewGameStep::Country};
                    ui.notice = "Elegí un país y una ruta instalada antes de iniciar.".into();
                    ui.rebuild = true;
                    continue;
                }
                let availability = train_selection::launch_status(&menu, previews.railway.as_ref());
                if !availability.can_run() {
                    ui.notice = availability.reasons.join(" · ");
                    ui.rebuild = true;
                    continue;
                }
                let setup=settings.journey_setup.clone();
                study::challenge_weather(&setup, &mut settings.weather_profile, &mut menu.weather);
                if setup.weather_challenge(settings.weather_seed).is_some(){menu.environment.time=crate::environment::EnvironmentSource::Manual;menu.environment.weather=crate::environment::EnvironmentSource::Manual;}
                menu.prepare_configured(&settings).map(|request|{launch.0=Some(request);ui.panel=PlayerPanel::None;ui.notice="Cargando la partida…".into();})
            },
            UiCommand::PlayMode(mode)=>{settings.journey_setup.mode = *mode;if *mode==crate::journey_setup::PlayMode::Challenge && !matches!(settings.journey_setup.lesson,openrailsrs_sim::learning::Lesson::Rain|openrailsrs_sim::learning::Lesson::Snow|openrailsrs_sim::learning::Lesson::Fog){settings.journey_setup.lesson=openrailsrs_sim::learning::Lesson::Rain;}Ok(())},
            UiCommand::Lesson(lesson)=>{settings.journey_setup.lesson = *lesson;Ok(())},
            UiCommand::PracticeStop(delta)=>{settings.journey_setup.start_stop=cycle(settings.journey_setup.start_stop,menu.preview.stops.len()+1,*delta);Ok(())},
            UiCommand::PracticeApproach=>{settings.journey_setup.approach = !settings.journey_setup.approach;Ok(())},
            UiCommand::PracticeTraffic=>{settings.journey_setup.traffic = !settings.journey_setup.traffic;Ok(())},
            UiCommand::Coach=>{settings.braking_coach = !settings.braking_coach;Ok(())},
            UiCommand::WaterQuality=>{settings.water_quality=settings.water_quality.next();Ok(())},
            UiCommand::WaterAnimate=>{settings.animated_water = !settings.animated_water;Ok(())},
            UiCommand::WaterFlow(key,field,delta)=>{let flow=settings.water_flows.entry(key.clone()).or_default();match field{0=>flow.heading_deg=(flow.heading_deg+delta).rem_euclid(360.),1=>flow.speed_mps=(flow.speed_mps+delta).clamp(0.,5.),_=>flow.waves = !flow.waves}Ok(())},
            UiCommand::Cab(operation)=>live.as_mut().ok_or("No hay partida activa".into()).and_then(|l|l.session.operate_cab(*operation)),
            UiCommand::WeatherPhase(delta)=>{ui.weather_phase=cycle(ui.weather_phase,settings.weather_track.phases.len(),*delta);Ok(())},
            UiCommand::WeatherEdit(field,delta)=>weather_editor::edit(&mut settings.weather_track,ui.weather_phase,*field,*delta),
            UiCommand::WeatherAdd=>weather_editor::add(&mut settings.weather_track).map(|()|{ui.weather_phase=settings.weather_track.phases.len()-1;}),
            UiCommand::WeatherRemove=>weather_editor::remove(&mut settings.weather_track,ui.weather_phase).map(|()|{ui.weather_phase=ui.weather_phase.min(settings.weather_track.phases.len()-1);}),
            UiCommand::WeatherPreview(delta)=>{ui.weather_preview_s=(ui.weather_preview_s+delta).clamp(0.,604800.);Ok(())},
            UiCommand::WeatherProfileFile(import)=>weather_editor::profile_file(&mut settings.weather_track,*import).map(|path|{ui.weather_phase=0;ui.notice=format!("Perfil {}: {}",if *import{"importado"}else{"guardado"},path.display());}),
            UiCommand::WeatherActivate(enabled)=>{
                settings.weather_profile=if *enabled{WeatherProfile::Edited}else{WeatherProfile::Automatic};
                settings.environment.weather=crate::environment::EnvironmentSource::Manual;menu.environment.weather=crate::environment::EnvironmentSource::Manual;
                if let Some(l)=live.as_mut(){let program=enabled.then_some(settings.weather_track.clone());l.session.state.weather_track=program.clone();for service in &mut l.traffic.services{service.session.state.weather_track=program.clone();}}
                Ok(())
            },
            UiCommand::DispatchPriority(index,delta)=>live.as_mut().ok_or("No hay partida activa".into()).and_then(|l|{
                let session=if *index==0{Some(&mut l.session)}else{l.traffic.services.get_mut(index-1).map(|s|&mut s.session)}.ok_or("El servicio ya no está disponible")?;
                session.dispatcher.priority=(session.dispatcher.priority+delta).clamp(-5,5);Ok(())
            }),
            UiCommand::RewindPractice(seconds)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|study.rewind(l,*seconds).map(|checkpoint|{
                if let Some(c)=checkpoint {c.apply_settings(&mut settings);if let Some(w)=weather.as_mut(){**w=c.restore(l.session.time_s());}}
            })).map(|()|{close_panel(&mut ui,&mut live);}),
            UiCommand::GamepadEnable=>{settings.gamepad.enabled= !settings.gamepad.enabled;Ok(())},
            UiCommand::GamepadProfile=>{let keys=settings.gamepad.profiles.keys().cloned().collect::<Vec<_>>();let i=keys.iter().position(|s|s==&settings.gamepad.selected).unwrap_or(0);settings.gamepad.selected=keys[(i+1)%keys.len()].clone();Ok(())},
            UiCommand::GamepadDevice(delta)=>{let index=settings.gamepad.device.as_ref().and_then(|s|ui.gamepad_devices.iter().position(|d|d==s)).map_or(0,|i|i+1);let index=cycle(index,ui.gamepad_devices.len()+1,*delta);settings.gamepad.device=index.checked_sub(1).and_then(|i|ui.gamepad_devices.get(i).cloned());Ok(())},
            UiCommand::GamepadAxis(i,field,delta)=>settings.gamepad.edit(*i,*field,*delta),
            UiCommand::Incident(choice)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.decide_incident(*choice)),
            UiCommand::RepeatLesson(whole)=>live.as_mut().ok_or("No hay una partida activa".into()).and_then(|l|study.repeat(l,*whole)).map(|()|close_panel(&mut ui,&mut live)),
            UiCommand::HistorySearch=>{ui.history_focus=true;Ok(())},
            UiCommand::HistoryFilter(filter)=>{ui.history_filter= *filter;ui.history_focus=false;Ok(())},
            UiCommand::HistoryRefresh=>{history.request(player_data_dir());Ok(())},
            UiCommand::ResumeHistory(index)=>history.entries.get(*index).ok_or("Partida inexistente".into()).and_then(|entry|SavedGame::prepare_resume(&entry.path)).map(|request|{launch.0=Some(request);ui.panel=PlayerPanel::None;}),
            UiCommand::SelectRoute(index) => {
                choices::select(&mut menu, ChoiceKind::Route, *index);
                ui.choice_search[ChoiceKind::Route.slot()].country = menu.routes.get(*index).map_or(0, |name|menu_country::country(name));
                ui.new_game_step = NewGameStep::Country;
                ui.country_chosen = false;
                ui.new_game_advanced = false;
                open_panel(&mut ui, &mut live, PlayerPanel::NewGame);
                Ok(())
            },
            UiCommand::SelectCountry(index) => menu_country::select(&mut ui, &mut menu, *index),
            UiCommand::NewGameStep(step) => {
                ui.new_game_step = if !ui.country_chosen {NewGameStep::Country} else if matches!(step, NewGameStep::Train|NewGameStep::Environment) && !menu_country::route_available(&ui, &menu) {NewGameStep::Route} else {*step};
                ui.choice_focus = None;
                ui.notice.clear();
                Ok(())
            },
            UiCommand::NewGameAdvanced => {
                ui.new_game_advanced = !ui.new_game_advanced;
                ui.choice_focus = None;
                Ok(())
            },
            UiCommand::PreviewRotate(delta) => { previews.pose.yaw += delta; Ok(()) },
            UiCommand::PreviewZoom(delta) => { previews.pose.zoom = (previews.pose.zoom + delta).clamp(-2.0, 2.0); Ok(()) },
            UiCommand::PreviewCar(delta) => { previews.move_focus(*delta); Ok(()) },
            UiCommand::PreviewAll => { previews.pose = default(); Ok(()) },
            UiCommand::PreviewRouteView => { previews.show_route_map = !previews.show_route_map; Ok(()) },
            UiCommand::SelectChoice(kind, index) => {
                if *kind == ChoiceKind::Route && !menu_country::route_matches(&menu, *index, ui.choice_search[ChoiceKind::Route.slot()].country) {
                    Err("Elegí una ruta del país seleccionado, o cambiá el país.".into())
                } else {
                choices::select(&mut menu, *kind, *index);
                if *kind == ChoiceKind::Consist {
                    train_selection::reveal(&mut ui.choice_search[ChoiceKind::Consist.slot()], &menu, *index, &settings, previews.railway.as_ref());
                }
                ui.choice_focus = None;
                Ok(())
                }
            },
            UiCommand::ShowChoices(kind) => {
                ui.route_picker = *kind;
                ui.choice_focus = None;
                Ok(())
            },
            UiCommand::FocusSearch(kind) => { ui.choice_focus = Some(*kind); Ok(()) },
            UiCommand::ClearSearch(kind) => {
                let search = &mut ui.choice_search[kind.slot()];
                search.query.clear();search.reset_navigation();
                ui.choice_focus = Some(*kind);
                Ok(())
            },
            UiCommand::ChoiceFilter(kind,filter) => {
                let country = ui.choice_search[ChoiceKind::Route.slot()].country;
                choices::cycle_filter(&mut ui.choice_search[kind.slot()],*filter);
                if *kind != ChoiceKind::Consist {ui.choice_search[kind.slot()].country = country;}
                ui.choice_focus=None; Ok(())
            },
            UiCommand::ChoiceSort(kind) => {
                let search = &mut ui.choice_search[kind.slot()];
                search.favorites_first = !search.favorites_first;
                search.reset_navigation();
                ui.choice_focus = None;
                Ok(())
            },
            UiCommand::ToggleFavorite(kind,index) => {
                let count=match kind {ChoiceKind::Route=>menu.routes.len(),ChoiceKind::Service=>menu.services.len(),ChoiceKind::Consist=>menu.consists.len()};
                if *index>=count {Err("La biblioteca cambió; elegí el elemento otra vez".into())} else {
                    let key=choices::favorite_key(&menu,*kind,*index);
                    if !settings.library_favorites.remove(&key) { settings.library_favorites.insert(key); }
                    Ok(())
                }
            },
            UiCommand::ChoicePage(kind, direction) => {
                let count = choices::filtered(&menu, *kind, &ui.choice_search[kind.slot()], &settings).len();
                let search = &mut ui.choice_search[kind.slot()];
                search.page = cycle(search.page, count.div_ceil(choices::PAGE_SIZE), *direction);
                search.cursor = None;
                search.cursor_identity = None;
                ui.choice_focus = None;
                Ok(())
            },
            UiCommand::TrainChoicePage(group, direction) => {
                if *group >= 2 {Err("La lista de trenes ya no está disponible".into())} else {
                    let search = &mut ui.choice_search[ChoiceKind::Consist.slot()];
                    let railway = previews.railway.as_ref();
                    let matches = train_selection::matches(&menu, search, &settings, railway);
                    let entries = matches.iter().copied().filter(|&i| train_selection::assess(&menu,i,railway).group()==*group).collect::<Vec<_>>();
                    if entries.is_empty() {Err("La lista cambió; volvé a elegir el tren.".into())} else {
                    search.train_pages[*group] = cycle(search.train_pages[*group],entries.len().div_ceil(train_selection::PAGE_SIZE),*direction);
                    let index = entries.get(search.train_pages[*group] * train_selection::PAGE_SIZE);
                    search.cursor = index.and_then(|index|matches.iter().position(|i|i==index));
                    search.cursor_identity = index.map(|&i|choices::favorite_key(&menu,ChoiceKind::Consist,i));
                    ui.choice_focus = None;
                    Ok(())
                    }
                }
            },
            UiCommand::LibraryTab(tab) => {
                ui.library_tab = *tab;
                if *tab==LibraryTab::Tools{tools.request(crate::library_tools::Action::Scan)}else{Ok(())}
            },
            UiCommand::SettingsTab(tab) => {
                ui.settings_tab = *tab;
                ui.awaiting_key = None;
                Ok(())
            },
            UiCommand::Save(slot)=>if let Some(l)=live.as_mut(){
                camera.cameras.single().map_err(|_|"Cámara no disponible".into()).and_then(|(orbit, fly, transform)| {
                    let mut saved = SavedCamera::capture(*camera.follow, orbit, &camera.look, &camera.origin);
                    saved.pose = Some(crate::saved_game::SavedCameraPose {
                        fly: *camera.mode == crate::camera::CameraMode::Fly,
                        position: (transform.translation + camera.origin.shift).to_array(),
                        rotation: transform.rotation.to_array(), fly_yaw: fly.yaw, fly_pitch: fly.pitch,
                        driver_eyepoint: camera.driver.eyepoint_index, cab2d_view: camera.cab2d.view_index,
                        passenger_car_slot: camera.passenger.car_slot, passenger_view: camera.passenger.view_index,
                        passenger_car: camera.passenger.consist_car, passenger_head: camera.passenger.head_msts.to_array(),
                        passenger_look: [camera.passenger.look_pitch, camera.passenger.look_yaw, camera.passenger.pitch_limit, camera.passenger.yaw_limit],
                    });
                    SavedGame::save(l, &content, saved, &slot_path(*slot), weather.as_deref(),Some(&settings))
                })
                    .map(|()|{ui.notice=format!("Partida guardada en la ranura {} · {:.0} m · {:.1} {}",slot+1,l.session.state.odometer_m,settings.display_speed_mps(l.session.velocity_mps()),settings.speed_unit_label());})
            }else{Err("No hay una partida activa".into())},
            UiCommand::Load(slot)=> {
                SavedGame::prepare_resume(&slot_path(*slot)).map(|request| {
                    launch.0=Some(request);
                    ui.notice="Restaurando ruta, formaciones y partida guardada".into();
                })
            },
            UiCommand::Cycle(field,delta)=>{match field {
                MenuField::Path=>menu.path=cycle(menu.path,menu.paths.len()+1,*delta),
                MenuField::Time=>menu.start_time_s=(menu.start_time_s+f64::from(*delta)*900.0).rem_euclid(86400.0),
                MenuField::Season=>menu.season=cycle(menu.season,4,*delta),
                MenuField::Weather=>{
                    menu.weather=PlayerWeather::ALL[cycle(PlayerWeather::ALL.iter().position(|w|*w==menu.weather).unwrap_or(0),PlayerWeather::ALL.len(),*delta)];
                    menu.environment.manual_weather=menu.weather;
                    if settings.weather_profile != WeatherProfile::RandomJourney {settings.weather_profile=WeatherProfile::Automatic;}
                },
                MenuField::TimeSource=>menu.environment.time=menu.environment.time.next(),
                MenuField::WeatherSource=>WeatherMode::selected(menu.environment,settings.weather_profile).cycle(*delta).apply(&mut menu.environment,&mut settings.weather_profile),
                MenuField::WeatherIntensity=>settings.weather_profile=settings.weather_profile.cycle_intensity(menu.weather,*delta),
                MenuField::WeatherPace=>settings.weather_pace=settings.weather_pace.cycle(*delta),
                MenuField::WeatherSeed=>settings.weather_seed=settings.weather_seed.wrapping_add_signed(*delta),
            }settings.environment=menu.environment;ui.notice.clear();Ok(())},
            UiCommand::NoteTab(tab)=>{ui.notebook_tab= *tab;Ok(())},UiCommand::Advanced(page)=>{ui.advanced_page= *page;Ok(())},
            UiCommand::SelectCar(car)=>{ui.selected_car= *car;Ok(())},
            UiCommand::Car(action)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.operate_car(ui.selected_car,*action)).map(|()|{ui.notice="Operación aplicada a la formación".into();}),
            UiCommand::Yard(command)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|{let l=&mut **l;l.traffic.command_yard(&mut l.session,command.clone())}).map(|()|{ui.notice="Orden de patio aplicada; cerrá esta ventana para continuar el movimiento".into();}),
            UiCommand::Pantograph(vehicle,collector)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.toggle_collector(*vehicle,*collector)).map(|()|{ui.notice="Mando aplicado al pantógrafo seleccionado".into();}),
            UiCommand::EquipmentMotor(vehicle,motor,action)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.operate_motor(*vehicle,*motor,*action)),
            UiCommand::TractionSource(vehicle,source)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.select_traction_source(*vehicle,*source)),
            UiCommand::ElectricBrake(delta)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|{let c=(l.session.state.electric_brake_command+delta).clamp(0.,1.);l.session.set_electric_brake(c)}),
            UiCommand::DieselEngine(vehicle)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.toggle_diesel_engine(*vehicle)),
            UiCommand::Sander=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.toggle_sander()),
            UiCommand::Steam(command)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.steam_command(*command)),
            UiCommand::SteamVehicle(vehicle,command)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|openrailsrs_sim::steam_equipment::command_vehicle(&mut l.session.state,*vehicle,*command)),
            UiCommand::SteamRegulator(vehicle,value)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|openrailsrs_sim::steam_equipment::set_local_regulator(&mut l.session.state,*vehicle,*value)),
            UiCommand::RackEngage(vehicle,value)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.state.rack.request(*vehicle,*value)),
            UiCommand::Derailment(value)=>live.as_mut().ok_or("No hay partida".into()).map(|l|l.session.set_derailment_enabled(*value)),
            UiCommand::Irregularities(value)=>live.as_mut().ok_or("No hay partida".into()).map(|l|l.session.set_vertical_irregularities_enabled(*value)),
            UiCommand::BeginRefill=>live.as_mut().ok_or("No hay partida".into()).and_then(|l| {
                let target = refills.as_ref().and_then(|r|r.0.first()).ok_or("Alineá la toma del vehículo con un cargador o abastecedor compatible; no hay uno al alcance".to_string())?;
                l.session.begin_refill(target.station.clone(), target.vehicle, target.distance_m, target.width_m)
            }).map(|()| {ui.notice="Abastecimiento iniciado; Cancelar desconecta la toma".into();}),
            UiCommand::BeginUnload=>live.as_mut().ok_or("No hay partida".into()).and_then(|l| {
                let target=refills.as_ref().and_then(|r|r.0.iter().find(|t|l.session.cargo_load_kg(t.vehicle).is_some())).ok_or("Alineá el vagón con un descargador compatible; no hay uno al alcance".to_string())?;
                l.session.begin_unload(target.station.clone(),target.vehicle,target.distance_m,target.width_m)
            }).map(|()|{ui.notice="Descarga iniciada; se respeta el retardo del vagón".into();}),
            UiCommand::CancelRefill=>live.as_mut().ok_or("No hay partida".into()).map(|l|l.session.cancel_refill()),
            UiCommand::SecureTail=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|{
                for i in ui.selected_car+1..l.session.formation.coupled_count {
                    if !l.session.formation.cars[i].handbrake {l.session.operate_car(i,CarOperation::Handbrake)?;}
                }ui.notice="Frenos de mano aplicados a la sección posterior".into();Ok(())}),
            UiCommand::IndependentApply=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|{let command=l.session.state.brake_system.independent_command+0.1;l.session.set_independent_brake(command)}),
            UiCommand::IndependentRelease=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|{let command=l.session.state.brake_system.independent_command-0.1;l.session.set_independent_brake(command)}),
            UiCommand::Gear(delta)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.shift_gear(*delta)),
            UiCommand::EmergencyReset=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.reset_emergency()),
            UiCommand::HotelMode=>live.as_mut().ok_or("No hay partida".into()).map(|l|{l.session.state.power_supply.hotel_mode = l.session.state.power_supply.hotel_mode.next();}),
            UiCommand::Uncouple=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.uncouple_after(ui.selected_car)).map(|()|{ui.notice="Sección posterior desacoplada y estacionada".into();}),
            UiCommand::Recouple=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.recouple()).map(|()|{ui.notice="Enganche acoplado; reconectá la manguera, abrí las llaves y soltá los frenos de mano".into();}),
            UiCommand::RecoupleSection(id,end)=>live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.recouple_section(id,*end)).map(|()|{ui.notice=format!("Sección {id} recogida; reconectá frenos y soltá los frenos de mano");}),
            UiCommand::MapPick(selection)=>{ui.map_selection=Some(selection.clone());Ok(())},
            UiCommand::DispatchSignal(aspect)=>if let Some(MapSelection::Signal(id))=ui.map_selection.clone(){live.as_mut().ok_or("No hay partida".into()).and_then(|l|l.session.dispatch_signal(&id,*aspect)).map(|()|{ui.notice="Orden de señal aplicada".into();})}else{Err("Seleccioná una señal en el mapa".into())},
            UiCommand::DispatchSwitch=>if let Some(MapSelection::Switch(id))=ui.map_selection.clone(){live.as_mut().ok_or("No hay partida".into()).and_then(|l|{let l=&mut **l;l.traffic.dispatch_switch(&mut l.session,&id)}).map(|()|{ui.notice="Cambio e itinerario actualizados".into();})}else{Err("Seleccioná un cambio en el mapa".into())},
            UiCommand::Zoom(factor)=>{ui.map_scale=(ui.map_scale*factor).clamp(0.002,2.0);Ok(())},
            UiCommand::Pan(delta)=>{let scale=ui.map_scale;ui.map_center+= *delta/scale;Ok(())},
            UiCommand::FitMap=>{ui.map_initialized=false;Ok(())},
            UiCommand::Setting(field,step)=>{match field {
                SettingField::SeatHeight | SettingField::SeatBack | SettingField::WipeScale | SettingField::CabReset => {
                    if let Some(path) = &cab.cvf_path {
                        let profile = settings.cab_profile_mut(path);
                        match field {
                            SettingField::SeatHeight => profile.seat_height_m=(profile.seat_height_m+step).clamp(-0.4,0.4),
                            SettingField::SeatBack => profile.seat_back_m=(profile.seat_back_m+step).clamp(-0.4,0.4),
                            SettingField::WipeScale => profile.wipe_scale=(profile.wipe_scale+step).clamp(0.6,1.4),
                            _ => { *profile=default(); *camera.look=default(); },
                        }
                    }
                },
                SettingField::Difficulty(profile)=>profile.apply(&mut settings),
                SettingField::Temperature=>settings.ambient_temperature_c=Some((settings.ambient_temperature_c.unwrap_or(20.0)+step).clamp(-45.0,45.0)),
                SettingField::TemperatureAuto=>settings.ambient_temperature_c=None,
                SettingField::SkyDate=>{if let Ok(date)=settings.sky_date.parse::<jiff::civil::Date>() {let next=if *step<0. {date.yesterday()}else{date.tomorrow()}; if let Ok(next)=next && (1900..=2100).contains(&next.year()) {settings.sky_date=next.to_string();}}},
                SettingField::CabZone(zone)=>{ if let Some(path)=&cab.cvf_path {let profile=settings.cab_profile_mut(path);let value=match zone {0=>&mut profile.instrument_light,1=>&mut profile.console_light,_=>&mut profile.interior_light};*value=(*value+step).clamp(0.0,1.0);}},
                SettingField::QuickStations=>settings.quick_station_practice= !settings.quick_station_practice,
                SettingField::StrictService=>settings.strict_service= !settings.strict_service,
                SettingField::TrafficBrakeAssistance=>settings.traffic_brake_assistance= !settings.traffic_brake_assistance,
                SettingField::Distance=>settings.view_distance_m=(settings.view_distance_m+step).clamp(500.0,4000.0),
                SettingField::Fov=>settings.cab_fov_deg=(settings.cab_fov_deg+step).clamp(35.0,90.0),
                SettingField::Scale=>settings.ui_scale=(settings.ui_scale+step).clamp(0.8,1.5),
                SettingField::AutomaticCant=>settings.automatic_cant= !settings.automatic_cant,
                SettingField::AdaptiveGraphics=>settings.quality_limits.enabled= !settings.quality_limits.enabled,
                SettingField::QualityTarget=>settings.quality_limits.target_fps=match settings.quality_limits.target_fps{n if n<30=>30,n if n<60=>60,n if n<90=>90,_=>30},
                SettingField::QualityMin=>settings.quality_limits.min_level=(settings.quality_limits.min_level as f32+step).clamp(0.,settings.quality_limits.max_level as f32) as u8,
                SettingField::QualityMax=>settings.quality_limits.max_level=(settings.quality_limits.max_level as f32+step).clamp(settings.quality_limits.min_level as f32,3.) as u8,
                SettingField::ProjectedLod=>settings.projected_lod= !settings.projected_lod,
                SettingField::CabLodPixels=>settings.lod_pixels_cab=(settings.lod_pixels_cab+step).clamp(24.,512.),
                SettingField::ExteriorLodPixels=>settings.lod_pixels_exterior=(settings.lod_pixels_exterior+step).clamp(24.,512.),
                SettingField::ContactShadows=>settings.contact_shadow_quality=(settings.contact_shadow_quality+1)%3,
                SettingField::ImprovedTransparency=>settings.improved_transparency = !settings.improved_transparency,
                SettingField::LightBudget=>settings.light_budget=if settings.light_budget>=64{8}else{settings.light_budget+8},
                SettingField::Shadows=>settings.shadows= !settings.shadows,SettingField::Fog=>settings.fog= !settings.fog,
                SettingField::Units=>settings.toggle_speed_units(),
                SettingField::FogQuality=>settings.fog_quality=settings.fog_quality.next(),
                SettingField::WeatherExecution=>settings.weather_execution=settings.weather_execution.next(),
                SettingField::WeatherQuality=>settings.weather_quality=settings.weather_quality.next(),
                SettingField::WeatherBudget=>settings.weather_particle_budget=match settings.weather_particle_budget {n if n<1024=>1024,n if n<2048=>2048,n if n<4096=>4096,n if n<8192=>8192,_=>512},
                SettingField::WeatherProfile=>{
                    let selected=if live.is_some(){content.environment.manual_weather}else{menu.weather};
                    settings.weather_profile=settings.weather_profile.cycle_intensity(selected,if *step<0. { -1 } else { 1 });
                },
                SettingField::WeatherPace=>settings.weather_pace=settings.weather_pace.cycle(if *step<0. { -1 } else { 1 }),
                SettingField::WeatherSeed=>settings.weather_seed=settings.weather_seed.wrapping_add_signed(if *step<0. { -1 } else { 1 }),
                SettingField::SceneryProfile=>settings.scenery_profile=settings.scenery_profile.next(),
                SettingField::SceneryQuality=>settings.scenery_quality=settings.scenery_quality.next(),
                SettingField::TrainEffectsEnabled=>settings.train_effects_enabled = !settings.train_effects_enabled,
                SettingField::TrainEffectExecution=>settings.train_effect_execution=settings.train_effect_execution.next(),
                SettingField::TrainMotion=>settings.train_motion=settings.train_motion.next(),
                SettingField::HeadMotion=>settings.head_motion=(settings.head_motion+step).clamp(0.0,1.0),
                SettingField::DeskMotion=>settings.desk_motion=(settings.desk_motion+step).clamp(0.0,1.0),
                SettingField::TunnelExposure=>settings.tunnel_exposure_ev=(settings.tunnel_exposure_ev+step).clamp(0.0,3.0),
                SettingField::TimeSource=>{content.environment.time=if live.is_some(){content.environment.time.next()}else{menu.environment.time.next()};menu.environment.time=content.environment.time;settings.environment.time=content.environment.time;},
                SettingField::WeatherSource=>{
                    if live.is_none(){content.environment=menu.environment;}
                    WeatherMode::selected(content.environment,settings.weather_profile).cycle(1).apply(&mut content.environment,&mut settings.weather_profile);
                    menu.environment=content.environment;settings.environment=content.environment;
                },
                SettingField::ManualWeather=>{
                    if live.is_none(){content.environment=menu.environment;}
                    let selected=PlayerWeather::ALL[cycle(PlayerWeather::ALL.iter().position(|w|*w==content.environment.manual_weather).unwrap_or(0),PlayerWeather::ALL.len(),1)];
                    content.environment.manual_weather=selected;content.environment.weather=crate::environment::EnvironmentSource::Manual;
                    if settings.weather_profile != WeatherProfile::RandomJourney {settings.weather_profile=WeatherProfile::Automatic;}
                    content.weather=selected;menu.weather=selected;menu.environment=content.environment;settings.environment=content.environment;
                },
                SettingField::Lightning=>settings.lightning= !settings.lightning,
                SettingField::Renderer=>settings.renderer=settings.renderer.next(),
                SettingField::Audio=>settings.audio_enabled= !settings.audio_enabled,
                SettingField::Volume=>settings.audio_volume=(settings.audio_volume+step).clamp(0.0,1.0),
                SettingField::AudioGroup(group)=>{ let gain=&mut settings.audio_mix.gains[group.index()]; *gain=(*gain+step).clamp(0.0,1.0); },
            }ui.notice="Vista previa aplicada; pulsá Guardar ajustes para conservarla".into();Ok(())},
            UiCommand::Rebind(action)=>{ui.awaiting_key=Some(*action);ui.notice=format!("Pulsá la nueva tecla para {} · Esc cancela",action.label());Ok(())},
            UiCommand::DefaultKeys=>{settings.keys=PlayerSettings::default().keys;ui.notice="Controles predeterminados restaurados".into();Ok(())},
            UiCommand::SaveSettings=>settings.save(&player_data_dir().join("settings.json")).map(|()|{ui.notice="Ajustes guardados".into();}),
        };
        if let Err(error) = result {
            ui.notice = error;
        }
        if shared && let Some(live) = live.as_mut() {
            live.paused = paused;
        }
        ui.rebuild = true;
    }
}
fn network_read_only_command(command: &UiCommand) -> bool {
    matches!(
        command,
        UiCommand::MultiplayerOpen
            | UiCommand::Open(_)
            | UiCommand::Close
            | UiCommand::Exit
            | UiCommand::ReturnMenu
            | UiCommand::SelectCar(_)
            | UiCommand::NoteTab(_)
            | UiCommand::Advanced(_)
            | UiCommand::MapPick(_)
            | UiCommand::Zoom(_)
            | UiCommand::Pan(_)
            | UiCommand::FitMap
            | UiCommand::SettingsTab(_)
            | UiCommand::Setting(
                SettingField::Units
                    | SettingField::Scale
                    | SettingField::Fov
                    | SettingField::Audio
                    | SettingField::Volume
                    | SettingField::AudioGroup(_),
                _
            )
            | UiCommand::SaveSettings
            | UiCommand::Rebind(_)
            | UiCommand::DefaultKeys
    )
}
const QUICK_START_COLOR: Color = Color::srgb(0.035, 0.34, 0.31);
fn capture_ui_pointer(
    buttons: Query<(&Hovered, Has<Pressed>), With<Button>>,
    mut pointer: ResMut<UiPointerCapture>,
    mut colors: Query<(&Hovered, Has<Pressed>, &UiCommand, &mut BackgroundColor)>,
) {
    pointer.0 = buttons
        .iter()
        .any(|(hovered, pressed)| hovered.0 || pressed);
    for (hovered, pressed, command, mut color) in &mut colors {
        if matches!(command, UiCommand::MapPick(_)) {
            continue;
        }
        let next = if pressed {
            ACCENT
        } else if hovered.0 {
            Color::srgb(0.18, 0.30, 0.40)
        } else if matches!(command, UiCommand::QuickStart) {
            QUICK_START_COLOR
        } else {
            FIELD
        };
        if color.0 != next {
            color.0 = next;
        }
    }
}

#[derive(SystemParam)]
struct EditorPanels<'w> {
    service: Res<'w, crate::service_builder::ServiceBuilder>,
    campaigns: Res<'w, crate::campaign_play::CampaignPlay>,
    recording: Res<'w, crate::incident_recording::IncidentRecording>,
}
fn build_panel(
    mut commands: Commands,
    mut ui: ResMut<PlayerUiState>,
    menu: Res<PlayerLaunchMenu>,
    downloads: Res<crate::official_content::OfficialContent>,
    settings: Res<PlayerSettings>,
    live: Option<Res<LiveDrive>>,
    content: Res<ActivePlayerContent>,
    cab: Res<crate::cab_cvf::CabCvfState>,
    previews: Option<Res<previews::Previews>>,
    history: Res<crate::save_history::SaveHistory>,
    tools: Res<crate::library_tools::LibraryTools>,
    formation: Res<crate::formation_builder::FormationBuilder>,
    editor: EditorPanels,
    water: Query<&crate::water::WaterSurface>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
) {
    let EditorPanels {
        service,
        campaigns,
        recording,
    } = editor;
    let compact = windows.iter().next().is_some_and(|window| {
        window.height() / settings.ui_scale < 540.0 || window.width() / settings.ui_scale < 700.0
    });
    if ui.compact_layout != compact {
        ui.compact_layout = compact;
        ui.rebuild = true;
    }
    if !ui.rebuild {
        return;
    }
    ui.rebuild = false;
    if let Some(root) = ui.root.take() {
        commands.entity(root).despawn();
    }
    if ui.panel == PlayerPanel::None {
        return;
    }
    let Some(camera) = ui.camera else { return };
    if ui.panel == PlayerPanel::Map
        && !ui.map_initialized
        && let Some(l) = live.as_ref()
    {
        fit_map(&mut ui, &l.session);
    }
    let panel = ui.panel;
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(if compact { 2.0 } else { 6.0 }),
                right: Val::Percent(if compact { 2.0 } else { 6.0 }),
                top: Val::Percent(if compact { 2.0 } else { 6.0 }),
                bottom: Val::Percent(if compact { 2.0 } else { 6.0 }),
                padding: UiRect::all(Val::Px(if compact { 8.0 } else { 18.0 })),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(if compact { 5.0 } else { 8.0 }),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(BG),
            UiTargetCamera(camera),
            ZIndex(1000),
            Name::new("player-menu"),
        ))
        .with_children(|p| {
            row(p, |p| {
                label(
                    p,
                    match panel {
                        PlayerPanel::Menu => "openrailsrs",
                        PlayerPanel::NewGame => "Crear partida",
                        PlayerPanel::Continue => "Continuar",
                        PlayerPanel::Content => "Biblioteca",
                        PlayerPanel::MissingResources => "Detalle de recursos",
                        PlayerPanel::Pause => "PARTIDA EN PAUSA",
                        PlayerPanel::Notebook => "LIBRETA DEL SERVICIO",
                        PlayerPanel::Formation => "OPERACIONES DE LA FORMACIÓN",
                        PlayerPanel::Yard => "PATIO Y MANIOBRAS",
                        PlayerPanel::Map => "MAPA Y DESPACHADOR",
                        PlayerPanel::Advanced => "HUD AVANZADO",
                        PlayerPanel::Traction => "VAPOR Y DIÉSEL · CONTROLES",
                        PlayerPanel::Settings => "AJUSTES",
                        PlayerPanel::Practice => "CONDUCCIÓN Y PRÁCTICA",
                        PlayerPanel::Report => "INFORME DEL VIAJE",
                        PlayerPanel::WeatherEditor => "EVOLUCIÓN METEOROLÓGICA",
                        PlayerPanel::Water => "CORRIENTES Y ONDAS",
                        PlayerPanel::ServiceEditor=>"CREAR Y EDITAR SERVICIOS",
                        PlayerPanel::Campaigns=>"CAMPAÑAS Y JORNADAS",
                        PlayerPanel::FormationEditor=>"ARMAR FORMACIÓN",
                        PlayerPanel::VehicleProfile=>"AJUSTES PROPIOS DEL TREN",
                        PlayerPanel::IssueReport=>"INFORME DE ERROR",
                        _ => "AYUDA Y CONTROLES",
                    },
                    if compact { 18.0 } else { 22.0 },
                    ACCENT,
                );
                if panel != PlayerPanel::Menu {
                    button(
                        p,
                        if ui.in_start_menu { "Volver · Esc" } else { "Cerrar · Esc" },
                        UiCommand::Close,
                    );
                }
                if matches!(panel, PlayerPanel::Menu | PlayerPanel::NewGame) {
                    button(p, if ui.new_game_advanced {"Ocultar avanzadas"} else {"Avanzadas"}, UiCommand::NewGameAdvanced);
                }
            });
            match panel {
                PlayerPanel::NewGame => launcher::build_steps(p, &ui),
                PlayerPanel::Content => launcher::build_library_tabs(p, ui.library_tab),
                PlayerPanel::Settings => launcher::build_settings_tabs(p, ui.settings_tab),
                _ => {}
            }
            p.spawn((
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(if compact { 6.0 } else { 12.0 }),
                    ..default()
                },
                ScrollPosition::default(),
                PlayerScroll,
                Name::new("player-scroll"),
            ))
            .with_children(|p| match panel {
                PlayerPanel::Menu => {launcher::build_home(p,&menu,previews.as_ref().and_then(|v|v.railway.as_ref()));if ui.new_game_advanced {button(p,"Multijugador · conductores y despachador",UiCommand::MultiplayerOpen);}},
                PlayerPanel::Campaigns => campaigns::build(p,&campaigns),
                PlayerPanel::NewGame => launcher::build_new_game(p, &ui, &menu, &settings, previews.as_deref()),
                PlayerPanel::Continue => launcher::build_continue(p,&ui,&history),
                PlayerPanel::Content => {
                    library::build_inputs(p,&ui,&downloads,&tools);
                    if ui.library_tab==LibraryTab::Tools {
                        label(p,"Instalaciones originales compartidas",18.,TEXT);
                        label(p,"Se usan sólo al faltar una referencia nativa. No se buscan archivos fuera de estas instalaciones ni se descargan reemplazos.",12.,MUTED);
                        for (index,(root,name)) in menu.original_installations().iter().enumerate(){
                            button(p,format!("{} {}",if settings.shared_installations.contains(root){"●"}else{"○"},name.chars().take(64).collect::<String>()),UiCommand::LinkInstallation(index));
                            library::path_label(p,root);
                        }
                        for root in &settings.shared_installations{if !root.is_dir(){label(p,format!("Instalación no disponible: {}",root.display()),12.,CAUTION);}}
                    }
                    launcher::build_library(p, ui.library_tab, &downloads, &menu, &tools);
                },
                PlayerPanel::MissingResources => {
                    row(p, |p| {
                        button(p, "Reauditar esta formación", UiCommand::MissingAudit);
                    });
                    label(p, menu.consist_status(), 13.0, TEXT);
                    content_diagnostics(p, &menu, true);
                }
                PlayerPanel::Pause => {
                    if let Some(l) = live.as_ref() {
                        label(
                            p,
                            format!(
                                "{}\n{} · {:.0} m · {:.1} {}",
                                l.session.scenario_name,
                                clock(l.clock_time_s()),
                                l.session.state.odometer_m,
                                settings.display_speed_mps(l.session.velocity_mps()),
                                settings.speed_unit_label()
                            ),
                            17.0,
                            TEXT,
                        );
                    }
                    button(p, "Continuar la partida", UiCommand::Close);
                    label(
                        p,
                        "GUARDADO · conserva física, servicio, puertas, formación y cámara",
                        13.0,
                        MUTED,
                    );
                    for slot in 0..3 {
                        row(p, |p| {
                            button(p, format!("Guardar {}", slot + 1), UiCommand::Save(slot));
                            button(p, format!("Cargar {}", slot + 1), UiCommand::Load(slot));
                            label(p, save_label(slot), 12.0, MUTED);
                        });
                    }
                    row(p, |p| {
                        button(p, "Ajustes", UiCommand::Open(PlayerPanel::Settings));
                        button(p, "Libreta", UiCommand::Open(PlayerPanel::Notebook));
                        button(p,"Informe de error",UiCommand::Open(PlayerPanel::IssueReport));
                        button(p, "Menú de inicio", UiCommand::ReturnMenu);
                        button(p, "Salir", UiCommand::Exit);
                    });
                }
                PlayerPanel::Notebook => {
                    row(p,|p|{if recording.active(){button(p,"Detener y guardar registro",UiCommand::RecordStop);}else{button(p,"Grabar incidencia",UiCommand::RecordStart);}
                    if recording.latest.is_some()&&!recording.busy(){button(p,"Reproducir último registro",UiCommand::RecordVerify);}});
                    label(p,&recording.status,12.,MUTED);
                    row(p, |p| {
                        for (tab, name) in ["Briefing", "Horarios", "Evaluación"].iter().enumerate()
                        {
                            button(p, *name, UiCommand::NoteTab(tab));
                        }
                    });
                    if let Some(l)=live.as_deref(){
                        let announcements=&l.session.state.announcements;
                        if !announcements.package.events.is_empty(){label(p,format!("Anuncios: {} · {} · {}",announcements.package.author,announcements.package.license,announcements.package.source),12.,MUTED);}
                        for a in &announcements.recent{label(p,format!("{:.0} s · {}",a.time_s,a.text),13.,TEXT);}
                        let ops=&l.session.state.rail_operations;
                        label(p,&ops.notice,14.,CAUTION);
                        for (i,state) in &ops.connections{label(p,format!("Conexión {}: {state}",i+1),13.,TEXT);}
                        if ops.pending_incident.is_some(){row(p,|p|{
                            button(p,"Esperar al servicio",UiCommand::Incident(openrailsrs_sim::rail_operations::IncidentChoice::Wait));
                            button(p,"Continuar con penalización",UiCommand::Incident(openrailsrs_sim::rail_operations::IncidentChoice::Continue));
                        });}
                        for work in &ops.definition.works{label(p,format!("Obra {} · {}: {:.0}–{:.0} m · límite {:.0} km/h · {:.0}–{:.0} s · sentido {}",work.id,work.edge,work.start_m,work.end_m,work.speed_kmh,work.start_s,work.end_s,work.direction),12.,CAUTION);}
                    }
                    dynamic(p, DynamicText::Notebook, 14.0);
                    button(p, "Gráficas e incidencias", UiCommand::Open(PlayerPanel::Report));
                    button(p, "Ejercicio y repetición", UiCommand::Open(PlayerPanel::Practice));
                }
                PlayerPanel::Practice => study::build_practice(p,&settings,&menu,live.as_deref()),
                PlayerPanel::Report => study::build_report(p,live.as_deref(),&settings),
                PlayerPanel::WeatherEditor => weather_editor::build(p,&ui,&settings),
                PlayerPanel::ServiceEditor => service_editor::build(p,&service),
                PlayerPanel::FormationEditor => formation_editor::build(p,&formation,&menu,previews.as_deref()),
                PlayerPanel::Water => {
                    button(p,format!("Calidad del agua · {}",settings.water_quality.label()),UiCommand::WaterQuality);
                    label(p,"La calidad baja automáticamente cuando falta memoria gráfica.",12.,MUTED);
                    button(p,format!("Animación del agua: {}",yes(settings.animated_water)),UiCommand::WaterAnimate);
                    let keys:std::collections::BTreeSet<_>=water.iter().map(|s|s.key.clone()).collect();
                    if keys.is_empty(){label(p,"Iniciá una partida cerca de un río o canal para elegir sus superficies.",14.,TEXT);}
                    for key in keys.into_iter().take(32){let flow=settings.water_flows.get(&key).cloned().unwrap_or_default();
                        label(p,key.rsplit('/').next().unwrap_or(&key),14.,ACCENT);
                        row(p,|p|{label(p,format!("Dirección {:.0}° · velocidad {:.2} m/s",flow.heading_deg,flow.speed_mps),13.,TEXT);button(p,"Dirección −15°",UiCommand::WaterFlow(key.clone(),0,-15.));button(p,"+15°",UiCommand::WaterFlow(key.clone(),0,15.));button(p,"Velocidad −0.1",UiCommand::WaterFlow(key.clone(),1,-0.1));button(p,"+0.1",UiCommand::WaterFlow(key.clone(),1,0.1));button(p,format!("Ondas {}",yes(flow.waves)),UiCommand::WaterFlow(key,2,0.));});
                    }
                    button(p,"Guardar ajustes",UiCommand::SaveSettings);
                    label(p,"Cada sector conserva altura y textura originales. Dirección y velocidad usan el mismo reloj durante pausa y cambios de origen.",13.,MUTED);
                },
                PlayerPanel::Formation => {
                    if let Some(l) = live.as_ref() {
                        button(p,"Patio, mesas y clasificación",UiCommand::Open(PlayerPanel::Yard));
                        build_formation(p, &ui, l);
                        for d in l.traffic.yard_inventory(&l.session) {label(p,format!("Destino {} · {} · {}",d.destination,d.id,d.reason),14.,if d.accepted {GOOD}else{CAUTION});}
                        for (index,service) in l.traffic.services.iter().enumerate(){if service.departed && !service.session.arrived {button(p,format!("Tomar control: {} · {:.0} km/h",service.id,service.session.velocity_mps()*3.6),UiCommand::TakeControl(index));}}
                        for (index,service) in l.traffic.services.iter().enumerate(){if service.session.velocity_mps()<0.1 {row(p,|p|{button(p,format!("Recoger {} detrás",service.id),UiCommand::CoupleService(index,openrailsrs_sim::sections::CouplingEnd::Rear));button(p,format!("Recoger {} delante",service.id),UiCommand::CoupleService(index,openrailsrs_sim::sections::CouplingEnd::Front));});}}
                        if let Some(status)=l.session.depot_status(){label(p,status,14.,ACCENT);for d in &l.session.state.rail_operations.definition.depots {button(p,format!("Mantenimiento en {}",d.id),UiCommand::DepotWork(d.id.clone()));}}
                        if let Some(status)=l.session.shunting_authority_status(){label(p,status,14.,CAUTION);}
                    }
                }
                PlayerPanel::Map => {
                    if let Some(l) = live.as_ref() {
                        build_map(p, &ui, l);
                    }
                }
                PlayerPanel::Yard => {
                    if let Some(l) = live.as_ref() { operational_yards::build(p,l); }
                }
                PlayerPanel::Advanced => {
                    row(p, |p| {
                        for (page, name) in ADVANCED_PAGES.iter().enumerate() {
                            button(p, *name, UiCommand::Advanced(page));
                        }
                    });
                    dynamic(p, DynamicText::Advanced, 13.0);
                }
                PlayerPanel::Settings => {button(p,"Multijugador · sesión y roles",UiCommand::MultiplayerOpen);build_settings(
                    p,
                    ui.settings_tab,
                    &settings,
                    if live.is_some() {
                        content.environment
                    } else {
                        menu.environment
                    },
                    cab.cvf_path.as_deref(),
                );},
                PlayerPanel::Traction => {
                    if let Some(l) = live.as_ref() { build_traction(p, &l.session); }
                }
                PlayerPanel::Help => {
                    dynamic(p, DynamicText::Help, 14.0);
                }
                PlayerPanel::VehicleProfile=>vehicle_profiles::build(p,&ui,&menu,&settings),
                PlayerPanel::IssueReport=>{
                    button(p,"Preparar diagnóstico",UiCommand::BugPrepare);
                    dynamic(p,DynamicText::IssueReport,13.);
                    row(p,|p|{button(p,"Tomar captura sin menú ni HUD",UiCommand::BugCapture);button(p,"Copiar texto revisado",UiCommand::BugCopy);button(p,"Abrir formulario en GitHub",UiCommand::BugShare);});
                    label(p,"El formulario se abre en el navegador; revisá la descripción y adjuntá la captura antes de enviarlo.",13.,MUTED);
                },
                PlayerPanel::None => {}
            });
            match panel {
                PlayerPanel::NewGame => launcher::build_launch_footer(p, &ui, &menu, &settings, previews.as_deref()),
                PlayerPanel::Menu => { button(p, "Salir", UiCommand::Exit); }
                PlayerPanel::Settings => {
                    row(p, |p| {
                        button(p, "Guardar ajustes", UiCommand::SaveSettings);
                        if ui.settings_tab == SettingsTab::Controls {
                            button(p, "Restablecer controles", UiCommand::DefaultKeys);
                        }
                    });
                }
                _ => {}
            }
            let status = label(
                p,
                if ui.notice.is_empty() {
                    if panel == PlayerPanel::MissingResources {
                        "Después de copiar archivos, pulsá Reauditar esta formación para actualizar el diagnóstico."
                    } else if panel == PlayerPanel::Help && !ui.in_start_menu {
                        "Partida en pausa · Usá la rueda para ver todos los controles"
                    } else if ui.in_start_menu {
                        ""
                    } else {
                        "La partida queda pausada mientras esta ventana está abierta"
                    }
                } else {
                    &ui.notice
                },
                13.0,
                CAUTION,
            );
            p.commands().entity(status).insert(DynamicText::Status);
        })
        .id();
    ui.root = Some(root);
    let _ = &content;
}
fn selector(p: &mut ChildSpawnerCommands<'_>, name: &str, value: String, field: MenuField) {
    row(p, |p| {
        p.spawn(Node {
            width: Val::Px(150.0),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|p| {
            label(p, name, 14.0, MUTED);
        });
        button(p, "‹", UiCommand::Cycle(field, -1));
        p.spawn(Node {
            flex_grow: 1.0,
            min_width: Val::Px(0.0),
            flex_basis: Val::Px(0.0),
            ..default()
        })
        .with_children(|p| {
            label(p, value, 15.0, TEXT);
        });
        button(p, "›", UiCommand::Cycle(field, 1));
    });
}
fn content_diagnostics(p: &mut ChildSpawnerCommands<'_>, menu: &PlayerLaunchMenu, full: bool) {
    label(
        p,
        format!(
            "Biblioteca escribible: {}",
            openrailsrs_content::content_dir().display()
        ),
        12.,
        MUTED,
    );
    row(p, |p| {
        button(
            p,
            "Abrir carpeta del escenario",
            UiCommand::ContentFolder(None),
        );
        button(p, "Copiar diagnóstico", UiCommand::CopyContentDiagnostics);
        if !full && !menu.consists.is_empty() {
            button(p, "Revisar archivos otra vez", UiCommand::MissingAudit);
        }
    });
    if let Some(service) = menu.current() {
        label(p, service.content.label(), 13., TEXT);
        if let Some(reason) = service.content.blocking_reason() {
            label(p, reason, 13., CAUTION);
        }
        label(
            p,
            format!(
                "Escenario: {}\nActividad / servicio: {}",
                service
                    .scenery_root
                    .as_deref()
                    .unwrap_or(&service.route_dir)
                    .display(),
                service.source.display()
            ),
            12.0,
            MUTED,
        );
    }
    let Some(consist) = menu.consists.get(menu.consist) else {
        return;
    };
    label(p, format!("Formación: {}", consist.display()), 12.0, MUTED);
    let Some(audit) = menu.consist_audits.get(consist) else {
        return;
    };
    label(
        p,
        if full {
            crate::content_validation::details(audit)
        } else {
            crate::content_validation::summary(audit)
        },
        12.0,
        MUTED,
    );
    let required = audit
        .missing_resources
        .iter()
        .filter(|r| r.required)
        .map(|r| &r.destinations)
        .collect::<std::collections::HashSet<_>>()
        .len();
    if required > 0 {
        label(
            p,
            format!("ARCHIVOS FALTANTES ({required}) · necesarios para iniciar"),
            13.0,
            CAUTION,
        );
    }
    for missing in audit
        .missing_resources
        .iter()
        .filter(|r| full || r.required)
        .take(if full { usize::MAX } else { 2 })
    {
        label(
            p,
            missing.guidance(),
            12.0,
            if missing.required { CAUTION } else { MUTED },
        );
    }
    if full && !audit.errors.is_empty() {
        label(
            p,
            format!("DIAGNÓSTICO DE LA FORMACIÓN\n{}", audit.errors.join("\n")),
            12.0,
            CAUTION,
        );
    }
    if full && !audit.warnings.is_empty() {
        label(
            p,
            format!("AVISOS DE COMPATIBILIDAD\n{}", audit.warnings.join("\n")),
            12.0,
            MUTED,
        );
    }
    if !full && !audit.missing_resources.is_empty() {
        button(
            p,
            "Ver todos los faltantes y sus ubicaciones",
            UiCommand::Open(PlayerPanel::MissingResources),
        );
    }
    if required == 0 {
        return;
    }
    if let Some(source) = crate::official_content::missing_source(menu) {
        label(p, source.title, 13.0, CAUTION);
        label(p, source.note, 12.0, MUTED);
        row(p, |p| {
            button(
                p,
                "Buscar en el repositorio original",
                UiCommand::MissingOrigin,
            );
            button(
                p,
                "Actualizar desde el repositorio original",
                UiCommand::MissingUpdate,
            );
        });
    } else {
        label(
            p,
            "No se identificó un repositorio original para estos recursos. Colocá los archivos originales en las ubicaciones indicadas, conservando sus nombres y carpetas, y pulsá Reauditar esta formación en el detalle de faltantes.",
            12.0,
            MUTED,
        );
    }
}

fn poll_content_download(
    mut downloads: ResMut<crate::official_content::OfficialContent>,
    mut menu: ResMut<PlayerLaunchMenu>,
    mut ui: ResMut<PlayerUiState>,
) {
    let was_busy = downloads.busy();
    if downloads.poll_url() {
        ui.rebuild = true;
    }
    let ready = downloads.poll();
    if ready {
        menu.refresh_installed_content();
        ui.rebuild = true;
    }
    if ui.panel == PlayerPanel::Content && (ready || was_busy != downloads.busy()) {
        ui.rebuild = true;
    }
}

fn poll_menu_audits(mut menu: ResMut<PlayerLaunchMenu>, mut ui: ResMut<PlayerUiState>) {
    let catalogue_revision = menu.catalogue_revision();
    let reauditing = menu.reaudit_pending();
    let pending = menu.selected_audit_pending();
    let status = menu.status.clone();
    let validation = menu.launch_validation_reason().map(str::to_owned);
    if menu.poll_consist_audits() {
        if reauditing && !menu.reaudit_pending() {
            ui.notice = menu.status.clone();
        }
        if (catalogue_revision != menu.catalogue_revision()
            || pending != menu.selected_audit_pending()
            || status != menu.status
            || reauditing
            || validation.as_deref() != menu.launch_validation_reason())
            && matches!(
                ui.panel,
                PlayerPanel::Menu
                    | PlayerPanel::NewGame
                    | PlayerPanel::MissingResources
                    | PlayerPanel::Content
            )
        {
            ui.rebuild = true;
        }
    }
}

fn build_traction(p: &mut ChildSpawnerCommands<'_>, s: &LiveDriveSession) {
    build_activity_freight(p, s);
    physical_train::build_controls(p, s);
    button(p, "Arenado: activar / desactivar", UiCommand::Sander);
    if s.state
        .vehicle_systems
        .iter()
        .any(|c| c.definition.electric_brake.is_some())
    {
        row(p, |p| {
            button(p, "Freno eléctrico −", UiCommand::ElectricBrake(-0.1));
            button(p, "Freno eléctrico +", UiCommand::ElectricBrake(0.1));
        });
    }
    row(p, |p| {
        if s.state.brake_system.has_independent_brake() {
            button(p, "Aplicar independiente ]", UiCommand::IndependentApply);
            button(p, "Soltar independiente [", UiCommand::IndependentRelease);
        }
        button(p, "Rearmar emergencia N", UiCommand::EmergencyReset);
    });
    if s.physics.power_supply.has_loads() {
        button(
            p,
            "Climatización: auto / apagada / calor / frío",
            UiCommand::HotelMode,
        );
    }
    label(
        p,
        "Podés usar estos controles en marcha o con la partida pausada. B cierra el panel; F8 muestra el detalle de tracción.",
        14.0,
        MUTED,
    );
    dynamic(p, DynamicText::Traction, 14.0);
    if s.state
        .diesel
        .car(s.cab_vehicle())
        .is_some_and(|c| c.gearbox.is_some())
    {
        row(p, |p| {
            button(p, "Caja: bajar marcha / N (Z)", UiCommand::Gear(-1));
            button(p, "Caja: subir marcha (E)", UiCommand::Gear(1));
        });
    }
    if s.state.boiler_state.is_some() || !s.physics.diesel.cars.is_empty() {
        row(p, |p| {
            button(
                p,
                "Abastecer en la toma más cercana",
                UiCommand::BeginRefill,
            );
            button(p, "Cancelar abastecimiento", UiCommand::CancelRefill);
        });
        label(
            p,
            "Detené el tren con la toma alineada y el regulador cerrado. El depósito se llena mientras la partida avanza; la pausa detiene también el abastecimiento.",
            14.0,
            MUTED,
        );
    }
    if let Some(boiler) = &s.state.boiler_state {
        use openrailsrs_sim::steam::SteamCommand as S;
        row(p, |p| {
            if boiler.native_or161.is_none() {
                button(
                    p,
                    "Fogonero automático / manual",
                    UiCommand::Steam(S::AutomaticFireman),
                );
            } else {
                label(p, "Fogonero manual · ciclo OR 1.6.1", 14.0, MUTED);
            }
            button(p, "Corte −", UiCommand::Steam(S::Cutoff(-0.05)));
            button(p, "Corte +", UiCommand::Steam(S::Cutoff(0.05)));
            button(p, "Cilindros: purgas", UiCommand::Steam(S::CylinderCocks));
        });
        row(p, |p| {
            button(p, "Pala −", UiCommand::Steam(S::Firing(-0.1)));
            button(p, "Pala +", UiCommand::Steam(S::Firing(0.1)));
            button(p, "Tiro −", UiCommand::Steam(S::Damper(-0.1)));
            button(p, "Tiro +", UiCommand::Steam(S::Damper(0.1)));
            button(p, "Inyector 1", UiCommand::Steam(S::Injector1));
            button(p, "Inyector 2", UiCommand::Steam(S::Injector2));
            button(p, "Soplador", UiCommand::Steam(S::Blower));
            if boiler.native_or161.is_none() {
                button(
                    p,
                    "Compound: válvula de arranque",
                    UiCommand::Steam(S::CompoundStartingValve),
                );
            }
        });
    }
    row(p, |p| {
        for car in &s.physics.diesel.cars {
            button(
                p,
                format!("Motor {}: arrancar / parar", car.vehicle + 1),
                UiCommand::DieselEngine(car.vehicle),
            );
        }
    });
    if s.state.boiler_state.is_none() && s.physics.diesel.cars.is_empty() {
        label(
            p,
            "Esta formación no tiene controles de vapor ni motor diésel declarado.",
            14.0,
            MUTED,
        );
    }
}

fn traction_text(s: &LiveDriveSession, settings: &PlayerSettings) -> String {
    let mut out = format!(
        "{}\n\n{}",
        s.traction_diagnosis(),
        physical_train::diagnostics(s)
    );
    for c in &s.state.diesel.cars {
        if let Some(gear) = &c.gearbox {
            let display = |index: i32| {
                if index < 0 {
                    "N".into()
                } else {
                    (index + 1).to_string()
                }
            };
            out.push_str(&format!("Vehículo {} · caja {} · solicitada {}\nMotor {:.0} RPM · eje {:.0} RPM · deslizamiento embrague {:.1}% · embrague {}\n", c.vehicle + 1, display(gear.current_gear_index), display(gear.next_gear_index), c.rpm, gear.shaft_rpm, gear.clutch_pct, if gear.clutch_on { "acoplado" } else { "deslizante" }));
        }
    }
    for c in &s.state.vehicle_systems {
        if c.definition.electric_brake.is_some()
            || c.definition.brake_heat.is_some()
            || c.definition.wheel_slide.is_some()
            || c.definition.traction_control.is_some()
        {
            out.push_str(&format!("Vehículo {} · eléctrico {:.0} kN · neumático {:.0} kN · retorno {:.0} kW · disipación {:.0} kW\nFreno {:.1} °C · rueda {:.1} m/s · WSP {} · presión {:.0}% · control tracción {:.0}%\n",c.definition.vehicle+1,c.brakes.electric_force_n/1000.,c.brakes.friction_force_n/1000.,c.brakes.regenerative_w/1000.,c.brakes.rheostatic_w/1000.,c.brakes.temperature_c,c.brakes.wheel_speed_mps,c.brakes.sliding,c.brakes.pressure_fraction*100.,c.brakes.traction_fraction*100.));
        }
    }
    if let Some(surface) = &s.state.surface_conditions {
        out.push_str(&format!("Superficie {:.1} °C · hielo {:.2} mm · agua {:.2} mm · nieve equivalente {:.2} mm\nFactor por hielo: {:.0}%\n\n",surface.temperature_c,surface.ice_mm,surface.liquid_mm,surface.snow_water_mm,surface.grip_multiplier()*100.));
    }
    if let Some(rail) = &s.state.rail_adhesion {
        out += &format!(
            "Vía: {} · agarre del clima {:.0}%\nArenado: {}\n\n",
            rail.weather.label(),
            rail.weather_factor * 100.,
            rail.sander_status()
        );
        if let Some(config) = &s.physics.rail_adhesion {
            for (i, (car, v)) in rail
                .cars
                .iter()
                .zip(&config.vehicles)
                .enumerate()
                .filter(|(_, (_, v))| v.powered)
            {
                out += &format!(
                    "Vehículo {} · arena {:.2} / {:.2} L\nRuedas {:.1} {} · {} · factor {:.2}\nEsfuerzo pedido {:.1} kN · transmitido {:.1} kN\n\n",
                    i + 1,
                    car.sand_m3 * 1000.,
                    v.profile.sander.capacity_m3 * 1000.,
                    settings.display_speed_mps(car.wheel_speed_mps.abs()),
                    settings.speed_unit_label(),
                    if car.slipping { "PATINA" } else { "Con agarre" },
                    car.factor,
                    car.requested_force_n / 1000.,
                    car.rail_force_n / 1000.
                );
            }
        }
    }
    if let Some(op) = &s.refilling {
        out += &format!(
            "Abastecedor {} · vehículo {} · {} · {:.1} kg transferidos\n\n",
            op.station.id,
            op.vehicle + 1,
            if op.returning {
                "desconectando"
            } else if op.opening < 1. {
                "conectando"
            } else {
                "llenando"
            },
            op.delivered_kg
        );
    }
    out += &format!(
        "Freno independiente {:.0}% · emergencia {}\nAuxiliares {:.1} kW · pasajeros {:.1} kW · climatización {}\nConsumo de auxiliares y pasajeros {:.3} kWh\n",
        s.state.brake_system.independent_command * 100.0,
        yes(s.state.brake_system.emergency),
        s.state.power_supply.auxiliary_w / 1000.0,
        s.state.power_supply.hotel_w / 1000.0,
        s.state.power_supply.hotel_mode.label(),
        s.state.power_supply.energy_j / 3_600_000.0
    );
    for c in &s.state.brake_system.circuits {
        out += &format!(
            "Depósito {}: {:.2} bar · compresor {} · independiente {:.2} bar\n",
            c.vehicle + 1,
            c.reservoir_bar,
            yes(c.compressor_on),
            c.independent_bar
        );
    }
    if let Some(b) = &s.state.boiler_state {
        out += &format!(
            "{} · {:.2} bar · agua de caldera {:.1}%\nTénder: {:.1} L de agua · {:.1} kg de carbón\nFuego {:.1} kg · producción {:.2} kg/s · consumo {:.2} kg/s\nFogonero {} · corte {:.0}% · pala {:.0}% · tiro {:.0}%\nInyector 1 {} · inyector 2 {} · soplador {} · purgas {}\nInyección {:.2} kg/s · carbón quemado {:.3} kg/s\n\n",
            b.status(),
            b.pressure_bar,
            b.water_kg / b.initial_water_kg * 100.,
            b.tender_water_kg,
            b.coal_kg,
            b.fire_mass_kg,
            b.evaporation_kg_s,
            b.steam_usage_kg_s,
            if b.native_or161.is_some() {
                "manual (OR 1.6.1)"
            } else if b.controls.automatic_fireman {
                "automático"
            } else {
                "manual"
            },
            b.controls.cutoff * 100.,
            b.controls.firing * 100.,
            b.controls.damper * 100.,
            yes(b.controls.injector1),
            yes(b.controls.injector2),
            yes(b.controls.blower),
            yes(b.controls.cylinder_cocks),
            b.injection_kg_s,
            b.coal_burn_kg_s
        );
    }
    for (car, state) in s.physics.diesel.cars.iter().zip(&s.state.diesel.cars) {
        out += &format!(
            "Motor {:.1} °C · refrigeración {} · potencia térmica {:.0}%\n",
            state.temperature_c,
            yes(state.cooling_on),
            openrailsrs_sim::diesel_operation::available_fraction(
                &s.state.diesel,
                &s.physics.diesel,
                car.vehicle
            ) * 100.0
        );
        out += &format!(
            "Vehículo {} · motor {} · {:.0} rpm\nCombustible {:.2} / {:.1} L · consumo {:.2} L/h\nBatería {} · tracción {}\n\n",
            car.vehicle + 1,
            state.phase.label(),
            state.rpm,
            state.fuel_l,
            car.params.capacity_l,
            state.flow_lps * 3600.,
            yes(car.battery),
            yes(car.connected && s.state.diesel.power_available(car.vehicle))
        );
    }
    out
}

fn activity_freight_text(s: &LiveDriveSession) -> String {
    let mut text = s.native_activity_status().unwrap_or_default();
    for c in &s.state.freight {
        if !text.is_empty() {
            text.push('\n');
        }
        text += &format!(
            "Coche {} · carga {:.2} / {:.2} t",
            c.vehicle + 1,
            c.load_kg / 1000.,
            c.profile.capacity_kg / 1000.
        );
    }
    text
}

fn build_activity_freight(p: &mut ChildSpawnerCommands<'_>, s: &LiveDriveSession) {
    if s.state.freight.is_empty() && s.native_activity_status().is_none() {
        return;
    }
    dynamic(p, DynamicText::ActivityFreight, 14.);
    if s.state.freight.is_empty() {
        return;
    }
    row(p, |p| {
        button(p, "Cargar el vagón alineado", UiCommand::BeginRefill);
        button(p, "Descargar el vagón alineado", UiCommand::BeginUnload);
        button(p, "Desconectar cargador", UiCommand::CancelRefill);
    });
    label(
        p,
        "Alineá cada vagón por turno y cerrá el regulador. La carga cambia la masa; la pausa y la desconexión detienen la transferencia.",
        13.,
        MUTED,
    );
}

fn build_formation(p: &mut ChildSpawnerCommands<'_>, ui: &PlayerUiState, live: &LiveDrive) {
    let s = &live.session;
    if let Some(cab) = s.cab_equipment() {
        use openrailsrs_sim::cab_equipment::CabOperation;
        row(p, |p| {
            if cab.config.left_window {
                button(
                    p,
                    format!("Ventana izquierda {:.0}%", cab.windows[0] * 100.),
                    UiCommand::Cab(CabOperation::LeftWindow),
                );
            }
            if cab.config.right_window {
                button(
                    p,
                    format!("Ventana derecha {:.0}%", cab.windows[1] * 100.),
                    UiCommand::Cab(CabOperation::RightWindow),
                );
            }
            if cab.config.cab_door {
                button(
                    p,
                    format!("Puerta de cabina {:.0}%", cab.door * 100.),
                    UiCommand::Cab(CabOperation::Door),
                );
            }
            if cab.config.washer_capacity_l > 0. {
                button(
                    p,
                    format!(
                        "Lavaparabrisas {} · {:.2} L",
                        yes(cab.pump_command),
                        cab.water_l
                    ),
                    UiCommand::Cab(CabOperation::Washer),
                );
            }
        });
    } else {
        label(
            p,
            "Esta cabina no declara ventanas operables, puerta propia ni depósito lavaparabrisas.",
            12.,
            MUTED,
        );
    }
    if let Some(instruction) = s.operational_status() {
        label(p, instruction, 14.0, GOOD);
    }
    if let Some(instruction) = s.shunting_instruction() {
        label(p, instruction, 14.0, GOOD);
    }
    if let Some(status) = s.passing_status() {
        label(p, status, 14., CAUTION);
    }
    label(
        p,
        format!(
            "{} coches acoplados · {:.1} t · {:.0} m · clic en un coche para seleccionarlo",
            s.formation.coupled_count,
            s.effective_mass_kg() / 1000.0,
            s.formation.length_m()
        ),
        14.0,
        MUTED,
    );
    row(p, |p| {
        for (i, car) in s.formation.cars.iter().enumerate() {
            button(
                p,
                format!(
                    "{}{}\n{}",
                    if i == ui.selected_car { "▶ " } else { "" },
                    i + 1,
                    if i >= s.formation.coupled_count {
                        "Separado"
                    } else if car.handbrake {
                        "F. mano"
                    } else if car.powered {
                        "Motor"
                    } else {
                        "Coche"
                    }
                ),
                UiCommand::SelectCar(i),
            );
        }
    });
    dynamic(p, DynamicText::Car, 14.0);
    if let Some(car) = s
        .state
        .electric
        .cars
        .iter()
        .find(|c| c.vehicle == ui.selected_car)
    {
        row(p, |p| {
            for (i, collector) in car.pantographs.iter().enumerate() {
                button(
                    p,
                    format!(
                        "Pantógrafo {} · {:.0}% · {:.0} V",
                        i + 1,
                        collector.fraction * 100.,
                        collector.contact_voltage_v
                    ),
                    UiCommand::Pantograph(ui.selected_car, i),
                );
            }
        });
        label(
            p,
            format!(
                "Tensión captada {:.0} V · filtro de entrada {:.0} V · filtro principal {:.0} V",
                car.contact_voltage_v, car.filtered_contact_voltage_v, car.filter_voltage_v
            ),
            14.,
            MUTED,
        );
    }
    if let Some(car) = s
        .state
        .vehicle_systems
        .iter()
        .find(|c| c.definition.vehicle == ui.selected_car)
    {
        for (index, (motor, profile)) in car.motors.iter().zip(&car.definition.motors).enumerate() {
            label(
                p,
                format!(
                    "{} · {:.0} RPM · {:.1} L · aceite {:.1} °C · refrigerante {:.1} °C · {}",
                    profile.id,
                    motor.rpm,
                    motor.fuel_l,
                    motor.oil_c,
                    motor.coolant_c,
                    motor.fault.map_or("En servicio", |f| f.label())
                ),
                14.,
                TEXT,
            );
            row(p, |p| {
                use openrailsrs_sim::engine_equipment::MotorOperation as M;
                for (text, action) in [
                    ("Arrancar / parar", M::StartStop),
                    ("Aislar", M::Isolate),
                    ("Ventilador", M::Fan),
                    ("Rearmar fallo", M::Reset),
                ] {
                    button(
                        p,
                        text,
                        UiCommand::EquipmentMotor(ui.selected_car, index, action),
                    );
                }
            });
        }
        if car.definition.battery.is_some() {
            label(
                p,
                format!(
                    "Batería {:.2} kWh · fuente {:?} · carga {:.0} kW",
                    car.energy.energy_j / 3600000.,
                    car.energy.active,
                    car.energy.charging_w / 1000.
                ),
                14.,
                TEXT,
            );
            row(p, |p| {
                use openrailsrs_scenarios::vehicle_systems::TractionSource as S;
                for (text, source) in [
                    ("Automática", S::Auto),
                    ("Red", S::Line),
                    ("Diésel", S::Diesel),
                    ("Batería", S::Battery),
                ] {
                    button(p, text, UiCommand::TractionSource(ui.selected_car, source));
                }
            });
        }
    }
    if s.physics.power_supply.cars.iter().any(|c| {
        c.vehicle == ui.selected_car && c.params.manual_train_supply && c.params.train_supply_fitted
    }) {
        button(
            p,
            "Alimentación de pasajeros",
            UiCommand::Car(CarOperation::TrainSupply),
        );
    }
    if s.physics
        .diesel
        .cars
        .iter()
        .any(|c| c.vehicle == ui.selected_car)
    {
        button(
            p,
            "Arrancar / detener motor diésel",
            UiCommand::DieselEngine(ui.selected_car),
        );
    }
    row(p, |p| {
        button(p, "Freno de mano", UiCommand::Car(CarOperation::Handbrake));
        button(
            p,
            "Puertas izquierdas",
            UiCommand::Car(CarOperation::DoorsLeft),
        );
        button(
            p,
            "Puertas derechas",
            UiCommand::Car(CarOperation::DoorsRight),
        );
        button(p, "Manguera delantera", UiCommand::Car(CarOperation::Hose));
        button(
            p,
            "Cable eléctrico delantero",
            UiCommand::Car(CarOperation::TrainBus),
        );
        button(
            p,
            "Llave delantera",
            UiCommand::Car(CarOperation::FrontCock),
        );
        button(p, "Llave trasera", UiCommand::Car(CarOperation::RearCock));
        button(
            p,
            "Conectar / cortar tracción",
            UiCommand::Car(CarOperation::Power),
        );
        button(p, "Batería", UiCommand::Car(CarOperation::Battery));
        button(
            p,
            "Mando múltiple",
            UiCommand::Car(CarOperation::MultipleUnit),
        );
    });
    row(p, |p| {
        button(p, "Asegurar sección posterior", UiCommand::SecureTail);
        button(p, "Desacoplar detrás del seleccionado", UiCommand::Uncouple);
        button(p, "Acoplar sección estacionada", UiCommand::Recouple);
    });
    for section in s.detached_sections() {
        label(
            p,
            format!(
                "{} · {} vehículos · vía {}",
                section.id,
                section.count,
                section.front.as_ref().map_or("?", |p| p.0.as_str())
            ),
            13.,
            ACCENT,
        );
        row(p, |p| {
            button(
                p,
                "Recoger detrás",
                UiCommand::RecoupleSection(
                    section.id.clone(),
                    openrailsrs_sim::sections::CouplingEnd::Rear,
                ),
            );
            button(
                p,
                "Recoger delante",
                UiCommand::RecoupleSection(
                    section.id.clone(),
                    openrailsrs_sim::sections::CouplingEnd::Front,
                ),
            );
        });
    }
    build_activity_freight(p, s);
    let mut joined = std::collections::HashSet::new();
    for receipt in &live.traffic.couplings {
        if receipt.kind == openrailsrs_sim::independent_coupling::TransferKind::Join
            && !live
                .traffic
                .services
                .iter()
                .any(|service| service.id == receipt.donor)
            && joined.insert(receipt.donor.clone())
        {
            button(
                p,
                format!("Devolver porción al servicio {}", receipt.donor),
                UiCommand::SplitService(receipt.donor.clone()),
            );
        }
    }
    label(
        p,
        "Detené el tren antes de operar. Cerrá las llaves antes de desconectar una manguera.\nPara desacoplar: asegurá la sección posterior. Para acoplar: enganches a menos de 1 m y tren detenido.\nDespués de acoplar reconectá la manguera, abrí las llaves y soltá los frenos de mano.",
        13.0,
        MUTED,
    );
}
fn settings_row(
    p: &mut ChildSpawnerCommands<'_>,
    label_value: String,
    field: SettingField,
    step: f32,
) {
    row(p, |p| {
        label(p, label_value, 14.0, TEXT);
        button(p, "−", UiCommand::Setting(field, -step));
        button(p, "+", UiCommand::Setting(field, step));
    });
}
fn build_settings(
    p: &mut ChildSpawnerCommands<'_>,
    tab: SettingsTab,
    s: &PlayerSettings,
    environment: crate::environment::EnvironmentSelection,
    cab_path: Option<&std::path::Path>,
) {
    match tab {
        SettingsTab::General => {
            label(
                p,
                format!(
                    "Perfil: {}",
                    crate::player_settings::DifficultyProfile::selected(s)
                        .map_or("Personalizado", |p| p.label())
                ),
                14.0,
                ACCENT,
            );
            row(p, |p| {
                for profile in crate::player_settings::DifficultyProfile::ALL {
                    button(
                        p,
                        profile.label(),
                        UiCommand::Setting(SettingField::Difficulty(profile), 0.0),
                    );
                }
            });
            label(
                p,
                format!(
                    "Ayudas: embarque rápido {} · freno ante tráfico {} · paradas obligatorias {}",
                    yes(s.quick_station_practice),
                    yes(s.traffic_brake_assistance),
                    yes(s.strict_service)
                ),
                12.0,
                MUTED,
            );
            button(
                p,
                format!("Velocidad: {}", s.speed_unit_label()),
                UiCommand::Setting(SettingField::Units, 0.0),
            );
            button(
                p,
                format!(
                    "Práctica rápida en estaciones: {}",
                    yes(s.quick_station_practice)
                ),
                UiCommand::Setting(SettingField::QuickStations, 0.0),
            );
            label(
                p,
                "Práctica: embarque hasta 5 s, sin espera de horario. Normal: respeta el servicio original.",
                12.0,
                MUTED,
            );
            button(
                p,
                format!(
                    "Terminar servicio al omitir una parada: {}",
                    yes(s.strict_service)
                ),
                UiCommand::Setting(SettingField::StrictService, 0.0),
            );
            label(
                p,
                "Desactivado: seguís conduciendo, con 1000 puntos de penalización por parada omitida.",
                12.0,
                MUTED,
            );
            button(
                p,
                format!(
                    "Frenado asistido ante tráfico: {}",
                    yes(s.traffic_brake_assistance)
                ),
                UiCommand::Setting(SettingField::TrafficBrakeAssistance, 0.0),
            );
            label(
                p,
                "Desactivado: regulador y frenos manuales. Respetá las señales; el TCS original, si está activo, sigue interviniendo.",
                12.0,
                MUTED,
            );
        }
        SettingsTab::Graphics => {
            button(
                p,
                format!(
                    "Calidad adaptativa general: {}",
                    yes(s.quality_limits.enabled)
                ),
                UiCommand::Setting(SettingField::AdaptiveGraphics, 0.),
            );
            button(
                p,
                format!("Objetivo: {} FPS", s.quality_limits.target_fps),
                UiCommand::Setting(SettingField::QualityTarget, 0.),
            );
            for (name, value, field) in [
                (
                    "Degradación mínima",
                    s.quality_limits.min_level,
                    SettingField::QualityMin,
                ),
                (
                    "Degradación máxima",
                    s.quality_limits.max_level,
                    SettingField::QualityMax,
                ),
            ] {
                row(p, |p| {
                    label(p, format!("{name}: {value}/3"), 13., TEXT);
                    button(p, "−", UiCommand::Setting(field, -1.));
                    button(p, "+", UiCommand::Setting(field, 1.));
                });
            }
            label(
                p,
                "Reduce partículas, volumen de niebla, sombras de contacto y vegetación. Reacciona a presión sostenida; conserva los límites elegidos y la física.",
                12.,
                MUTED,
            );

            button(
                p,
                format!("LOD por tamaño en pantalla: {}", yes(s.projected_lod)),
                UiCommand::Setting(SettingField::ProjectedLod, 0.),
            );
            for (name, value, field) in [
                ("Cabina", s.lod_pixels_cab, SettingField::CabLodPixels),
                (
                    "Exterior",
                    s.lod_pixels_exterior,
                    SettingField::ExteriorLodPixels,
                ),
            ] {
                row(p, |p| {
                    label(p, format!("LOD {name}: {value:.0} píxeles"), 14., TEXT);
                    button(p, "−", UiCommand::Setting(field, -12.));
                    button(p, "+", UiCommand::Setting(field, 12.));
                });
            }

            button(
                p,
                format!(
                    "Sombras de contacto: {}",
                    match s.contact_shadow_quality {
                        1 => "Bajo · 8 muestras",
                        2 => "Medio · 16 muestras",
                        _ => "Desactivadas",
                    }
                ),
                UiCommand::Setting(SettingField::ContactShadows, 0.0),
            );
            button(
                p,
                format!(
                    "Mejorar cristales superpuestos: {}",
                    yes(s.improved_transparency)
                ),
                UiCommand::Setting(SettingField::ImprovedTransparency, 0.),
            );
            button(
                p,
                format!("Escenografía: {}", s.scenery_profile.label()),
                UiCommand::Setting(SettingField::SceneryProfile, 0.0),
            );
            button(
                p,
                format!("Vegetación: {}", s.scenery_quality.label()),
                UiCommand::Setting(SettingField::SceneryQuality, 0.0),
            );
            button(
                p,
                format!("Luces simultáneas: {} · prioriza los faros", s.light_budget),
                UiCommand::Setting(SettingField::LightBudget, 0.),
            );
            settings_row(
                p,
                format!("Distancia del escenario: {:.0} m", s.view_distance_m),
                SettingField::Distance,
                500.0,
            );
            settings_row(
                p,
                format!("Campo visual de cabina: {:.0}°", s.cab_fov_deg),
                SettingField::Fov,
                5.0,
            );
            if let Some(path) = cab_path {
                let profile = s.cab_profile(path);
                for (zone, name, value) in [
                    (0, "Instrumentos", profile.instrument_light),
                    (1, "Pupitre", profile.console_light),
                    (2, "Interior", profile.interior_light),
                ] {
                    settings_row(
                        p,
                        format!("Luz · {name}: {:.0}%", value * 100.0),
                        SettingField::CabZone(zone),
                        0.1,
                    );
                }
                label(
                    p,
                    format!(
                        "CABINA · {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    13.0,
                    ACCENT,
                );
                settings_row(
                    p,
                    format!(
                        "Altura del asiento 3D: {:+.0} cm",
                        profile.seat_height_m * 100.0
                    ),
                    SettingField::SeatHeight,
                    0.05,
                );
                settings_row(
                    p,
                    format!(
                        "Asiento 3D hacia atrás: {:+.0} cm",
                        profile.seat_back_m * 100.0
                    ),
                    SettingField::SeatBack,
                    0.05,
                );
                settings_row(
                    p,
                    format!("Alcance del barrido: {:.0}%", profile.wipe_scale * 100.0),
                    SettingField::WipeScale,
                    0.05,
                );
                button(
                    p,
                    "Restaurar puesto y barrido originales",
                    UiCommand::Setting(SettingField::CabReset, 0.0),
                );
            }
            settings_row(
                p,
                format!("Tamaño de interfaz: {:.0}%", s.ui_scale * 100.0),
                SettingField::Scale,
                0.1,
            );
            button(
                p,
                format!(
                    "Peralte automático: {} · próxima partida",
                    yes(s.automatic_cant)
                ),
                UiCommand::Setting(SettingField::AutomaticCant, 0.),
            );
            label(
                p,
                "Guardá los ajustes y volvé a iniciar la partida para cambiar el peralte. La vía, el tren y la cabina comparten el perfil; los cambios y el peralte ya escrito por el autor se conservan.",
                12.,
                MUTED,
            );
            row(p, |p| {
                button(
                    p,
                    format!("Sombras: {}", yes(s.shadows)),
                    UiCommand::Setting(SettingField::Shadows, 0.0),
                );
                button(
                    p,
                    format!("Niebla: {}", yes(s.fog)),
                    UiCommand::Setting(SettingField::Fog, 0.0),
                );
            });
            button(
                p,
                format!("Movimiento del tren: {}", s.train_motion.label()),
                UiCommand::Setting(SettingField::TrainMotion, 0.0),
            );
            label(
                p,
                "Suspensión de carrocería y cabina. Se puede apagar; las ruedas y bogies conservan su posición sobre la vía.",
                12.0,
                MUTED,
            );
            for (caption, field, value, step) in [
                ("Cabeza", SettingField::HeadMotion, s.head_motion, 0.1),
                ("Pupitre", SettingField::DeskMotion, s.desk_motion, 0.1),
                (
                    "Adaptación en túnel (EV)",
                    SettingField::TunnelExposure,
                    s.tunnel_exposure_ev,
                    0.25,
                ),
            ] {
                row(p, |p| {
                    button(
                        p,
                        format!("{caption}: {value:.2} −"),
                        UiCommand::Setting(field, -step),
                    );
                    button(p, "+", UiCommand::Setting(field, step));
                });
            }
            button(
                p,
                format!("Modelo de niebla: {}", s.fog_quality.label()),
                UiCommand::Setting(SettingField::FogQuality, 0.0),
            );
            label(
                p,
                "Automática muestra haces de faros con niebla en GPU. Atmosférica conserva la visibilidad reducida con menor costo. La niebla volumétrica usa absorción, dispersión y sombras.",
                12.0,
                MUTED,
            );
            button(
                p,
                format!("Renderizado al iniciar: {}", s.renderer.label()),
                UiCommand::Setting(SettingField::Renderer, 0.0),
            );
            label(
                p,
                "Para cambiar el render: guardá los ajustes y volvé a iniciar el visor. CPU requiere un controlador de software.",
                12.0,
                MUTED,
            );
            button(
                p,
                format!("Efectos del tren: {}", yes(s.train_effects_enabled)),
                UiCommand::Setting(SettingField::TrainEffectsEnabled, 0.0),
            );
            button(
                p,
                format!("Humo y vapor: {}", s.train_effect_execution.label()),
                UiCommand::Setting(SettingField::TrainEffectExecution, 0.0),
            );
            label(
                p,
                "Se aplica durante la partida. Automático usa GPU y reduce el detalle bajo carga. CPU y Mixto conservan las mismas salidas de humo y vapor.",
                12.0,
                MUTED,
            );
        }
        SettingsTab::Environment => {
            button(
                p,
                "Editor de evolución meteorológica",
                UiCommand::Open(PlayerPanel::WeatherEditor),
            );
            button(
                p,
                "Corrientes y ondas del agua",
                UiCommand::Open(PlayerPanel::Water),
            );
            settings_row(
                p,
                format!("Fecha lunar: {} (hora manual)", s.sky_date),
                SettingField::SkyDate,
                1.,
            );
            settings_row(
                p,
                format!(
                    "Temperatura manual: {}",
                    s.ambient_temperature_c
                        .map_or("automática según lugar y estación".into(), |t| format!(
                            "{t:.0} °C"
                        ))
                ),
                SettingField::Temperature,
                5.0,
            );
            button(
                p,
                "Temperatura automática",
                UiCommand::Setting(SettingField::TemperatureAuto, 0.0),
            );
            label(
                p,
                "Clima actual usa la temperatura observada; la manual es una estimación editable. Temperatura compartida con refrigeración y condensación.",
                12.0,
                MUTED,
            );
            let mode = WeatherMode::selected(environment, s.weather_profile);
            label(p, "HORA Y CLIMA", 13.0, MUTED);
            button(
                p,
                format!("Hora visual: {}", environment.time.label()),
                UiCommand::Setting(SettingField::TimeSource, 0.0),
            );
            button(
                p,
                format!("Modo del clima: {}", mode.label()),
                UiCommand::Setting(SettingField::WeatherSource, 0.0),
            );
            button(
                p,
                format!(
                    "{}: {}",
                    if mode == WeatherMode::Random {
                        "Clima inicial"
                    } else {
                        "Elegir clima"
                    },
                    environment.manual_weather.label()
                ),
                UiCommand::Setting(SettingField::ManualWeather, 0.0),
            );
            if mode == WeatherMode::Random {
                button(
                    p,
                    format!("Ritmo de cambios: {}", s.weather_pace.label()),
                    UiCommand::Setting(SettingField::WeatherPace, 0.0),
                );
                button(
                    p,
                    format!("Otra secuencia del clima · actual {}", s.weather_seed),
                    UiCommand::Setting(SettingField::WeatherSeed, 0.0),
                );
                label(
                    p,
                    "Los cambios son graduales y siguen el reloj de la partida: pausar los detiene y acelerar el tiempo también acelera el clima. Nieve en invierno o al iniciar con Nieve.",
                    12.0,
                    MUTED,
                );
            } else if mode == WeatherMode::Fixed
                && matches!(
                    environment.manual_weather,
                    PlayerWeather::Rain | PlayerWeather::Snow | PlayerWeather::Overcast
                )
            {
                button(
                    p,
                    format!(
                        "{}: {}",
                        if environment.manual_weather == PlayerWeather::Overcast {
                            "Suelo"
                        } else {
                            "Intensidad"
                        },
                        s.weather_profile
                            .intensity_label(environment.manual_weather)
                    ),
                    UiCommand::Setting(SettingField::WeatherProfile, 0.0),
                );
            }
            button(
                p,
                format!("Rayos y destellos: {}", yes(s.lightning)),
                UiCommand::Setting(SettingField::Lightning, 0.0),
            );
            label(
                p,
                "Podés elegir clima fijo, aleatorio o actual del lugar. La hora real usa la fecha y zona de la ruta; el horario del servicio sigue separado. Open-Meteo requiere conexión (datos estimados).",
                12.0,
                MUTED,
            );
            button(
                p,
                format!("Detalle del clima: {}", s.weather_quality.label()),
                UiCommand::Setting(SettingField::WeatherQuality, 0.0),
            );
            button(
                p,
                format!("Presupuesto de copos/gotas: {}", s.weather_particle_budget),
                UiCommand::Setting(SettingField::WeatherBudget, 0.0),
            );
            button(
                p,
                format!("Cálculo del clima: {}", s.weather_execution.label()),
                UiCommand::Setting(SettingField::WeatherExecution, 0.0),
            );
            label(
                p,
                "Automático adapta el detalle. CPU calcula los copos; el dibujo usa el render elegido al iniciar.",
                12.0,
                MUTED,
            );
        }
        SettingsTab::Audio => {
            button(
                p,
                format!("Sonido original: {}", yes(s.audio_enabled)),
                UiCommand::Setting(SettingField::Audio, 0.0),
            );
            settings_row(
                p,
                format!("Volumen: {:.0}%", s.audio_volume * 100.0),
                SettingField::Volume,
                0.1,
            );
            for group in openrailsrs_audio::mix::SoundGroup::ALL {
                settings_row(
                    p,
                    format!("{}: {:.0}%", group.label(), s.audio_mix.gain(group) * 100.0),
                    SettingField::AudioGroup(group),
                    0.1,
                );
            }
            label(
                p,
                "Los volúmenes se aplican al instante y conservan las curvas de los sonidos originales. Guardar ajustes conserva la mezcla.",
                12.0,
                MUTED,
            );
        }
        SettingsTab::Controls => {
            button(
                p,
                format!("Mando analógico: {}", yes(s.gamepad.enabled)),
                UiCommand::GamepadEnable,
            );
            button(
                p,
                format!(
                    "Dispositivo: {}",
                    s.gamepad
                        .device
                        .as_deref()
                        .unwrap_or("Primer mando conectado")
                ),
                UiCommand::GamepadDevice(1),
            );
            button(
                p,
                format!("Perfil: {}", s.gamepad.selected),
                UiCommand::GamepadProfile,
            );
            if let Some(profile) = s.gamepad.profiles.get(&s.gamepad.selected) {
                for (i, a) in profile.axes.iter().enumerate() {
                    row(p, |p| {
                        label(p, ["Regulador", "Freno", "Inversor"][i], 14., TEXT);
                        button(
                            p,
                            format!(
                                "Eje {}",
                                [
                                    "L X",
                                    "L Y",
                                    "R X",
                                    "R Y",
                                    "L Z",
                                    "R Z",
                                    "Gatillo L",
                                    "Gatillo R"
                                ][a.axis as usize]
                            ),
                            UiCommand::GamepadAxis(i, 0, 1.),
                        );
                        button(
                            p,
                            format!("Invertido: {}", yes(a.inverted)),
                            UiCommand::GamepadAxis(i, 2, 0.),
                        );
                        label(
                            p,
                            format!("Zona muerta {:.0}%", a.deadzone * 100.),
                            12.,
                            TEXT,
                        );
                        button(p, "−", UiCommand::GamepadAxis(i, 1, -0.05));
                        button(p, "+", UiCommand::GamepadAxis(i, 1, 0.05));
                        button(
                            p,
                            format!(
                                "Pasos {}",
                                if a.steps == 0 {
                                    "Continuo".into()
                                } else {
                                    a.steps.to_string()
                                }
                            ),
                            UiCommand::GamepadAxis(i, 3, 0.),
                        );
                        if i < 2 {
                            button(
                                p,
                                format!("Recorrido completo: {}", yes(a.full_range)),
                                UiCommand::GamepadAxis(i, 4, 0.),
                            );
                        }
                    });
                }
            }
            label(
                p,
                "Mové un eje para tomar su control. Centro del inversor: neutro. Botón sur: bocina; este: emergencia. Al desconectarse corta el regulador que controlaba y libera la bocina; el freno conserva su aplicación.",
                12.,
                MUTED,
            );

            label(
                p,
                "CONTROLES · clic en una asignación y pulsá la nueva tecla",
                14.0,
                ACCENT,
            );
            row(p, |p| {
                for a in PlayerAction::ALL {
                    button(
                        p,
                        format!("{}: {}", a.label(), s.key_label(a)),
                        UiCommand::Rebind(a),
                    );
                }
            });
        }
    }
}
fn save_label(slot: usize) -> String {
    match SavedGame::read(&slot_path(slot)) {
        Ok(s) => saved_game_label(&s),
        Err(_) => "Ranura vacía o partida no válida".into(),
    }
}
fn saved_game_label(s: &SavedGame) -> String {
    format!(
        "{} · {} · {:.0} m",
        s.session
            .gameplay
            .stop_targets
            .get(s.session.gameplay.next_stop_idx)
            .map(|s| s.name.as_str())
            .unwrap_or(&s.session.gameplay.destination_node),
        clock(s.start_clock_s + s.session.state.time_s()),
        s.session.state.odometer_m
    )
}
fn yes(v: bool) -> &'static str {
    if v { "Sí" } else { "No" }
}
pub fn clock(seconds: f64) -> String {
    let t = seconds.floor().rem_euclid(86400.0) as u32;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

fn graph_point(s: &LiveDriveSession, edge: &str, pos: f64) -> Option<Vec2> {
    let e = s.graph.edge(edge)?;
    let a = s.graph.node(&e.from.0)?;
    let b = s.graph.node(&e.to.0)?;
    let t = (pos / e.length_m.max(0.01)).clamp(0.0, 1.0) as f32;
    Some(Vec2::new(a.x_m as f32, a.y_m as f32).lerp(Vec2::new(b.x_m as f32, b.y_m as f32), t))
}
fn fit_map(ui: &mut PlayerUiState, s: &LiveDriveSession) {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for eid in &s.state.path_edges {
        if let Some(e) = s.graph.edge(eid) {
            for id in [&e.from.0, &e.to.0] {
                if let Some(n) = s.graph.node(id) {
                    let p = Vec2::new(n.x_m as f32, n.y_m as f32);
                    min = min.min(p);
                    max = max.max(p);
                }
            }
        }
    }
    if min.is_finite() {
        ui.map_center = (min + max) * 0.5;
        let span = (max - min).max(Vec2::splat(100.0));
        ui.map_scale = (740.0 / span.x).min(300.0 / span.y).clamp(0.002, 2.0);
    }
    ui.map_initialized = true;
}
fn map_project(ui: &PlayerUiState, p: Vec2) -> Vec2 {
    let d = (p - ui.map_center) * ui.map_scale;
    Vec2::new(400.0 + d.x, 180.0 - d.y)
}
fn map_inside(p: Vec2) -> bool {
    p.x >= 5.0 && p.x <= 795.0 && p.y >= 5.0 && p.y <= 355.0
}
fn clip_map_line(a: Vec2, b: Vec2) -> Option<(Vec2, Vec2)> {
    let delta = b - a;
    let mut low = 0.0_f32;
    let mut high = 1.0_f32;
    for (start, step, min, max) in [(a.x, delta.x, 5.0, 795.0), (a.y, delta.y, 5.0, 355.0)] {
        if step.abs() < 1e-6 {
            if !(min..=max).contains(&start) {
                return None;
            }
        } else {
            let t1 = (min - start) / step;
            let t2 = (max - start) / step;
            low = low.max(t1.min(t2));
            high = high.min(t1.max(t2));
            if low > high {
                return None;
            }
        }
    }
    Some((a + delta * low, a + delta * high))
}
fn line(p: &mut ChildSpawnerCommands<'_>, a: Vec2, b: Vec2, width: f32, color: Color) {
    let d = b - a;
    let len = d.length();
    if len < 0.1 {
        return;
    }
    let center = (a + b) * 0.5;
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(center.x - len * 0.5),
            top: Val::Px(center.y - width * 0.5),
            width: Val::Px(len),
            height: Val::Px(width),
            ..default()
        },
        BackgroundColor(color),
        UiTransform::from_rotation(Rot2::radians(d.y.atan2(d.x))),
    ));
}
fn map_marker(
    p: &mut ChildSpawnerCommands<'_>,
    point: Vec2,
    value: String,
    color: Color,
    command: Option<UiCommand>,
) {
    if !map_inside(point) {
        return;
    }
    let mut entity = p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(point.x - 6.0),
            top: Val::Px(point.y - 8.0),
            min_width: Val::Px(15.0),
            min_height: Val::Px(18.0),
            padding: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(color),
        ZIndex(2),
    ));
    if let Some(command) = command {
        entity.insert((Button, Hovered::default(), command));
    }
    entity.with_children(|p| {
        label(p, value, 11.0, TEXT);
    });
}
fn build_map(p: &mut ChildSpawnerCommands<'_>, ui: &PlayerUiState, live: &LiveDrive) {
    label(
        p,
        "Preferencias del despachador · -5 a +5 · no anulan ocupación ni reservas",
        13.,
        MUTED,
    );
    for (index, session) in std::iter::once(&live.session)
        .chain(live.traffic.services.iter().map(|s| &s.session))
        .enumerate()
    {
        row(p, |p| {
            label(
                p,
                format!(
                    "{} · prioridad {}",
                    session.service_id, session.dispatcher.priority
                ),
                13.,
                TEXT,
            );
            button(p, "−", UiCommand::DispatchPriority(index, -1));
            button(p, "+", UiCommand::DispatchPriority(index, 1));
        });
        label(p, &session.dispatcher.grant_reason, 12., MUTED);
    }
    let s = &live.session;
    row(p, |p| {
        button(p, "+ Zoom", UiCommand::Zoom(1.5));
        button(p, "− Zoom", UiCommand::Zoom(1.0 / 1.5));
        button(p, "Ajustar recorrido", UiCommand::FitMap);
        button(p, "←", UiCommand::Pan(Vec2::new(-100.0, 0.0)));
        button(p, "→", UiCommand::Pan(Vec2::new(100.0, 0.0)));
        button(p, "↑", UiCommand::Pan(Vec2::new(0.0, 100.0)));
        button(p, "↓", UiCommand::Pan(Vec2::new(0.0, -100.0)));
    });
    let occupied = s.occupied_edges();
    p.spawn((
        Node {
            width: Val::Px(800.0),
            height: Val::Px(360.0),
            min_height: Val::Px(360.0),
            flex_shrink: 0.0,
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(Color::srgb(0.015, 0.025, 0.04)),
    ))
    .with_children(|p| {
        for (id, e) in s
            .graph
            .edges_iter()
            .filter(|(id, _)| !id.ends_with("_r"))
            .take(20000)
        {
            let (Some(a), Some(b)) = (s.graph.node(&e.from.0), s.graph.node(&e.to.0)) else {
                continue;
            };
            let a = map_project(ui, Vec2::new(a.x_m as f32, a.y_m as f32));
            let b = map_project(ui, Vec2::new(b.x_m as f32, b.y_m as f32));
            let routed = s
                .state
                .path_edges
                .iter()
                .any(|p| p == id || p.strip_suffix("_r") == Some(id));
            let occupied = occupied.contains_key(id) || occupied.contains_key(&format!("{id}_r"));
            if let Some((a, b)) = clip_map_line(a, b) {
                line(
                    p,
                    a,
                    b,
                    if routed { 3.0 } else { 1.0 },
                    if occupied {
                        CAUTION
                    } else if routed {
                        ACCENT
                    } else {
                        Color::srgb(0.25, 0.33, 0.42)
                    },
                );
            }
        }
        for stop in &s.gameplay.stop_targets {
            if let Some((edge, pos)) = openrailsrs_sim::path_data::PathData::position_at_odometer(
                &s.state.path_edges,
                &s.path_data.edges,
                stop.cum_dist_m,
            ) && let Some(point) = graph_point(s, &edge, pos)
            {
                map_marker(
                    p,
                    map_project(ui, point),
                    format!("■ {}", stop.name),
                    Color::srgb(0.08, 0.3, 0.4),
                    None,
                );
            }
        }
        for (id, n) in s.graph.nodes_iter() {
            let point = map_project(ui, Vec2::new(n.x_m as f32, n.y_m as f32));
            match &n.kind {
                NodeKind::Switch { .. } => map_marker(
                    p,
                    point,
                    "◆".into(),
                    Color::srgb(0.35, 0.25, 0.6),
                    Some(UiCommand::MapPick(MapSelection::Switch(id.into()))),
                ),
                NodeKind::Station { name } => {
                    map_marker(p, point, name.clone(), Color::srgb(0.08, 0.3, 0.4), None)
                }
                NodeKind::Plain => {}
            }
        }
        for sig in s.graph.signals() {
            if let Some(point) = graph_point(s, &sig.edge_id, sig.position_m) {
                map_marker(
                    p,
                    map_project(ui, point),
                    "●".into(),
                    aspect_color(s.signal_aspect(&sig.id).unwrap_or(sig.aspect)),
                    Some(UiCommand::MapPick(MapSelection::Signal(sig.id.clone()))),
                );
            }
        }
        if let Some(edge) = s.current_edge_id()
            && let Some(pos) = graph_point(s, edge, s.pos_on_edge_m())
        {
            map_marker(
                p,
                map_project(ui, pos),
                "▶ Jugador".into(),
                Color::srgb(0.12, 0.43, 0.57),
                None,
            );
        }
        for service in live
            .traffic
            .services
            .iter()
            .filter(|service| service.departed)
        {
            if let Some(edge) = service.session.current_edge_id()
                && let Some(pos) =
                    graph_point(&service.session, edge, service.session.pos_on_edge_m())
            {
                map_marker(
                    p,
                    map_project(ui, pos),
                    format!("▶ {}", service.id),
                    Color::srgb(0.45, 0.24, 0.55),
                    None,
                );
            }
        }
        for section in s.detached_sections() {
            if let Some((edge, pos)) = section.front
                && let Some(point) = graph_point(s, &edge, pos)
            {
                map_marker(
                    p,
                    map_project(ui, point),
                    format!("■ {}", section.id),
                    Color::srgb(0.55, 0.32, 0.12),
                    None,
                );
            }
        }
    });
    label(
        p,
        "Cian: itinerario · Amarillo: ocupado · ● señal · ◆ cambio · clic para operar",
        12.0,
        MUTED,
    );
    dynamic(p, DynamicText::Map, 13.0);
    row(p, |p| {
        button(
            p,
            "Señal: Alto",
            UiCommand::DispatchSignal(Some(SignalAspect::Stop)),
        );
        button(
            p,
            "Precaución",
            UiCommand::DispatchSignal(Some(SignalAspect::Caution)),
        );
        button(
            p,
            "Maniobra · 200 m / 15 km/h / 120 s",
            UiCommand::ShuntAuthority,
        );
        button(
            p,
            "Vía libre",
            UiCommand::DispatchSignal(Some(SignalAspect::Clear)),
        );
        button(p, "Automática", UiCommand::DispatchSignal(None));
        button(p, "Cambiar desvío", UiCommand::DispatchSwitch);
    });
}
fn aspect_color(a: SignalAspect) -> Color {
    match a {
        SignalAspect::Clear => GOOD,
        SignalAspect::Caution => CAUTION,
        SignalAspect::Stop => BAD,
    }
}
fn aspect_name(a: SignalAspect) -> &'static str {
    match a {
        SignalAspect::Clear => "Vía libre",
        SignalAspect::Caution => "Precaución",
        SignalAspect::Stop => "Alto",
    }
}

fn update_panel_text(
    time: Res<Time>,
    mut elapsed: Local<f32>,
    ui: Res<PlayerUiState>,
    settings: Res<PlayerSettings>,
    live: Option<Res<LiveDrive>>,
    content: Res<ActivePlayerContent>,
    fps: Res<crate::hud::HudFps>,
    performance: Res<crate::performance::JourneyPerformance>,
    memory: Res<crate::gpu_memory::GraphicsMemory>,
    particle_effects: (
        Res<crate::weather_particles::WeatherParticles>,
        Option<Res<crate::train_effects::TrainEffects>>,
    ),
    audio: Res<crate::native_audio::NativeAudio>,
    environment: Res<crate::environment::LiveEnvironment>,
    tiles: Res<crate::world_tile_index::WorldTileEntityIndex>,
    sources: (
        Option<Res<crate::shapes::RouteAssets>>,
        Res<crate::official_content::OfficialContent>,
        Res<crate::issue_report::Reports>,
    ),
    track_cache: Option<Res<crate::track_position::TrackPositionResolverCache>>,
    mut texts: Query<(&DynamicText, &mut Text)>,
) {
    let (assets, downloads, reports) = sources;
    let (weather_particles, train_effects) = particle_effects;
    *elapsed += time.delta_secs();
    if *elapsed < 0.2 && !ui.is_changed() {
        return;
    }
    *elapsed = 0.0;
    for (kind, mut text) in &mut texts {
        let value = match kind {
            DynamicText::IssueReport => format!(
                "{}\n{}\n{}",
                reports.status,
                reports.preview,
                reports
                    .directory
                    .as_ref()
                    .map_or(String::new(), |p| format!(
                        "Archivos locales: {}",
                        p.display()
                    ))
            ),
            DynamicText::Content => {
                let mut text = downloads.status.clone();
                for job in &downloads.queue.entries {
                    let name = downloads
                        .packages
                        .iter()
                        .find(|p| p.id() == job.package)
                        .map_or(job.package.as_str(), |p| p.name.as_str());
                    text.push_str(&format!(
                        "\n{name}: {} · {} · {}",
                        job.phase.label(),
                        job.progress_label(),
                        job.message
                    ));
                }
                text
            }
            DynamicText::Status => ui.notice.clone(),
            DynamicText::Help => help_text(&settings, live.as_deref()),
            _ => {
                let Some(l) = live.as_ref() else { continue };
                let s = &l.session;
                match kind {
                    DynamicText::Notebook => {
                        let mut text = notebook_text(l, &content, ui.notebook_tab, &settings);
                        if let Some(activity) = &s.state.activity {
                            for diagnostic in &activity.definition.diagnostics {
                                text += &format!("\nACT: {diagnostic}");
                            }
                            for message in activity.messages.iter().rev().take(3) {
                                text += &format!(
                                    "\n\nMENSAJE ACT {} · {:.0} s\n{}",
                                    message.event, message.time_s, message.text
                                );
                            }
                        }
                        if !s.gameplay.shunting_steps.is_empty() {
                            text += "\n\nMANIOBRAS\n";
                            for (i, goal) in s.gameplay.shunting_steps.iter().enumerate() {
                                text += &format!(
                                    "{} {}. {}\n",
                                    if i < s.gameplay.shunting_completed_s.len() {
                                        "✓"
                                    } else {
                                        "○"
                                    },
                                    i + 1,
                                    goal.instruction
                                );
                            }
                        }
                        text
                    }
                    DynamicText::Traction => traction_text(s, &settings),
                    DynamicText::ActivityFreight => activity_freight_text(s),
                    DynamicText::Advanced => {
                        let mut text = advanced_text(l, &content, ui.advanced_page, &settings);
                        if ui.advanced_page == 2 {
                            if let (Some(assets), Some(track_cache)) =
                                (assets.as_ref(), track_cache.as_ref())
                                && let Some(tdb) = assets.track_db()
                                && let Some(edge) = s.current_edge_id()
                                && let Some((radius, roll, gauge)) = track_cache
                                    .resolver(tdb, Some(assets.tsection()))
                                    .curve_on_graph_edge(&s.graph, edge, s.pos_on_edge_m())
                            {
                                let gauge =
                                    gauge.filter(|g| g.is_finite() && *g > 0.).unwrap_or(1.435);
                                let cant = gauge * roll.sin().abs();
                                let comfort = s
                                    .curve_parameters
                                    .iter()
                                    .take(s.formation.coupled_count)
                                    .filter_map(|p| {
                                        p.evaluate(radius, cant, s.velocity_mps(), gauge)
                                    })
                                    .min_by(|a, b| {
                                        a.comfortable_speed_mps.total_cmp(&b.comfortable_speed_mps)
                                    });
                                if let Some(c) = comfort {
                                    text += &format!(
                                        "\n\nCurva nativa: radio {:.0} m · peralte {:.0} mm\nTrocha de vía {:.3} m · confort de la formación {:.1} {}\nAceleración lateral {:.3} m/s² · {}",
                                        radius,
                                        cant * 1000.,
                                        gauge,
                                        settings.display_speed_mps(c.comfortable_speed_mps),
                                        settings.speed_unit_label(),
                                        c.lateral_acceleration_mps2,
                                        if s.velocity_mps().abs() > c.comfortable_speed_mps {
                                            "Exceso de confort en curva"
                                        } else {
                                            "Dentro del confort en curva"
                                        }
                                    );
                                }
                            } else {
                                text += "\n\nSin curvatura nativa disponible en este tramo";
                            }
                        }
                        if ui.advanced_page == 8 {
                            text = environment.hud_text(&content, l.clock_time_s());
                            text += &format!(
                                "\n\n{}",
                                crate::forecast::text(
                                    content.environment,
                                    settings.weather_profile,
                                    content.environment.manual_weather,
                                    settings.weather_seed,
                                    crate::weather_journey::JourneyOptions {
                                        pace: settings.weather_pace,
                                        winter: l.season.eq_ignore_ascii_case("winter")
                                    },
                                    s.time_s(),
                                    Some(&environment)
                                )
                            );
                            text += &format!(
                                "\nReloj del servicio: {} · estación del año {}\nF10: hora, clima manual/actual y rayos. La simulación puede pausarse sin detener el reloj real.",
                                clock(l.clock_time_s()),
                                l.season
                            );
                        }
                        if ui.advanced_page == 9 {
                            if let Some(engine) = &audio.engine {
                                let report = engine.report();
                                text += &format!(
                                    "\nSonido SMS/WAV: {} programas · {} muestras · {:.1} MiB · {} voces\nSalida de audio: {}",
                                    report.programs,
                                    report.samples,
                                    report.decoded_mib,
                                    report.active_voices,
                                    if report.device {
                                        "activa"
                                    } else {
                                        "cargando o no disponible"
                                    }
                                );
                                if let Some(warning) = report.warnings.first() {
                                    text += &format!("\nAudio: {warning}");
                                }
                                text += &format!(
                                    "\nMezcla: {} µs · recursos ausentes/avisos {}",
                                    report.update_us,
                                    report.warnings.len()
                                );
                                for voice in report.voices.iter().take(8) {
                                    text += &format!(
                                        "\nT{} C{} · {} #{} · {} · {} · {} · {:.0}%{}",
                                        voice.train,
                                        voice.vehicle + 1,
                                        voice.program,
                                        voice.stream,
                                        voice.resource,
                                        voice.trigger,
                                        voice.group.label(),
                                        voice.gain * 100.0,
                                        if voice.paused { " · pausa" } else { "" }
                                    );
                                }
                            }
                            text += &format!("\n{}", performance.hud_text());
                            text += &format!(
                                "\n{}\n{}",
                                memory.hud_text(),
                                weather_particles.hud_text()
                            );
                            if let Some(effects) = train_effects.as_ref() {
                                text += &format!("\n{}", effects.hud_text());
                            }
                            text += &format!(
                                "\n\nFPS {:.1} · cuadro {:.1} ms\nEscenario: {} sectores activos · {} entidades en GPU\nDistancia de carga {:.0} m",
                                fps.smoothed,
                                fps.frame_ms,
                                tiles.tile_count(),
                                tiles.entity_count(),
                                settings.view_distance_m
                            );
                        }
                        text
                    }
                    DynamicText::Car => car_text(s, ui.selected_car),
                    DynamicText::Map => match &ui.map_selection {
                        Some(MapSelection::Signal(id)) => format!(
                            "Señal {id}: {} · {}",
                            aspect_name(s.signal_aspect(id).unwrap_or(SignalAspect::Stop)),
                            if s.signal_overrides.contains_key(id) {
                                "Orden del despachador"
                            } else {
                                "Automática"
                            }
                        ),
                        Some(MapSelection::Switch(id)) => format!(
                            "Cambio {id}: {:?} · las órdenes se rechazan si hay una formación sobre el cambio",
                            s.graph.switch_position(id).unwrap_or_default()
                        ),
                        None => format!(
                            "Jugador: {} · {:.1} {} · {} tramos ocupados",
                            s.current_edge_id().unwrap_or("—"),
                            settings.display_speed_mps(s.velocity_mps()),
                            settings.speed_unit_label(),
                            s.occupied_edges().len()
                        ),
                    },
                    _ => String::new(),
                }
            }
        };
        if !value.is_empty() && text.0 != value {
            text.0 = value;
        }
    }
}
fn notebook_text(
    l: &LiveDrive,
    content: &ActivePlayerContent,
    tab: usize,
    settings: &PlayerSettings,
) -> String {
    let s = &l.session;
    let g = &s.gameplay;
    if tab == 0
        && let Some(status) = s.native_activity_status()
    {
        return format!(
            "{}\n\n{}\n\n{}\nEl final del PAT no completa los objetivos ACT. F9 muestra los UID, las secciones y las cantidades de mercancía. B permite cargar/descargar en una toma compatible.",
            s.scenario_name, content.description, status
        );
    }
    match tab {
        0 => format!(
            "{}\n\n{}\n\nOBJETIVOS\nCompletar {}/{} paradas y llegar a {}.\nDetenerse a menos de 10 m del punto y por debajo de {:.2} {}.\nAbrir puertas, completar el embarque y cerrarlas para salir.\nRespetar señales y límites. La tracción se corta con puertas abiertas.\n\nPROCEDIMIENTO\n{}\n\n{}",
            s.scenario_name,
            content.description,
            g.passed_stops.len(),
            g.stop_targets.len(),
            g.destination,
            settings.display_speed_mps(0.1),
            settings.speed_unit_label(),
            crate::driving_hud::service_instruction(s),
            "Usá Horarios para consultar todas las paradas y Evaluación para revisar el resultado."
        ),
        1 => {
            let mut out = format!(
                "HORARIOS · reloj {} · {} pasajeros\n\nESTACIÓN              LLEGADA PLAN.  SALIDA PLAN.   LLEGADA REAL  SALIDA REAL   DEMORA\n",
                clock(l.clock_time_s()),
                s.state.passengers
            );
            for (i, stop) in g.stop_targets.iter().enumerate() {
                let result = g.stop_results.iter().find(|r| r.node == stop.node_id);
                let missed = g.missed_stops.iter().any(|r| r.node == stop.node_id);
                let (arrive, depart, delay) = result
                    .map(|r| {
                        (
                            clock(l.start_clock_s + r.actual_arrive_s),
                            clock(l.start_clock_s + r.actual_depart_s),
                            format!("{:+.0}s", r.delay_s),
                        )
                    })
                    .unwrap_or_else(|| {
                        if i == g.next_stop_idx
                            && let Some(arrival) = g.current_arrival_s()
                        {
                            (
                                clock(l.start_clock_s + arrival),
                                "—".into(),
                                format!("{:+.0}s", arrival - stop.arrive_s),
                            )
                        } else {
                            (
                                "—".into(),
                                "—".into(),
                                if missed {
                                    "OMITIDA".into()
                                } else {
                                    "—".into()
                                },
                            )
                        }
                    });
                out += &format!(
                    "{} {:20} {}     {}     {:11} {:11} {}\n",
                    if i == g.next_stop_idx {
                        "▶"
                    } else if missed {
                        "✗"
                    } else if result.is_some() {
                        "✓"
                    } else {
                        " "
                    },
                    stop.name,
                    clock(l.start_clock_s + stop.arrive_s),
                    clock(l.start_clock_s + stop.depart_s),
                    arrive,
                    depart,
                    delay
                );
            }
            out += &format!(
                "\n{}\nPasajeros: {:.0} s · espera de horario: {:.0} s\nModo: {}\n",
                crate::driving_hud::service_instruction(s),
                g.remaining_boarding_s(),
                g.remaining_schedule_s(s.time_s()),
                if g.quick_station_practice {
                    "Práctica rápida (horario libre)"
                } else {
                    "Servicio normal"
                }
            );
            out
        }
        _ => {
            let mut out = format!(
                "EVALUACIÓN · {}\n\nParadas cumplidas: {}/{}\nPenalización total: {:.1}\nPasajeros a bordo: {}\nDistancia recorrida: {:.0} m\nEnergía: {:.2} kWh · combustible: {:.2} kg\n",
                phase_name(g.phase),
                g.stop_results.len(),
                g.stop_targets.len(),
                g.accrued_penalty,
                s.state.passengers,
                s.state.odometer_m,
                s.state.cumulative_energy_j / 3_600_000.0,
                s.state.fuel_consumption_g / 1000.0
            );
            out += &format!(
                "Salidas anticipadas: {}\nModo: {}\n",
                g.stop_results
                    .iter()
                    .filter(|r| r.early_departure_s > 0.0)
                    .count(),
                if g.quick_station_practice {
                    "Práctica rápida"
                } else {
                    "Servicio normal"
                }
            );
            for r in &g.stop_results {
                out += &format!(
                    "\n{}: error {:.1} m · llegada {:.2} {} · demora {:+.0} s · parada {:.0} s",
                    r.name,
                    r.position_error_m,
                    settings.display_speed_mps(r.arrival_speed_mps),
                    settings.speed_unit_label(),
                    r.delay_s,
                    r.dwell_s
                );
            }
            for r in &g.missed_stops {
                out += &format!(
                    "\n{}: OMITIDA · +{:.0} puntos · no se transfirieron pasajeros",
                    r.name, r.penalty
                );
            }
            if let Some(failure) = &g.failure {
                out += &format!("\n\nINCIDENCIA: {failure}");
            }
            out
        }
    }
}
fn phase_name(p: ServicePhase) -> &'static str {
    match p {
        ServicePhase::Approaching => "En recorrido",
        ServicePhase::Boarding => "Embarcando",
        ServicePhase::ReadyToDepart => "Salida autorizada",
        ServicePhase::Completed => "Servicio completado",
        ServicePhase::Failed => "Servicio fallido",
    }
}
fn car_text(s: &LiveDriveSession, index: usize) -> String {
    let Some(c) = s.formation.cars.get(index) else {
        return String::new();
    };
    let cylinder = if index < s.formation.coupled_count {
        s.state.brake_system.cylinders.get(index)
    } else {
        s.formation
            .parked_brakes
            .get(index - s.formation.coupled_count)
    };
    let mut text = format!(
        "COCHE {} · {}\nMasa {:.1} t · longitud {:.1} m · {}\nFreno de mano: {} · manguera: {}\nLlaves delantera / trasera: {} / {}\nTracción: {} · batería: {} · mando múltiple: {}\nFuerza de frenado: {:.1} kN · tubería: {}",
        index + 1,
        c.name,
        openrailsrs_sim::consumable_mass::vehicle_mass_kg(&s.physics, &s.state, index, c.mass_kg)
            / 1000.0,
        c.length_m,
        if index < s.formation.coupled_count {
            "Acoplado"
        } else {
            "Estacionado"
        },
        yes(c.handbrake),
        if c.hose_connected {
            "Conectada"
        } else {
            "Desconectada"
        },
        if c.front_cock_open {
            "Abierta"
        } else {
            "Cerrada"
        },
        if c.rear_cock_open {
            "Abierta"
        } else {
            "Cerrada"
        },
        if !c.powered {
            "Sin motor"
        } else if c.power_on {
            "Conectada"
        } else {
            "Desconectada"
        },
        yes(c.battery_on),
        yes(c.mu_connected),
        cylinder
            .map(|b| b.effective_force_n(s.velocity_mps()) / 1000.0)
            .unwrap_or(0.0),
        cylinder
            .map(|b| if b.air_vented {
                "Venteada (emergencia)"
            } else if b.air_isolated {
                "Aislada"
            } else {
                "Conectada al mando"
            })
            .unwrap_or("—")
    );
    if let Some(uid) = c.activity_uid
        && let Some((service, vehicle)) = openrailsrs_core::activity::native_vehicle_identity(uid)
    {
        text += &format!("\nUID ACT {service} - {vehicle}");
    }
    if let Some((load, capacity)) = s.cargo_load_kg(index) {
        text += &format!(
            "\nMercancía: {:.3} / {:.3} t",
            load / 1000.,
            capacity / 1000.
        );
    }
    if let Some(power) = s
        .state
        .power_supply
        .cars
        .iter()
        .find(|p| p.vehicle == index)
    {
        text += &format!(
            "\nAlimentación principal: {} · auxiliar: {}\nCabina: {} · pasajeros: {}",
            yes(power.supply.main),
            yes(power.supply.auxiliary),
            yes(power.supply.cab),
            yes(power.supply.train_supply)
        );
    }
    text
}
fn advanced_text(
    l: &LiveDrive,
    content: &ActivePlayerContent,
    page: usize,
    settings: &PlayerSettings,
) -> String {
    let s = &l.session;
    let state = &s.state;
    let p = &s.physics;
    let unit = settings.speed_unit_label();
    let mut out = format!("{} · {}\n\n", ADVANCED_PAGES[page], clock(l.clock_time_s()));
    match page {
        0 => {
            out += &format!(
                "Velocidad {:.2} {unit} · límite {:.1} {unit}\nRegulador {:.0}% · freno {:.0}% · inversor {:.2}\nDistancia {:.1} m · tiempo {:.1} s · escala ×{:.0}\nEstado: {}\n{}",
                settings.display_speed_mps(s.velocity_mps()),
                settings.display_speed_mps(s.effective_speed_limit_mps()),
                s.driver_throttle * 100.0,
                s.driver_brake * 100.0,
                s.driver_direction,
                state.odometer_m,
                s.time_s(),
                s.speed_mul,
                phase_name(s.gameplay.phase),
                crate::driving_hud::service_instruction(s)
            )
        }
        1 => {
            out += &format!(
                "Masa total {:.1} t + pasajeros {:.1} t\nLongitud {:.1} m · acoplados {} / {}\n\n",
                p.mass_kg / 1000.0,
                state.extra_mass_kg / 1000.0,
                s.formation.length_m(),
                s.formation.coupled_count,
                s.formation.cars.len()
            );
            for (i, c) in s.formation.cars.iter().enumerate() {
                out += &format!(
                    "{:2} {:28} {:6.1} t · {}\n",
                    i + 1,
                    c.name,
                    c.mass_kg / 1000.0,
                    if i < s.formation.coupled_count {
                        "Acoplado"
                    } else {
                        "Estacionado"
                    }
                );
            }
        }
        2 => {
            out += &traction_text(s, settings);
            for (car, electric) in p.electric.cars.iter().zip(&state.electric.cars) {
                out += &format!(
                    "Vehículo {} · {} · vía {:.0} V · contacto {:.0} V\nPantógrafo {:.0}% · disyuntor {}\n{}\n\n",
                    car.vehicle + 1,
                    car.params.pickup.label(),
                    electric.line_voltage_v,
                    electric.contact_voltage_v,
                    electric.pantograph_fraction * 100.,
                    electric.breaker.label(),
                    electric.loss.label()
                );
            }
            out += &format!(
                "Potencia nominal instalada {:.0} kW\nEsfuerzo máximo {:.1} kN\nCaldera {}\n\n",
                p.max_power_w / 1000.0,
                p.max_tractive_effort_n / 1000.0,
                state
                    .boiler_state
                    .as_ref()
                    .map(|b| format!(
                        "{:.2} bar · agua {:.0} kg · carbón {:.0} kg",
                        b.pressure_bar, b.water_kg, b.coal_kg
                    ))
                    .unwrap_or_else(|| "No instalada".into())
            );
            for (i, rpm) in state.diesel_rpm.iter().enumerate() {
                out += &format!(
                    "Motor {}: {:.0} rpm · demanda efectiva {:.1}% · temperatura normalizada {:.3}\n",
                    i + 1,
                    rpm,
                    state.diesel_apparent_throttle.get(i).unwrap_or(&0.0) * 100.0,
                    state.diesel_motor_heat.get(i).unwrap_or(&0.0)
                );
            }
        }
        3 | 4 => {
            for (i, c) in s
                .formation
                .cars
                .iter()
                .enumerate()
                .filter(|(_, c)| c.powered)
            {
                out += &format!(
                    "Unidad {} · {} · {} · {}\nBatería {} · mando múltiple {}\n",
                    i + 1,
                    c.name,
                    if c.power_on {
                        "Tracción conectada"
                    } else {
                        "Tracción cortada"
                    },
                    if i < s.formation.coupled_count {
                        "Mando de la formación"
                    } else {
                        "Sección estacionada"
                    },
                    yes(c.battery_on),
                    yes(c.mu_connected)
                );
            }
            out += &format!(
                "\nEnergía acumulada {:.3} kWh\nRecuperada {:.3} kWh · consumo diésel {:.3} kg",
                state.cumulative_energy_j / 3_600_000.0,
                state.regen_energy_j / 3_600_000.0,
                state.fuel_consumption_g / 1000.0
            );
        }
        5 => {
            out += &format!(
                "Mando de freno {:.0}% · propagación {:.0} m/s\n\nCOCHE   CILINDRO kN   FRENO MANO kN   TUBERÍA\n",
                s.driver_brake * 100.0,
                state.brake_system.pipe_speed_mps
            );
            for (i, b) in state.brake_system.cylinders.iter().enumerate() {
                out += &format!(
                    "{:3}     {:9.2}       {:9.2}     {}\n",
                    i + 1,
                    b.current_force_n / 1000.0,
                    b.handbrake_force_n / 1000.0,
                    if b.air_vented {
                        "Venteada"
                    } else if b.air_isolated {
                        "Aislada"
                    } else {
                        "Conectada"
                    }
                );
            }
        }
        6 => {
            let grade = s
                .path_data
                .get(state.edge_index)
                .map(|e| e.grade_at(state.pos_on_edge_m))
                .unwrap_or(0.0);
            out += &format!(
                "Tracción diésel calculada {:.2} kN\nFrenado efectivo {:.2} kN\nResistencia Davis {:.2} kN\nResistencia de pendiente {:.2} kN ({:+.2}%)\n\n",
                state.diesel_traction_force_n.iter().sum::<f64>() / 1000.0,
                s.wheel_rail_brake_forces_n().iter().sum::<f64>() / 1000.0,
                p.davis.resistance_n(s.velocity_mps()) / 1000.0,
                s.effective_mass_kg() * 9.81 * grade / 100.0 / 1000.0,
                grade
            );
            for (i, c) in state.couplers.iter().enumerate() {
                out += &format!(
                    "Enganche {}: extensión {:.4} m · {}\n",
                    i + 1,
                    c.extension_m,
                    if c.broken { "Roto" } else { "Conectado" }
                );
                if let Some(profile) = &c.native_profile {
                    out += &format!(
                        "  Autor: fuerza {:.1} kN · tope {:.0} / {:.0} mm\n  Energía elástica {:.2} kJ · absorbida {:.2} kJ · impactos fuera de rango {}{}\n",
                        if profile.rigid {
                            c.memory.constraint_force_n
                        } else {
                            c.memory.previous_force_n
                        } / 1000.,
                        (-c.extension_m).max(0.) * 1000.,
                        profile.compression.stroke_m() * 1000.,
                        c.memory.stored_energy_j / 1000.,
                        c.memory.absorbed_energy_j / 1000.,
                        c.memory.impact_out_of_range_count,
                        if c.memory.warning_exceeded {
                            " · límite de esfuerzo excedido"
                        } else {
                            ""
                        }
                    );
                }
            }
        }
        7 => {
            out += &format!(
                "Tramo actual {} · posición {:.1} m\nTramos ocupados {} · señales con orden manual {}\n\n",
                s.current_edge_id().unwrap_or("—"),
                s.pos_on_edge_m(),
                s.occupied_edges().len(),
                s.signal_overrides.len()
            );
            for (id, aspect) in &s.signal_overrides {
                out += &format!("Señal {id}: {}\n", aspect_name(*aspect));
            }
            out += "\nTRÁFICO EN VIVO\n";
            out += &format!(
                "Reservas del próximo bloque: {} intervalos propios · {} de otros servicios\n",
                s.own_track_reservations.len(),
                s.external_track_reservations.len()
            );
            out += &format!(
                "Cambios enclavados: {} propios · {} de otros · desvíos alternativos {}\n",
                s.dispatcher.own_locks.len(),
                s.dispatcher.other_locks.len(),
                s.dispatcher.reroutes
            );
            if !s.dispatcher.waiting_for.is_empty() {
                out += &format!(
                    "Esperando a: {}{}\n",
                    s.dispatcher.waiting_for.join(", "),
                    if s.dispatcher.deadlock {
                        " · conflicto circular; buscando alternativa"
                    } else {
                        ""
                    }
                );
            }
            for lock in s
                .dispatcher
                .own_locks
                .iter()
                .chain(&s.dispatcher.other_locks)
            {
                out += &format!(
                    "Cambio {}: {:?} · {}\n",
                    lock.node, lock.position, lock.owner
                );
            }
            for service in &l.traffic.services {
                out += &format!(
                    "{}: {} · {:.1} {unit} · {} paradas · {}\n",
                    service.id,
                    if !service.departed {
                        "Salida pendiente"
                    } else if service.session.arrived {
                        "Recorrido terminado"
                    } else {
                        phase_name(service.session.gameplay.phase)
                    },
                    settings.display_speed_mps(service.session.velocity_mps()),
                    service.session.gameplay.stop_results.len(),
                    service.session.current_edge_id().unwrap_or("—")
                );
            }
        }
        8 => {
            out += &format!(
                "Clima {} · estación {}\nHora local {}\nSombras y campo visual se ajustan en F10\nEl sol se calcula con fecha, latitud, longitud y reloj de la ruta.",
                content.weather.label(),
                l.season,
                clock(l.clock_time_s())
            )
        }
        _ => {
            out += &format!(
                "Paso físico {:.3} s · odómetro {:.2} m\nTramo {} / {} · formación {} coches\nLa escenografía se carga alrededor del tren según la distancia elegida.\nF3 muestra métricas de FPS, streaming y render.",
                s.realtime_physics_dt(),
                state.odometer_m,
                state.edge_index + 1,
                state.path_edges.len(),
                s.formation.coupled_count
            )
        }
    }
    out
}
fn help_text(s: &PlayerSettings, live: Option<&LiveDrive>) -> String {
    use PlayerAction::*;
    let key = |action| s.key_label(action);
    let mut out = String::new();
    if let Some(live) = live {
        let hint = crate::driving_hud::cab_hint(&live.session, s);
        out += &format!("EN TU CABINA\n{hint}\n\n");
    }
    out += &format!(
        "PRIMER VIAJE\n{} abre el servicio. Revisá la parada, la señal y la hora de salida.\n\
        {} abre o cierra las puertas. Esperá la autorización de salida.\n\
        {} y {} mueven el inversor. Soltá el freno del tren con [{}].\n\
        {} aumenta el regulador y {} lo reduce. Para frenar, bajalo y usá [{}].\n\
        {} cambia a cabina y {} muestra el tren desde afuera.\n\
        {} muestra FPS y memoria. {} abre los ajustes. Esc cierra la ayuda.\n\nCONTROLES ACTUALES\n\n",
        key(Notebook),
        key(Doors),
        key(Forward),
        key(Reverse),
        key(BrakeDown),
        key(ThrottleUp),
        key(ThrottleDown),
        key(BrakeUp),
        key(DriverCamera),
        key(ExteriorCamera),
        key(DebugHud),
        key(Settings)
    );
    for action in PlayerAction::ALL {
        out += &format!("{:9} {}\n", s.key_label(action), action.label());
    }
    out + "\nEsc pausa o cierra la ventana. Usá las flechas para mover la cámara.\nRePág y AvPág cambian la altura. La rueda acerca o aleja la vista.\nEn la cabina 3D, arrastrá las palancas y hacé clic en los interruptores.\nEl nombre del control bajo el cursor aparece abajo."
}
fn scroll_panel(
    mut wheel: MessageReader<MouseWheel>,
    mut panels: Query<&mut ScrollPosition, With<PlayerScroll>>,
    ui: Res<PlayerUiState>,
) {
    if ui.panel == PlayerPanel::None {
        wheel.clear();
        return;
    }
    for ev in wheel.read() {
        let delta = ev.y
            * if ev.unit == MouseScrollUnit::Line {
                34.0
            } else {
                1.0
            };
        for mut scroll in &mut panels {
            scroll.0.y = (scroll.0.y - delta).max(0.0);
        }
    }
}

#[derive(Clone, Debug)]
pub struct MonitorEvent {
    pub distance_m: f64,
    pub text: String,
    pub color: Color,
}
pub fn monitor_events(s: &LiveDriveSession, settings: &PlayerSettings) -> Vec<MonitorEvent> {
    let head = s.head_chainage_m();
    let mut before = 0.0;
    let mut out = vec![];
    let mut previous_limit = None;
    for (index, eid) in s.state.path_edges.iter().enumerate() {
        let Some(edge) = s.graph.edge(eid) else {
            continue;
        };
        let physics = s.path_data.get(index);
        let initial_limit = physics.map_or(edge.speed_limit_mps, |p| p.speed_limit_at(0.0));
        if before - head >= 0.0
            && before - head <= 5000.0
            && previous_limit.is_some_and(|v: f64| (v - initial_limit).abs() > 0.01)
        {
            out.push(MonitorEvent {
                distance_m: before - head,
                text: format!(
                    "Límite {:.0} {}",
                    settings.display_speed_mps(initial_limit),
                    settings.speed_unit_label()
                ),
                color: CAUTION,
            });
        }
        if let Some(physics) = physics {
            for post in &physics.profile.speed_posts {
                let distance = before + post.position_m - head;
                if (0.0..=5000.0).contains(&distance) {
                    out.push(MonitorEvent {
                        distance_m: distance,
                        text: format!(
                            "Límite {:.0} {}",
                            settings.display_speed_kmh(post.speed_limit_kmh),
                            settings.speed_unit_label()
                        ),
                        color: CAUTION,
                    });
                }
            }
        }
        for signal in s.graph.signals_on_edge(eid) {
            let d = before + signal.position_m - head;
            if (0.0..=5000.0).contains(&d) {
                let aspect = s.signal_aspect(&signal.id).unwrap_or(signal.aspect);
                out.push(MonitorEvent {
                    distance_m: d,
                    text: format!("● {}", aspect_name(aspect)),
                    color: aspect_color(aspect),
                });
            }
        }
        if let Some(node) = s.graph.node(&edge.to.0)
            && matches!(node.kind, NodeKind::Switch { .. })
        {
            let d = before + edge.length_m - head;
            if (0.0..=5000.0).contains(&d) {
                out.push(MonitorEvent {
                    distance_m: d,
                    text: format!("◆ Cambio {}", edge.to.0),
                    color: ACCENT,
                });
            }
        }
        previous_limit =
            Some(physics.map_or(edge.speed_limit_mps, |p| p.speed_limit_at(edge.length_m)));
        before += edge.length_m;
    }
    for stop in s
        .gameplay
        .stop_targets
        .iter()
        .skip(s.gameplay.next_stop_idx)
    {
        let d = stop.cum_dist_m - head;
        if (0.0..=5000.0).contains(&d) {
            out.push(MonitorEvent {
                distance_m: d,
                text: format!("■ {}", stop.name),
                color: ACCENT,
            });
        }
    }
    out.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
    out
}
fn update_monitor(
    mut commands: Commands,
    time: Res<Time>,
    mut last: Local<f32>,
    ui: Res<PlayerUiState>,
    live: Option<Res<LiveDrive>>,
    settings: Res<PlayerSettings>,
    mut roots: Query<&mut Visibility, With<TrackMonitorRoot>>,
    bodies: Query<(Entity, Option<&Children>), With<TrackMonitorBody>>,
) {
    for mut vis in &mut roots {
        *vis = if ui.monitor && ui.panel == PlayerPanel::None {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    if !ui.monitor {
        return;
    }
    *last += time.delta_secs();
    if *last < 0.4 && !settings.is_changed() && !ui.is_changed() {
        return;
    }
    *last = 0.0;
    let Some(l) = live else { return };
    let Ok((root, children)) = bodies.single() else {
        return;
    };
    if let Some(children) = children {
        for child in children {
            commands.entity(*child).despawn();
        }
    }
    let events = monitor_events(&l.session, &settings);
    commands.entity(root).with_children(|p| {
        line(p, Vec2::new(20.0, 14.0), Vec2::new(20.0, 245.0), 3.0, MUTED);
        label(
            p,
            format!(
                "Límite actual {:.0} {}",
                settings.display_speed_mps(l.session.effective_speed_limit_mps()),
                settings.speed_unit_label()
            ),
            11.0,
            TEXT,
        );
        let mut last_y = 12.0_f32;
        for event in events.iter().take(7) {
            let y = (28.0 + (event.distance_m / 5000.0) as f32 * 195.0)
                .max(last_y + 26.0)
                .min(218.0);
            last_y = y;
            line(
                p,
                Vec2::new(15.0, y + 7.0),
                Vec2::new(27.0, y + 7.0),
                3.0,
                event.color,
            );
            p.spawn(Node {
                position_type: PositionType::Absolute,
                left: Val::Px(32.0),
                top: Val::Px(y),
                ..default()
            })
            .with_children(|p| {
                label(
                    p,
                    format!("{} · {:.0} m", event.text, event.distance_m),
                    11.0,
                    event.color,
                );
            });
        }
        p.spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(4.0),
            bottom: Val::Px(0.0),
            ..default()
        })
        .with_children(|p| {
            label(p, "▲ Tren · distancia hacia adelante", 11.0, TEXT);
        });
    });
}
pub(crate) fn apply_settings(
    settings: Res<PlayerSettings>,
    opts: Option<ResMut<crate::launch::ViewerLaunchOpts>>,
    mut lights: Query<&mut DirectionalLight>,
    sun: Option<Res<crate::route_lighting::RouteSunState>>,
    mut fog: ResMut<crate::sky::FogState>,
    mut scale: ResMut<UiScale>,
) {
    crate::launch::set_viewing_distance_m(settings.view_distance_m);
    if let Some(mut opts) = opts {
        opts.cab_fov_deg = Some(settings.cab_fov_deg);
    }
    for mut light in &mut lights {
        light.shadow_maps_enabled =
            settings.shadows && sun.as_ref().is_none_or(|s| s.direction.y > 0.0025);
    }
    fog.enabled = settings.fog;
    scale.0 = settings.ui_scale;
}

pub(crate) fn apply_weather(
    content: Res<ActivePlayerContent>,
    mut precipitation: ResMut<crate::precipitation::PrecipitationState>,
    state: Option<Res<crate::weather_state::WeatherState>>,
) {
    precipitation.enabled = matches!(
        content.weather,
        PlayerWeather::Rain | PlayerWeather::Snow | PlayerWeather::Storm
    );
    if let Some(state) = state.as_ref() {
        precipitation.enabled = state.atmosphere.rain.max(state.atmosphere.snow) > 0.002;
    }
    precipitation.snow = state
        .as_ref()
        .map_or(content.weather == PlayerWeather::Snow, |s| {
            s.atmosphere.snow > s.atmosphere.rain
        });
    crate::shapes::set_scenery_snow(
        state
            .as_ref()
            .map_or(precipitation.snow, |s| s.atmosphere.snow_cover > 0.5),
    );
}

fn activate_resource_links(
    settings: Res<PlayerSettings>,
    mut menu: ResMut<PlayerLaunchMenu>,
    mut ui: ResMut<PlayerUiState>,
    mut previous: Local<Option<Vec<std::path::PathBuf>>>,
) {
    if previous.as_ref() == Some(&settings.shared_installations) {
        return;
    }
    *previous = Some(settings.shared_installations.clone());
    if openrailsrs_formats::resource_links::configured() != settings.shared_installations {
        match openrailsrs_formats::resource_links::configure(&settings.shared_installations) {
            Ok(()) => menu.refresh_installed_content(),
            Err(error) => ui.notice = format!("Recursos compartidos: {error}"),
        }
        ui.rebuild = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn menu_app() -> App {
        let mut menu = PlayerLaunchMenu::discover(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
            None,
        );
        // Navigation tests use a complete, owned laboratory with a country
        // label; an uninstalled Mitre pilot must not count as a playable route.
        let mut fixture = menu
            .services
            .iter()
            .find(|s| s.source.ends_with("player_lab/scenario.toml"))
            .unwrap()
            .clone();
        fixture.edition = Some("Mitre · navegación de prueba".into());
        menu.routes.push(fixture.edition.clone().unwrap());
        menu.services.push(fixture);
        menu.test_refresh_catalogue();
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .insert_state(ViewerAppState::Menu)
            .init_resource::<PlayerUiState>()
            .init_resource::<crate::formation_builder::FormationBuilder>()
            .init_resource::<crate::service_builder::ServiceBuilder>()
            .init_resource::<crate::campaign_play::CampaignPlay>()
            .init_resource::<crate::incident_recording::IncidentRecording>()
            .init_resource::<previews::Previews>()
            .init_resource::<crate::save_history::SaveHistory>()
            .init_resource::<crate::player_study::PlayerStudy>()
            .init_resource::<crate::library_tools::LibraryTools>()
            .init_resource::<crate::issue_report::Reports>()
            .init_resource::<crate::formation_builder::FormationBuilder>()
            .init_resource::<crate::service_builder::ServiceBuilder>()
            .init_resource::<crate::campaign_play::CampaignPlay>()
            .init_resource::<crate::incident_recording::IncidentRecording>()
            .insert_resource(menu)
            .init_resource::<crate::official_content::OfficialContent>()
            .init_resource::<PlayerSettings>()
            .init_resource::<PlayerLaunchQueue>()
            .init_resource::<ActivePlayerContent>()
            .init_resource::<CameraFollowMode>()
            .init_resource::<DriverLookOffset>()
            .init_resource::<crate::floating_origin::FloatingOrigin>()
            .init_resource::<crate::camera::CameraMode>()
            .init_resource::<crate::camera::LiveDriverCab>()
            .init_resource::<crate::camera::PassengerCamState>()
            .init_resource::<crate::cab_cvf_overlay::CabCvfOverlayState>()
            .init_resource::<crate::cab_cvf::CabCvfState>()
            .init_resource::<crate::teleport::TeleportDialog>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .add_message::<KeyboardInput>()
            .add_message::<AppExit>()
            .add_systems(
                Update,
                (player_keys, choice_keys, handle_buttons, build_panel).chain(),
            );
        let camera = app.world_mut().spawn_empty().id();
        let mut ui = app.world_mut().resource_mut::<PlayerUiState>();
        ui.panel = PlayerPanel::Menu;
        ui.in_start_menu = true;
        ui.camera = Some(camera);
        app
    }
    fn click(app: &mut App, predicate: impl Fn(&UiCommand) -> bool) {
        let mut query = app.world_mut().query::<(Entity, &UiCommand)>();
        let entity = query
            .iter(app.world())
            .find(|(_, cmd)| predicate(cmd))
            .map(|(entity, _)| entity)
            .expect("expected a visible command");
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .reset_all();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.world_mut().entity_mut(entity).insert(Pressed);
        app.update();
        if let Ok(mut button) = app.world_mut().get_entity_mut(entity) {
            button.remove::<Pressed>();
        }
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .reset_all();
    }
    fn escape(app: &mut App) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
    }
    #[test]
    fn new_game_starts_with_direct_countries_before_routes_or_trains() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        let ui = app.world().resource::<PlayerUiState>();
        assert_eq!(ui.new_game_step, NewGameStep::Country);
        assert!(!ui.country_chosen);
        let mut commands = app.world_mut().query::<&UiCommand>();
        let countries = commands
            .iter(app.world())
            .filter_map(|cmd| {
                if let UiCommand::SelectCountry(index) = cmd {
                    Some(*index)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(
            countries,
            (0..menu_country::COUNTRIES.len()).collect::<Vec<_>>()
        );
        assert!(!commands.iter(app.world()).any(|cmd| matches!(
            cmd,
            UiCommand::Start
                | UiCommand::ShowChoices(_)
                | UiCommand::FocusSearch(_)
                | UiCommand::NewGameStep(
                    NewGameStep::Route | NewGameStep::Train | NewGameStep::Environment
                )
        )));
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(1)));
        let menu = app.world().resource::<PlayerLaunchMenu>();
        let ui = app.world().resource::<PlayerUiState>();
        assert_eq!(ui.new_game_step, NewGameStep::Route);
        assert!(ui.country_chosen);
        assert!(menu_country::route_matches(menu, menu.route, 1));
        let routes = choices::filtered(
            menu,
            ChoiceKind::Route,
            &ui.choice_search[0],
            app.world().resource::<PlayerSettings>(),
        );
        assert!(!routes.is_empty());
        assert!(
            routes
                .iter()
                .all(|&index| menu_country::country(&menu.routes[index]) == 1)
        );
        let services = choices::filtered(
            menu,
            ChoiceKind::Service,
            &ui.choice_search[1],
            app.world().resource::<PlayerSettings>(),
        );
        // Country filtering preserves membership; display order is now by name.
        let mut membership = services.clone();
        membership.sort_unstable();
        let mut expected = menu.service_indices();
        expected.sort_unstable();
        assert_eq!(membership, expected);
        assert_eq!(
            menu.current().unwrap().route_dir,
            menu.services[services[0]].route_dir
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Train))
        });
        let menu = app.world().resource::<PlayerLaunchMenu>();
        let ui = app.world().resource::<PlayerUiState>();
        assert_eq!(ui.choice_search[ChoiceKind::Consist.slot()].country, 0);
        assert_eq!(
            choices::filtered(
                menu,
                ChoiceKind::Consist,
                &ui.choice_search[2],
                app.world().resource::<PlayerSettings>()
            )
            .len(),
            menu.consists.len()
        );
        let foreign = (0..menu.consists.len())
            .find(|&index| menu_country::country(&menu.consist_origin_label(index)) != 1)
            .expect("global stock includes other origins");
        let name = menu.consists[foreign]
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        app.world_mut()
            .resource_mut::<PlayerUiState>()
            .choice_search[2]
            .query = name;
        app.world_mut().resource_mut::<PlayerUiState>().rebuild = true;
        app.update();
        click(
            &mut app,
            |cmd| matches!(cmd, UiCommand::SelectChoice(ChoiceKind::Consist, index) if *index == foreign),
        );
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().consist, foreign);
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[0].country,
            1
        );
    }
    #[test]
    fn startup_opens_creation_and_advanced_tools_preserve_the_trip() {
        let mut app = menu_app();
        app.add_systems(Startup, enter_menu);
        app.update();
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::NewGame
        );
        assert_eq!(
            app.world().resource::<PlayerUiState>().new_game_step,
            NewGameStep::Country
        );
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        let before = {
            let menu = app.world().resource::<PlayerLaunchMenu>();
            (menu.route, menu.service, menu.consist, menu.start_time_s)
        };
        let mut query = app.world_mut().query::<&UiCommand>();
        assert!(!query.iter(app.world()).any(|cmd| matches!(
            cmd,
            UiCommand::ServiceEditorStart | UiCommand::Open(PlayerPanel::Practice)
        )));
        click(&mut app, |cmd| matches!(cmd, UiCommand::NewGameAdvanced));
        assert!(
            query
                .iter(app.world())
                .any(|cmd| matches!(cmd, UiCommand::ServiceEditorStart))
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Train))
        });
        assert!(app.world().resource::<PlayerUiState>().new_game_advanced);
        assert!(
            query
                .iter(app.world())
                .any(|cmd| matches!(cmd, UiCommand::FormationEditorStart))
        );
        click(&mut app, |cmd| matches!(cmd, UiCommand::NewGameAdvanced));
        assert!(!query.iter(app.world()).any(|cmd| matches!(
            cmd,
            UiCommand::FormationEditorStart
                | UiCommand::ChoiceFilter(_, _)
                | UiCommand::ChoiceSort(_)
        )));
        let menu = app.world().resource::<PlayerLaunchMenu>();
        assert_eq!(
            (menu.route, menu.service, menu.consist, menu.start_time_s),
            before
        );
    }

    #[test]
    fn separate_train_lists_page_independently_and_reject_launch_of_electric_stock_without_supply()
    {
        use openrailsrs_core::electrification::{
            ElectricPickup, ElectricSupply, ElectricVehicleParams,
        };
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            // Installed author packs can change the first route. Exercise the
            // list/supply rules against a known complete owned laboratory.
            let service = menu
                .services
                .iter()
                .position(|s| s.source.ends_with("examples/player_lab/scenario.toml"))
                .expect("Owned player laboratory is available");
            menu.service = service;
            for route in 0..menu.routes.len() {
                menu.route = route;
                if menu.service_indices().contains(&service) {
                    break;
                }
            }
            menu.refresh_choices();
            assert!(menu.current().unwrap().content.laboratory);
            menu.consists = (0..8)
                .map(|i| std::path::PathBuf::from(format!("/own/train_{i}.con")))
                .collect();
            menu.consist = 0;
            menu.consist_audits.clear();
            for i in 0..8 {
                let ast = openrailsrs_formats::parse_named_stf(if i % 2 == 0 {
                    "Engine ( Type ( Diesel ) )"
                } else {
                    "Engine ( Type ( Electric ) )"
                })
                .unwrap();
                let mut declared = openrailsrs_formats::parse_vehicle_content_metadata(&ast, true);
                declared.curve.track_gauge_m = Some(1.435);
                if i % 2 == 1 {
                    declared.electric = Some(ElectricVehicleParams::default());
                }
                let path = menu.consists[i].clone();
                menu.consist_audits.insert(
                    path,
                    openrailsrs_train::ConsistAudit {
                        vehicles: 1,
                        powered_vehicles: 1,
                        compatibility: vec![
                            openrailsrs_train::consist_audit::VehicleCompatibility {
                                vehicle: 0,
                                stock_path: "own.eng".into(),
                                source_sha256: String::new(),
                                declared,
                                limitations: vec![],
                            },
                        ],
                        ..default()
                    },
                );
            }
        }
        app.world_mut().resource_mut::<previews::Previews>().railway =
            Some(previews::RailwayInfo {
                gauge_m: 1.435,
                supply: ElectricSupply {
                    kind: ElectricPickup::None,
                    voltage_v: 0.,
                },
                section_supplies: vec![],
                missing: vec![],
                clearance: None,
            });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Train))
        });
        let mut query = app.world_mut().query::<(Entity, &UiCommand)>();
        for (index, list) in [(0, "train-ready-list"), (1, "train-unavailable-list")] {
            let mut entity = query.iter(app.world()).find(|(_,cmd)|matches!(cmd,UiCommand::SelectChoice(ChoiceKind::Consist,i) if *i==index)).unwrap().0;
            loop {
                if app
                    .world()
                    .get::<Name>(entity)
                    .is_some_and(|name| name.as_str() == list)
                {
                    break;
                }
                entity = app
                    .world()
                    .get::<ChildOf>(entity)
                    .expect("train must belong to its own list")
                    .parent();
            }
        }
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::TrainChoicePage(1, 1))
        });
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[2].train_pages,
            [0, 1]
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::SelectChoice(ChoiceKind::Consist, 7))
        });
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().consist, 7);
        assert!(
            !query
                .iter(app.world())
                .any(|(_, cmd)| matches!(cmd, UiCommand::Start))
        );
        // A stale/externally queued Start must use the same restriction as the lists.
        let fake = app
            .world_mut()
            .spawn((UiCommand::Start, Hovered::default()))
            .id();
        click(&mut app, |cmd| matches!(cmd, UiCommand::Start));
        assert!(app.world().resource::<PlayerLaunchQueue>().0.is_none());
        assert!(
            app.world()
                .resource::<PlayerUiState>()
                .notice
                .contains("alimentación")
        );
        app.world_mut().despawn(fake);
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::FocusSearch(ChoiceKind::Consist))
        });
        type_search(&mut app, Key::End, None);
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            let path = menu.consists[7].clone();
            let vehicle =
                &mut menu.consist_audits.get_mut(&path).unwrap().compatibility[0].declared;
            vehicle.engine_type = Some("Diesel".into());
            vehicle.electric = None;
        }
        // Reclassification by a completed audit must preserve keyboard identity.
        type_search(&mut app, Key::Enter, None);
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().consist, 7);
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[2].train_pages[0],
            1
        );
        // The audit stub describes a compatible train, but /own/train_7.con
        // is deliberately not a real formation. Its activity still requires
        // the background check before the launch button can be enabled.
        let menu = app.world().resource::<PlayerLaunchMenu>();
        let railway = app
            .world()
            .resource::<previews::Previews>()
            .railway
            .as_ref();
        assert!(train_selection::assess(menu, menu.consist, railway).can_run());
        assert!(
            !query
                .iter(app.world())
                .any(|(_, cmd)| matches!(cmd, UiCommand::Start))
        );
        let identity = app.world().resource::<PlayerUiState>().choice_search[2]
            .cursor_identity
            .clone();
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            for i in [1, 3, 5] {
                let path = menu.consists[i].clone();
                let vehicle =
                    &mut menu.consist_audits.get_mut(&path).unwrap().compatibility[0].declared;
                vehicle.engine_type = Some("Diesel".into());
                vehicle.electric = None;
            }
        }
        app.world_mut().resource_mut::<PlayerUiState>().rebuild = true;
        app.update();
        let stale = app
            .world_mut()
            .spawn((UiCommand::TrainChoicePage(1, 1), Hovered::default()))
            .id();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::TrainChoicePage(1, 1))
        });
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[2].cursor_identity,
            identity
        );
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().consist, 7);
        assert!(
            app.world()
                .resource::<PlayerUiState>()
                .notice
                .contains("La lista cambió")
        );
        app.world_mut().despawn(stale);
    }
    #[test]
    fn all_unknown_and_empty_countries_keep_selection_and_launch_consistent() {
        let mut app = menu_app();
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            let mut service = menu
                .services
                .iter()
                .find(|s| s.source.ends_with("player_lab/scenario.toml"))
                .unwrap()
                .clone();
            service.edition = Some("Unlisted country fixture".into());
            menu.services.push(service);
            menu.routes.push("Unlisted country fixture".into());
            menu.test_refresh_catalogue();
            // France has no route in this fixture; installing a French train
            // cannot make an existing route French.
            assert!(
                !menu
                    .routes
                    .iter()
                    .any(|name| menu_country::country(name) == 7)
            );
        }
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(6)));
        {
            let ui = app.world().resource::<PlayerUiState>();
            let menu = app.world().resource::<PlayerLaunchMenu>();
            assert!(menu_country::route_matches(menu, menu.route, 6));
            let routes = choices::filtered(
                menu,
                ChoiceKind::Route,
                &ui.choice_search[0],
                app.world().resource::<PlayerSettings>(),
            );
            assert!(routes.contains(&(menu.routes.len() - 1)));
            assert!(
                routes
                    .iter()
                    .all(|&index| menu_country::country(&menu.routes[index]) == 6)
            );
        }
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Country))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(7)));
        assert!(!menu_country::route_available(
            app.world().resource::<PlayerUiState>(),
            app.world().resource::<PlayerLaunchMenu>()
        ));
        let mut commands = app.world_mut().query::<&UiCommand>();
        assert!(!commands.iter(app.world()).any(|cmd| matches!(
            cmd,
            UiCommand::Start | UiCommand::ShowChoices(_) | UiCommand::FocusSearch(_)
        )));
        // Later tabs cannot launch the previous country's route.
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Train))
        });
        assert_eq!(
            app.world().resource::<PlayerUiState>().new_game_step,
            NewGameStep::Route
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Country))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        let menu = app.world().resource::<PlayerLaunchMenu>();
        let ui = app.world().resource::<PlayerUiState>();
        assert!(menu_country::route_available(ui, menu));
        assert_eq!(
            choices::filtered(
                menu,
                ChoiceKind::Route,
                &ui.choice_search[0],
                app.world().resource::<PlayerSettings>()
            )
            .len(),
            (0..menu.routes.len())
                .filter(|&i| menu.route_playable(i))
                .count()
        );
    }
    #[test]
    fn country_survives_filter_reset_and_rejects_invalid_selection_without_mutation() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(1)));
        click(&mut app, |cmd| matches!(cmd, UiCommand::NewGameAdvanced));
        click(&mut app, |cmd| {
            matches!(
                cmd,
                UiCommand::ChoiceFilter(ChoiceKind::Route, choices::ChoiceFilter::Toggle)
            )
        });
        click(&mut app, |cmd| {
            matches!(
                cmd,
                UiCommand::ChoiceFilter(ChoiceKind::Route, choices::ChoiceFilter::Reset)
            )
        });
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[0].country,
            1
        );
        assert!(menu_country::route_available(
            app.world().resource::<PlayerUiState>(),
            app.world().resource::<PlayerLaunchMenu>()
        ));
        let before = app.world().resource::<PlayerLaunchMenu>().route;
        let invalid = app
            .world_mut()
            .spawn((
                UiCommand::SelectCountry(menu_country::COUNTRIES.len()),
                Hovered::default(),
            ))
            .id();
        click(
            &mut app,
            |cmd| matches!(cmd, UiCommand::SelectCountry(index) if *index == menu_country::COUNTRIES.len()),
        );
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().route, before);
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[0].country,
            1
        );
        assert!(!app.world().resource::<PlayerUiState>().notice.is_empty());
        app.world_mut().despawn(invalid);
        // Explicit QA capture pages select all countries without changing the
        // user-facing first step. They retain their direct Train entry point.
        let mut ui = app.world_mut().resource_mut::<PlayerUiState>();
        launcher::capture_page(&mut ui, "train");
        assert_eq!(ui.new_game_step, NewGameStep::Train);
        assert!(ui.country_chosen);
        assert_eq!(ui.choice_search[0].country, 0);
        launcher::capture_page(&mut ui, "country");
        assert_eq!(ui.new_game_step, NewGameStep::Country);
        assert!(!ui.country_chosen);
    }
    #[test]
    fn quick_start_requires_a_complete_selected_service_and_current_validation() {
        let mut app = menu_app();
        app.update();
        let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while menu.launch_validation_reason().is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "{:?}",
                menu.launch_validation_reason()
            );
            menu.poll_consist_audits();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(menu.quick_trip());
        menu.start_time_s += 1.;
        assert!(!menu.quick_trip());
        menu.service = usize::MAX;
        assert!(!menu.quick_trip());
    }

    #[test]
    fn home_actions_and_nested_details_return_without_losing_the_trip() {
        let mut app = menu_app();
        app.update();
        for destination in [
            PlayerPanel::NewGame,
            PlayerPanel::Continue,
            PlayerPanel::Content,
            PlayerPanel::Settings,
        ] {
            click(
                &mut app,
                |cmd| matches!(cmd, UiCommand::Open(panel) if *panel == destination),
            );
            assert_eq!(app.world().resource::<PlayerUiState>().panel, destination);
            escape(&mut app);
            assert_eq!(
                app.world().resource::<PlayerUiState>().panel,
                PlayerPanel::Menu
            );
        }
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            menu.start_time_s = 12345.;
            menu.weather = PlayerWeather::Snow;
        }
        let before = {
            let menu = app.world().resource::<PlayerLaunchMenu>();
            (menu.route, menu.service, menu.consist, menu.path)
        };
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Train))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::MissingResources))
        });
        escape(&mut app);
        let ui = app.world().resource::<PlayerUiState>();
        assert_eq!(ui.panel, PlayerPanel::NewGame);
        assert_eq!(ui.new_game_step, NewGameStep::Train);
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Environment))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::NewGameAdvanced));
        assert!(app.world().resource::<PlayerUiState>().new_game_advanced);
        let menu = app.world().resource::<PlayerLaunchMenu>();
        assert_eq!((menu.route, menu.service, menu.consist, menu.path), before);
        assert_eq!(menu.start_time_s, 12345.);
        assert_eq!(menu.weather, PlayerWeather::Snow);
    }
    fn type_search(app: &mut App, logical_key: Key, text: Option<&str>) {
        let window = app.world().resource::<PlayerUiState>().camera.unwrap();
        app.world_mut()
            .resource_mut::<Messages<KeyboardInput>>()
            .write(KeyboardInput {
                key_code: KeyCode::KeyA,
                logical_key,
                state: ButtonState::Pressed,
                text: text.map(Into::into),
                repeat: false,
                window,
            });
        app.update();
    }
    #[test]
    fn searchable_routes_select_directly_and_escape_leaves_the_search_first() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::FocusSearch(ChoiceKind::Route))
        });
        let chosen = app.world().resource::<PlayerLaunchMenu>().routes.len() - 1;
        let name = app.world().resource::<PlayerLaunchMenu>().routes[chosen].to_uppercase();
        type_search(&mut app, Key::Character(name.clone().into()), Some(&name));
        let matches = choices::matching(
            app.world().resource::<PlayerLaunchMenu>(),
            ChoiceKind::Route,
            &name,
        );
        assert!(matches.contains(&chosen));
        click(
            &mut app,
            |cmd| matches!(cmd, UiCommand::SelectChoice(ChoiceKind::Route, i) if *i == chosen),
        );
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().route, chosen);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::NewGame
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::FocusSearch(ChoiceKind::Route))
        });
        escape(&mut app);
        assert!(
            app.world()
                .resource::<PlayerUiState>()
                .choice_focus
                .is_none()
        );
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::NewGame
        );
        escape(&mut app);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::Menu
        );
    }
    #[test]
    fn incomplete_formation_remains_selectable_in_the_filtered_list() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        let chosen = 0;
        let path = app.world().resource::<PlayerLaunchMenu>().consists[chosen].clone();
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            menu.consist_audits.insert(
                path.clone(),
                openrailsrs_train::ConsistAudit {
                    vehicles: 3,
                    powered_vehicles: 1,
                    errors: vec!["Falta un modelo original".into()],
                    ..default()
                },
            );
        }
        app.world_mut()
            .resource_mut::<PlayerUiState>()
            .choice_search[ChoiceKind::Consist.slot()]
        .query = path.file_stem().unwrap().to_string_lossy().into_owned();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Train))
        });
        click(
            &mut app,
            |cmd| matches!(cmd, UiCommand::SelectChoice(ChoiceKind::Consist, i) if *i == chosen),
        );
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().consist, chosen);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::NewGame
        );
        let mut commands = app.world_mut().query::<&UiCommand>();
        assert!(
            !commands
                .iter(app.world())
                .any(|cmd| matches!(cmd, UiCommand::Start))
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::MissingResources))
        });
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::MissingResources
        );
    }
    #[test]
    fn typing_search_handles_accents_and_enter_without_opening_hotkey_panels() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::FocusSearch(ChoiceKind::Route))
        });
        type_search(
            &mut app,
            Key::Character("Chíltern".into()),
            Some("Chíltern"),
        );
        let menu = app.world().resource::<PlayerLaunchMenu>();
        let matched = choices::matching(menu, ChoiceKind::Route, "CHILTERN");
        assert!(!matched.is_empty());
        type_search(&mut app, Key::Backspace, None);
        assert_eq!(
            app.world().resource::<PlayerUiState>().choice_search[0].query,
            "Chílter"
        );
        type_search(&mut app, Key::Character("n".into()), Some("n"));
        type_search(&mut app, Key::Enter, None);
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().route, matched[0]);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::NewGame
        );
        assert!(
            app.world()
                .resource::<PlayerUiState>()
                .choice_focus
                .is_none()
        );
    }
    #[test]
    fn launch_and_save_actions_stay_outside_scrolling_content() {
        let mut app = menu_app();
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            let path = menu.consists[menu.consist].clone();
            menu.consist_audits.insert(
                path,
                openrailsrs_train::ConsistAudit {
                    vehicles: 2,
                    powered_vehicles: 1,
                    ..default()
                },
            );
        }
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        for step in [
            NewGameStep::Route,
            NewGameStep::Train,
            NewGameStep::Environment,
        ] {
            click(
                &mut app,
                |cmd| matches!(cmd, UiCommand::NewGameStep(s) if *s == step),
            );
            let ui = app.world().resource::<PlayerUiState>();
            let root = ui.root.unwrap();
            let mut footers = app
                .world_mut()
                .query_filtered::<Entity, With<launcher::LaunchFooter>>();
            let footer = footers.single(app.world()).unwrap();
            assert_eq!(app.world().get::<ChildOf>(footer).unwrap().parent(), root);
            let mut buttons = app.world_mut().query::<(Entity, &UiCommand)>();
            let mut start = buttons
                .iter(app.world())
                .find(|(_, cmd)| matches!(cmd, UiCommand::Start))
                .map(|(entity, _)| entity)
                .unwrap_or_else(|| {
                    // A pending/failed activity check shows a fixed disabled
                    // launch panel instead of a button. It stays in the same
                    // footer and must not scroll out of view either.
                    let mut names = app.world_mut().query::<(Entity, &Name)>();
                    names
                        .iter(app.world())
                        .find(|(_, name)| name.as_str() == "launch-unavailable")
                        .unwrap()
                        .0
                });
            while start != footer {
                assert!(
                    app.world().get::<PlayerScroll>(start).is_none(),
                    "Jugar must remain visible when the body scrolls"
                );
                start = app.world().get::<ChildOf>(start).unwrap().parent();
            }
        }
        escape(&mut app);
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::Settings))
        });
        let root = app.world().resource::<PlayerUiState>().root.unwrap();
        let mut buttons = app.world_mut().query::<(Entity, &UiCommand)>();
        let save = buttons
            .iter(app.world())
            .find(|(_, cmd)| matches!(cmd, UiCommand::SaveSettings))
            .unwrap()
            .0;
        let row = app.world().get::<ChildOf>(save).unwrap().parent();
        assert_eq!(app.world().get::<ChildOf>(row).unwrap().parent(), root);
    }
    #[test]
    fn incomplete_or_pending_train_cannot_start_from_any_step() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        for incomplete in [false, true] {
            {
                let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
                menu.consist_audits.clear();
                if incomplete {
                    let path = menu.consists[menu.consist].clone();
                    menu.consist_audits.insert(
                        path,
                        openrailsrs_train::ConsistAudit {
                            vehicles: 1,
                            powered_vehicles: 1,
                            errors: vec!["Missing vehicle".into()],
                            ..default()
                        },
                    );
                }
            }
            for step in [
                NewGameStep::Route,
                NewGameStep::Train,
                NewGameStep::Environment,
            ] {
                click(
                    &mut app,
                    |cmd| matches!(cmd, UiCommand::NewGameStep(s) if *s == step),
                );
                let mut commands = app.world_mut().query::<&UiCommand>();
                assert!(
                    !commands
                        .iter(app.world())
                        .any(|cmd| matches!(cmd, UiCommand::Start))
                );
                assert!(app.world().resource::<PlayerLaunchQueue>().0.is_none());
            }
        }
    }
    #[test]
    fn library_selection_uses_the_chosen_route_and_returns_to_the_library() {
        let mut app = menu_app();
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::Content))
        });
        let chosen = app.world().resource::<PlayerLaunchMenu>().routes.len() - 1;
        click(
            &mut app,
            |cmd| matches!(cmd, UiCommand::SelectRoute(i) if *i == chosen),
        );
        assert_eq!(app.world().resource::<PlayerLaunchMenu>().route, chosen);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::NewGame
        );
        escape(&mut app);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::Content
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::LibraryTab(LibraryTab::Official))
        });
        assert_eq!(
            app.world().resource::<PlayerUiState>().library_tab,
            LibraryTab::Official
        );
        escape(&mut app);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::Menu
        );
    }
    #[test]
    fn settings_tabs_preserve_changes_and_return_to_the_paused_game() {
        let mut app = menu_app();
        app.insert_resource(live());
        app.world_mut().resource_mut::<LiveDrive>().paused = false;
        app.world_mut()
            .resource_mut::<PlayerUiState>()
            .in_start_menu = false;
        app.world_mut().resource_mut::<PlayerUiState>().panel = PlayerPanel::None;
        app.world_mut()
            .resource_mut::<NextState<ViewerAppState>>()
            .set(ViewerAppState::Playing);
        app.update();
        escape(&mut app);
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::Settings))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::SettingsTab(SettingsTab::Audio))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Setting(SettingField::Audio, _))
        });
        let audio = app.world().resource::<PlayerSettings>().audio_enabled;
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::SettingsTab(SettingsTab::Controls))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().audio_enabled,
            audio
        );
        escape(&mut app);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::Pause
        );
        assert!(app.world().resource::<LiveDrive>().paused);
        escape(&mut app);
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::None
        );
        assert!(!app.world().resource::<LiveDrive>().paused);
    }
    fn live() -> LiveDrive {
        LiveDrive::from_scenario_path(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/chiltern_local/scenario.toml"),
        )
        .unwrap()
    }
    #[test]
    fn native_steam_panels_offer_manual_fireman_without_unsupported_toggles() {
        use openrailsrs_sim::steam::SteamCommand as S;
        for (scenario, native) in [
            ("physics_lab/scenario_native_steam.toml", true),
            ("traction_operation/scenario_steam.toml", false),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples")
                .join(scenario);
            let live = LiveDrive::from_scenario_path(&path).unwrap();
            assert_eq!(
                live.session
                    .state
                    .boiler_state
                    .as_ref()
                    .unwrap()
                    .native_or161
                    .is_some(),
                native
            );
            let mut app = menu_app();
            app.insert_state(ViewerAppState::Playing)
                .insert_resource(live);
            {
                let mut ui = app.world_mut().resource_mut::<PlayerUiState>();
                ui.panel = PlayerPanel::Traction;
                ui.in_start_menu = false;
                ui.rebuild = true;
            }
            app.update();
            let mut commands = app.world_mut().query::<&UiCommand>();
            let has_auto = commands.iter(app.world()).any(|cmd| {
                matches!(
                    cmd,
                    UiCommand::Steam(S::AutomaticFireman)
                        | UiCommand::SteamVehicle(_, S::AutomaticFireman)
                )
            });
            assert_eq!(has_auto, !native);
            if native {
                assert!(!commands.iter(app.world()).any(|cmd| {
                    matches!(
                        cmd,
                        UiCommand::Steam(S::CompoundStartingValve)
                            | UiCommand::SteamVehicle(_, S::CompoundStartingValve)
                    )
                }));
                assert!(commands.iter(app.world()).any(|cmd| {
                    matches!(
                        cmd,
                        UiCommand::Steam(S::Injector1) | UiCommand::SteamVehicle(_, S::Injector1)
                    )
                }));
                let text = traction_text(
                    &app.world().resource::<LiveDrive>().session,
                    app.world().resource::<PlayerSettings>(),
                );
                assert!(text.contains("Fogonero manual (OR 1.6.1)"));
            }
        }
    }
    #[test]
    fn traction_panel_keeps_pause_and_buttons_control_the_selected_engine() {
        for paused in [false, true] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/traction_operation/scenario_two_diesel.toml");
            let mut l = LiveDrive::from_scenario_path(&path).unwrap();
            l.paused = paused;
            let mut app = App::new();
            app.add_plugins(bevy::state::app::StatesPlugin)
                .insert_state(ViewerAppState::Playing)
                .insert_resource(l)
                .init_resource::<PlayerUiState>()
                .init_resource::<PlayerLaunchMenu>()
                .init_resource::<previews::Previews>()
                .init_resource::<crate::save_history::SaveHistory>()
                .init_resource::<crate::player_study::PlayerStudy>()
                .init_resource::<crate::library_tools::LibraryTools>()
                .init_resource::<crate::issue_report::Reports>()
                .init_resource::<crate::formation_builder::FormationBuilder>()
                .init_resource::<crate::service_builder::ServiceBuilder>()
                .init_resource::<crate::campaign_play::CampaignPlay>()
                .init_resource::<crate::incident_recording::IncidentRecording>()
                .init_resource::<crate::official_content::OfficialContent>()
                .init_resource::<PlayerSettings>()
                .init_resource::<PlayerLaunchQueue>()
                .init_resource::<ActivePlayerContent>()
                .init_resource::<CameraFollowMode>()
                .init_resource::<DriverLookOffset>()
                .init_resource::<crate::floating_origin::FloatingOrigin>()
                .init_resource::<crate::camera::CameraMode>()
                .init_resource::<crate::camera::LiveDriverCab>()
                .init_resource::<crate::camera::PassengerCamState>()
                .init_resource::<crate::cab_cvf_overlay::CabCvfOverlayState>()
                .init_resource::<crate::cab_cvf::CabCvfState>()
                .init_resource::<crate::teleport::TeleportDialog>()
                .init_resource::<ButtonInput<KeyCode>>()
                .init_resource::<ButtonInput<MouseButton>>()
                .add_message::<AppExit>()
                .add_systems(
                    Update,
                    (player_keys, handle_buttons, crate::live::live_driver_input).chain(),
                );
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::KeyB);
            app.update();
            assert_eq!(
                app.world().resource::<PlayerUiState>().panel,
                PlayerPanel::Traction
            );
            assert_eq!(app.world().resource::<LiveDrive>().paused, paused);
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::KeyD);
            app.world_mut()
                .resource_mut::<ButtonInput<MouseButton>>()
                .press(MouseButton::Left);
            app.world_mut().spawn((Pressed, UiCommand::DieselEngine(1)));
            app.update();
            let l = app.world().resource::<LiveDrive>();
            assert!(!l.session.state.diesel.cars[1].command_running);
            assert!(l.session.state.diesel.cars[0].command_running);
            assert_eq!(
                l.session.driver_throttle, 0.,
                "panel input must not drive the train"
            );
            assert_eq!(l.paused, paused);
            let sand_before = l.session.physics.rail_adhesion.as_ref().unwrap().vehicles[0]
                .profile
                .sander
                .capacity_m3;
            app.world_mut().spawn((Pressed, UiCommand::Sander));
            app.update();
            let l = app.world().resource::<LiveDrive>();
            let rail = l.session.state.rail_adhesion.as_ref().unwrap();
            assert!(rail.sander_command);
            assert_eq!(rail.cars[0].sand_m3, sand_before);
            assert_eq!(rail.cars[0].consumed_sand_m3, 0.);
            assert_eq!(l.paused, paused);
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::KeyB);
            app.update();
            assert_eq!(
                app.world().resource::<PlayerUiState>().panel,
                PlayerPanel::None
            );
            assert_eq!(app.world().resource::<LiveDrive>().paused, paused);
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::KeyK);
            app.update();
            assert!(
                !app.world()
                    .resource::<LiveDrive>()
                    .session
                    .state
                    .diesel
                    .cars[0]
                    .command_running
            );
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::Escape);
            app.update();
            assert!(app.world().resource::<LiveDrive>().paused);
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::KeyB);
            app.update();
            assert_eq!(
                app.world().resource::<PlayerUiState>().panel,
                PlayerPanel::Traction
            );
            assert!(
                app.world().resource::<LiveDrive>().paused,
                "opening the fireman from the pause menu must keep the game paused"
            );
        }
    }
    #[test]
    fn track_monitor_contains_real_station_signal_and_changing_distances() {
        let mut l = live();
        let edge_index = l.session.state.edge_index;
        let post_position = l.session.pos_on_edge_m() + 50.0;
        l.session.path_data.edges[edge_index]
            .profile
            .speed_posts
            .push(openrailsrs_track::PositionSpeedLimit {
                position_m: post_position,
                speed_limit_kmh: 96.56064,
            });
        let settings = PlayerSettings::default();
        let events = monitor_events(&l.session, &settings);
        assert!(events.iter().any(|e| e.text.contains("Northolt Park")));
        assert!(events.iter().any(|e| e.text.starts_with('●')));
        assert!(events.iter().any(|e| e.text == "Límite 97 km/h"));
        let imperial = monitor_events(
            &l.session,
            &PlayerSettings {
                mph: true,
                ..default()
            },
        );
        assert!(imperial.iter().any(|e| e.text == "Límite 60 mph"));
        assert!(imperial.iter().all(|e| !e.text.contains("km/h")));
        assert_eq!(
            events.iter().map(|e| e.distance_m).collect::<Vec<_>>(),
            imperial.iter().map(|e| e.distance_m).collect::<Vec<_>>()
        );
        let first = events
            .iter()
            .find(|e| e.text.starts_with('●'))
            .unwrap()
            .distance_m;
        l.session.state.pos_on_edge_m += 5.0;
        let second = monitor_events(&l.session, &settings)
            .into_iter()
            .find(|e| e.text.starts_with('●'))
            .unwrap()
            .distance_m;
        assert!((first - second - 5.0).abs() < 0.01);
    }
    #[test]
    fn playing_schedule_has_no_camera_weather_cycle() {
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .insert_state(ViewerAppState::Playing)
            .add_plugins(PlayerUiPlugin)
            .add_systems(
                OnEnter(ViewerAppState::Playing),
                (
                    crate::scene::spawn_ground_and_lights,
                    crate::camera::spawn_camera,
                )
                    .chain()
                    .run_if(|| false),
            );
        let mut schedule = app
            .world_mut()
            .resource_mut::<bevy::ecs::schedule::Schedules>()
            .remove(OnEnter(ViewerAppState::Playing))
            .unwrap();
        schedule.initialize(app.world_mut()).unwrap();
    }

    #[test]
    fn menu_settings_preview_does_not_require_a_loaded_route() {
        let mut app = App::new();
        let settings = PlayerSettings {
            ui_scale: 1.2,
            ..default()
        };
        app.insert_resource(settings)
            .init_resource::<ActivePlayerContent>()
            .init_resource::<crate::sky::FogState>()
            .init_resource::<UiScale>()
            .add_systems(Update, apply_settings);
        app.update();
        assert_eq!(app.world().resource::<UiScale>().0, 1.2);
    }

    #[test]
    fn choosing_manual_weather_preserves_real_time_in_menu_and_game() {
        use crate::environment::{EnvironmentSelection, EnvironmentSource};
        for playing in [false, true] {
            let mut app = App::new();
            app.init_resource::<PlayerUiState>()
                .init_resource::<PlayerLaunchMenu>()
                .init_resource::<previews::Previews>()
                .init_resource::<crate::save_history::SaveHistory>()
                .init_resource::<crate::player_study::PlayerStudy>()
                .init_resource::<crate::library_tools::LibraryTools>()
                .init_resource::<crate::issue_report::Reports>()
                .init_resource::<crate::formation_builder::FormationBuilder>()
                .init_resource::<crate::service_builder::ServiceBuilder>()
                .init_resource::<crate::campaign_play::CampaignPlay>()
                .init_resource::<crate::incident_recording::IncidentRecording>()
                .init_resource::<crate::official_content::OfficialContent>()
                .init_resource::<PlayerSettings>()
                .init_resource::<PlayerLaunchQueue>()
                .init_resource::<ActivePlayerContent>()
                .init_resource::<CameraFollowMode>()
                .init_resource::<DriverLookOffset>()
                .init_resource::<crate::floating_origin::FloatingOrigin>()
                .init_resource::<crate::camera::CameraMode>()
                .init_resource::<crate::camera::LiveDriverCab>()
                .init_resource::<crate::camera::PassengerCamState>()
                .init_resource::<crate::cab_cvf_overlay::CabCvfOverlayState>()
                .init_resource::<crate::cab_cvf::CabCvfState>()
                .init_resource::<ButtonInput<MouseButton>>()
                .add_message::<AppExit>()
                .add_systems(Update, handle_buttons);
            let selection = EnvironmentSelection {
                time: EnvironmentSource::LocalNow,
                weather: EnvironmentSource::LocalNow,
                manual_weather: PlayerWeather::Snow,
            };
            {
                let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
                menu.environment = selection;
                menu.weather = PlayerWeather::Snow;
            }
            if playing {
                app.insert_resource(live());
                app.world_mut()
                    .resource_mut::<ActivePlayerContent>()
                    .environment = selection;
            }
            // Before launch, active content still has its default time source.
            // The actual settings button must use the selection in the menu.
            app.world_mut()
                .resource_mut::<ButtonInput<MouseButton>>()
                .press(MouseButton::Left);
            app.world_mut().spawn((
                Pressed,
                UiCommand::Setting(SettingField::ManualWeather, 0.0),
            ));
            app.update();
            let chosen = app.world().resource::<ActivePlayerContent>().environment;
            assert_eq!(chosen.time, EnvironmentSource::LocalNow);
            assert_eq!(chosen.weather, EnvironmentSource::Manual);
            assert_eq!(chosen.manual_weather, PlayerWeather::Overcast);
            assert_eq!(
                app.world().resource::<PlayerLaunchMenu>().environment,
                chosen
            );
            assert_eq!(app.world().resource::<PlayerSettings>().environment, chosen);
        }
    }

    #[test]
    fn launch_intensity_controls_follow_rain_and_snow_without_stale_profiles() {
        let mut app = menu_app();
        {
            let mut menu = app.world_mut().resource_mut::<PlayerLaunchMenu>();
            menu.weather = PlayerWeather::Rain;
            menu.environment.manual_weather = PlayerWeather::Rain;
        }
        app.world_mut()
            .resource_mut::<PlayerSettings>()
            .weather_profile = WeatherProfile::Downpour;
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Environment))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::WeatherIntensity, -1))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_profile,
            WeatherProfile::SteadyRain
        );
        // Rain -> Fog -> Snow. Choosing a new climate clears the old rain profile.
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::Weather, 1))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::Weather, 1))
        });
        assert_eq!(
            app.world().resource::<PlayerLaunchMenu>().weather,
            PlayerWeather::Snow
        );
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_profile,
            WeatherProfile::Automatic
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::WeatherIntensity, -1))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_profile,
            WeatherProfile::SteadySnow
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::WeatherIntensity, -1))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_profile,
            WeatherProfile::LightSnow
        );
        assert_eq!(
            app.world().resource::<PlayerLaunchMenu>().weather,
            PlayerWeather::Snow
        );
    }

    #[test]
    fn random_mode_pace_and_seed_are_selectable_in_launch_and_f10() {
        let mut app = menu_app();
        app.world_mut()
            .resource_mut::<PlayerLaunchMenu>()
            .environment
            .time = crate::environment::EnvironmentSource::LocalNow;
        app.update();
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::NewGame))
        });
        click(&mut app, |cmd| matches!(cmd, UiCommand::SelectCountry(0)));
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::NewGameStep(NewGameStep::Environment))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::WeatherSource, 1))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_profile,
            WeatherProfile::RandomJourney
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::WeatherPace, 1))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_pace,
            crate::weather_journey::WeatherPace::Fast
        );
        click(&mut app, |cmd| matches!(cmd, UiCommand::NewGameAdvanced));
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Cycle(MenuField::WeatherSeed, 1))
        });
        assert_eq!(app.world().resource::<PlayerSettings>().weather_seed, 2);
        assert_eq!(
            app.world().resource::<PlayerLaunchMenu>().environment.time,
            crate::environment::EnvironmentSource::LocalNow
        );
        escape(&mut app);
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Open(PlayerPanel::Settings))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::SettingsTab(SettingsTab::Environment))
        });
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Setting(SettingField::WeatherPace, _))
        });
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_pace,
            crate::weather_journey::WeatherPace::Slow
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Setting(SettingField::WeatherSeed, _))
        });
        assert_eq!(app.world().resource::<PlayerSettings>().weather_seed, 3);
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Setting(SettingField::WeatherSource, _))
        });
        assert_eq!(
            app.world()
                .resource::<ActivePlayerContent>()
                .environment
                .weather,
            crate::environment::EnvironmentSource::LocalNow
        );
        assert_eq!(
            app.world().resource::<PlayerSettings>().weather_profile,
            WeatherProfile::Automatic
        );
        click(&mut app, |cmd| {
            matches!(cmd, UiCommand::Setting(SettingField::WeatherSource, _))
        });
        assert_eq!(
            app.world()
                .resource::<ActivePlayerContent>()
                .environment
                .weather,
            crate::environment::EnvironmentSource::Manual
        );
        assert_eq!(
            app.world()
                .resource::<ActivePlayerContent>()
                .environment
                .time,
            crate::environment::EnvironmentSource::LocalNow
        );
    }

    #[test]
    fn debug_hud_clears_wrapped_toolbar_and_returns_to_bottom_without_it() {
        let mut app = App::new();
        app.add_systems(Update, align_diagnostics_above_toolbar);
        let hud = app
            .world_mut()
            .spawn((crate::hud::HudRoot, Node::default()))
            .id();
        let bar = app
            .world_mut()
            .spawn((
                PlayerToolbar,
                ComputedNode {
                    size: Vec2::new(800.0, 140.0),
                    inverse_scale_factor: 0.5,
                    ..default()
                },
            ))
            .id();
        app.update();
        assert_eq!(app.world().get::<Node>(hud).unwrap().bottom, Val::Px(84.0));
        app.world_mut().get_mut::<ComputedNode>(bar).unwrap().size.y = 64.0;
        app.update();
        assert_eq!(app.world().get::<Node>(hud).unwrap().bottom, Val::Px(46.0));
        app.world_mut().despawn(bar);
        app.update();
        assert_eq!(app.world().get::<Node>(hud).unwrap().bottom, Val::Px(0.0));
    }

    #[test]
    fn toolbar_and_u_change_display_units_without_pausing_or_changing_physics() {
        let mut l = live();
        l.paused = false;
        l.session.state.velocity_mps = 10.0;
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .insert_state(ViewerAppState::Playing)
            .insert_resource(l)
            .init_resource::<PlayerUiState>()
            .init_resource::<PlayerLaunchMenu>()
            .init_resource::<previews::Previews>()
            .init_resource::<crate::save_history::SaveHistory>()
            .init_resource::<crate::player_study::PlayerStudy>()
            .init_resource::<crate::library_tools::LibraryTools>()
            .init_resource::<crate::issue_report::Reports>()
            .init_resource::<crate::formation_builder::FormationBuilder>()
            .init_resource::<crate::service_builder::ServiceBuilder>()
            .init_resource::<crate::campaign_play::CampaignPlay>()
            .init_resource::<crate::incident_recording::IncidentRecording>()
            .init_resource::<crate::official_content::OfficialContent>()
            .init_resource::<PlayerSettings>()
            .init_resource::<PlayerLaunchQueue>()
            .init_resource::<ActivePlayerContent>()
            .init_resource::<CameraFollowMode>()
            .init_resource::<DriverLookOffset>()
            .init_resource::<crate::floating_origin::FloatingOrigin>()
            .init_resource::<crate::camera::CameraMode>()
            .init_resource::<crate::camera::LiveDriverCab>()
            .init_resource::<crate::camera::PassengerCamState>()
            .init_resource::<crate::cab_cvf_overlay::CabCvfOverlayState>()
            .init_resource::<crate::cab_cvf::CabCvfState>()
            .init_resource::<crate::teleport::TeleportDialog>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .add_message::<AppExit>()
            .add_systems(Startup, spawn_toolbar)
            .add_systems(Update, (player_keys, handle_buttons).chain());
        let camera = app.world_mut().spawn_empty().id();
        app.world_mut().resource_mut::<PlayerUiState>().camera = Some(camera);
        app.update();
        let mut buttons = app.world_mut().query::<(Entity, &UiCommand)>();
        let button = buttons
            .iter(app.world())
            .find(|(_, command)| matches!(command, UiCommand::Setting(SettingField::Units, _)))
            .map(|(entity, _)| entity)
            .expect("the toolbar must offer the speed-units button");

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyU);
        app.update();
        let settings = app.world().resource::<PlayerSettings>();
        assert!(settings.mph);
        let l = app.world().resource::<LiveDrive>();
        assert!(!l.paused);
        assert_eq!(l.session.velocity_mps(), 10.0);
        let text = advanced_text(l, &ActivePlayerContent::default(), 0, settings);
        assert!(text.contains("Velocidad 22.37 mph"), "{text}");
        assert!(!text.contains("km/h"));
        let brief = notebook_text(l, &ActivePlayerContent::default(), 0, settings);
        assert!(brief.contains("0.22 mph"), "{brief}");
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::None
        );

        // Holding U must not repeatedly toggle. A mouse click uses the real
        // toolbar command, independently of the keyboard shortcut.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
        app.update();
        assert!(app.world().resource::<PlayerSettings>().mph);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.world_mut().entity_mut(button).insert(Pressed);
        app.update();
        let settings = app.world().resource::<PlayerSettings>();
        assert!(!settings.mph);
        let l = app.world().resource::<LiveDrive>();
        assert!(!l.paused);
        assert_eq!(l.session.velocity_mps(), 10.0);
        let text = advanced_text(l, &ActivePlayerContent::default(), 0, settings);
        assert!(text.contains("Velocidad 36.00 km/h"), "{text}");
        assert_eq!(
            app.world().resource::<PlayerUiState>().panel,
            PlayerPanel::None
        );
    }

    #[test]
    fn first_trip_help_follows_custom_keys_and_includes_the_current_cab() {
        let mut settings = PlayerSettings::default();
        settings.rebind(PlayerAction::Doors, KeyCode::KeyY).unwrap();
        let help = help_text(&settings, Some(&live()));
        assert!(help.starts_with("EN TU CABINA"));
        assert!(help.contains("Y abre o cierra las puertas"));
        assert!(!help.contains("Q abre o cierra las puertas"));
        assert!(help_text(&settings, None).starts_with("PRIMER VIAJE"));
    }

    #[test]
    fn notebook_and_every_hud_page_report_current_service() {
        let l = live();
        let content = ActivePlayerContent::default();
        assert!(
            notebook_text(&l, &content, 1, &PlayerSettings::default()).contains("South Ruislip")
        );
        assert!(
            notebook_text(&l, &content, 1, &PlayerSettings::default()).contains("West Ruislip")
        );
        assert!(
            notebook_text(&l, &content, 2, &PlayerSettings::default())
                .contains("Paradas cumplidas: 0/3")
        );
        for (page, name) in ADVANCED_PAGES.iter().enumerate() {
            let text = advanced_text(&l, &content, page, &PlayerSettings::default());
            assert!(text.starts_with(name));
            assert!(text.lines().count() > 2);
        }
    }
}
