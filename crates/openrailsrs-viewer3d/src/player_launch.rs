//! Route/service catalog and validated launch requests for the Bevy start menu.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use openrailsrs_scenarios::{ScenarioFile, load_scenario};
use serde::{Deserialize, Serialize};

use crate::player_settings::{atomic_write, player_data_dir};

#[path = "playable_catalogue.rs"]
mod playable_catalogue;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerWeather {
    #[default]
    Clear,
    Rain,
    Fog,
    Snow,
    Overcast,
    Storm,
}
impl PlayerWeather {
    pub const ALL: [Self; 6] = [
        Self::Clear,
        Self::Rain,
        Self::Fog,
        Self::Snow,
        Self::Overcast,
        Self::Storm,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Despejado",
            Self::Rain => "Lluvia",
            Self::Fog => "Niebla",
            Self::Snow => "Nieve",
            Self::Overcast => "Nublado",
            Self::Storm => "Tormenta",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServiceChoice {
    pub name: String,
    pub source: PathBuf,
    pub route_dir: PathBuf,
    pub scenery_root: Option<PathBuf>,
    pub native_activity: bool,
    pub native_timetable: Option<String>,
    pub edition: Option<String>,
    pub content: crate::service_content::ServiceContent,
}

impl ServiceChoice {
    fn inspect_content(&mut self) {
        self.content = crate::service_content::ServiceContent::inspect(
            &self.source,
            &self.route_dir,
            self.scenery_root.as_deref(),
            self.native_activity,
        );
    }
}

/// Small menu metadata, read with the service choices, without importing scenery.
#[derive(Debug, Default)]
pub struct ServicePreview {
    pub author_consist: Option<PathBuf>,
    pub electric_pickups: Vec<openrailsrs_core::electrification::ElectricPickupOverride>,
    pub description: String,
    pub stops: Vec<String>,
    pub scheduled_minutes: Option<f64>,
}

// The menu owns its reply queue; cloning a live receiver would lose reports.
#[derive(Resource, Debug)]
pub struct PlayerLaunchMenu {
    pub routes: Vec<String>,
    pub services: Vec<ServiceChoice>,
    pub route: usize,
    pub service: usize,
    pub consists: Vec<PathBuf>,
    pub consist: usize,
    pub paths: Vec<PathBuf>,
    pub path: usize,
    pub start_time_s: f64,
    pub season: usize,
    pub weather: PlayerWeather,
    pub environment: crate::environment::EnvironmentSelection,
    pub status: String,
    pub preview: ServicePreview,
    pub consist_audits: HashMap<PathBuf, openrailsrs_train::ConsistAudit>,
    project_root: PathBuf,
    auditor: openrailsrs_train::ConsistAuditor,
    audits: crate::launch_audits::LaunchAudits,
    launch_validation: crate::launch_preflight::LaunchPreflight,
    pending_reaudit: Option<PathBuf>,
    stock_sources: Vec<(PathBuf, String)>,
    original_roots: Vec<(PathBuf, String)>,
    consist_directories: HashMap<PathBuf, Vec<PathBuf>>,
    catalogue: playable_catalogue::PlayableCatalogue,
}

impl Default for PlayerLaunchMenu {
    fn default() -> Self {
        Self::discover(Path::new("."), None)
    }
}

impl PlayerLaunchMenu {
    pub fn discover(project: &Path, scenery_root: Option<PathBuf>) -> Self {
        let mut services = vec![];
        // An external Argentine route must never replace Chiltern's scenery.
        let native = scenery_root
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("chiltern"))
            })
            .or_else(default_chiltern_root);
        services.extend(discover_example_services(project, native.as_deref()));
        for source in files_with_extension(&player_data_dir().join("custom-services"), "toml") {
            if let Some(choice) = custom_service_choice(&source) {
                services.push(choice);
            }
        }
        // Native activities use the existing importer and the pinned route graph.
        if let Some(root) = native.as_ref()
            && let Some(route_dir) = services
                .iter()
                .find(|s| s.scenery_root.as_ref() == Some(root))
                .map(|s| dispatch_network_dir(&s.route_dir))
        {
            services.extend(native_timetable_choices(root, &route_dir, None));
            for source in files_with_extension(&root.join("ACTIVITIES"), "act") {
                let name = source
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                services.push(ServiceChoice {
                    name: format!("Actividad · {name}"),
                    source,
                    route_dir: route_dir.clone(),
                    scenery_root: Some(root.clone()),
                    native_activity: true,
                    native_timetable: None,
                    edition: None,
                    content: Default::default(),
                });
            }
        }
        for route in crate::official_content::prepared_routes() {
            services.extend(native_timetable_choices(
                &route.native,
                &route.imported,
                route.edition.clone(),
            ));
            for source in route.activities {
                services.push(ServiceChoice {
                    name: format!(
                        "Actividad oficial · {}",
                        source.file_stem().unwrap_or_default().to_string_lossy()
                    ),
                    source,
                    route_dir: route.imported.clone(),
                    scenery_root: Some(route.native.clone()),
                    native_activity: true,
                    native_timetable: None,
                    edition: route.edition.clone(),
                    content: Default::default(),
                });
            }
        }
        for service in &mut services {
            service.inspect_content();
        }
        let routes = services
            .iter()
            .map(route_label)
            .fold(Vec::new(), |mut v, s| {
                if !v.contains(&s) {
                    v.push(s);
                }
                v
            });
        let mut stock_sources = crate::official_content::installed_stock_sources();
        // Examples also keep their formations when the player chooses another
        // map. Discover their folders once, rather than reparsing TOML on clicks.
        for service in &services {
            if !service.native_activity
                && let Ok(scenario) = load_scenario(&service.source)
                && let Some(directory) = absolute(
                    &service
                        .source
                        .parent()
                        .unwrap()
                        .join(&scenario.train.consist),
                )
                .parent()
                .map(Path::to_path_buf)
                && !stock_sources.iter().any(|(path, _)| path == &directory)
            {
                stock_sources.push((directory, format!("Ejemplo · {}", route_label(service))));
            }
        }
        let mut menu = Self {
            routes,
            services,
            route: 0,
            service: 0,
            consists: vec![],
            consist: 0,
            paths: vec![],
            path: 0,
            start_time_s: 35700.0,
            season: 1,
            weather: PlayerWeather::Clear,
            environment: default(),
            status: String::new(),
            preview: ServicePreview::default(),
            consist_audits: HashMap::new(),
            project_root: absolute(project),
            audits: crate::launch_audits::LaunchAudits::new(),
            launch_validation: crate::launch_preflight::LaunchPreflight::new(),
            pending_reaudit: None,
            stock_sources,
            original_roots: crate::official_content::installed_content_roots(),
            consist_directories: HashMap::new(),
            catalogue: Default::default(),
            auditor: openrailsrs_train::ConsistAuditor::new(
                native
                    .as_deref()
                    .and_then(Path::parent)
                    .and_then(Path::parent)
                    .map(|p| vec![p.join("TRAINS/TRAINSET")])
                    .unwrap_or_default(),
            ),
        };
        menu.refresh_choices();
        menu.refresh_playable_catalogue();
        menu
    }
    pub fn project_path(&self) -> &Path {
        &self.project_root
    }
    pub fn current(&self) -> Option<&ServiceChoice> {
        self.services.get(self.service)
    }
    /// Installation may finish while the player is on another start screen.
    /// Refresh available content without replacing the trip they were choosing.
    pub fn refresh_installed_content(&mut self) {
        let source = self.current().map(|s| s.source.clone());
        let consist = self.consists.get(self.consist).cloned();
        let path = self
            .path
            .checked_sub(1)
            .and_then(|i| self.paths.get(i))
            .cloned();
        let native = self
            .services
            .iter()
            .filter_map(|s| s.scenery_root.as_ref())
            .find(|p| {
                p.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("chiltern"))
            })
            .cloned();
        let mut refreshed = Self::discover(&self.project_root, native);
        if let Some(index) = refreshed
            .services
            .iter()
            .position(|s| Some(&s.source) == source.as_ref())
        {
            refreshed.service = index;
            let route = route_label(&refreshed.services[index]);
            refreshed.route = refreshed
                .routes
                .iter()
                .position(|r| r == &route)
                .unwrap_or(0);
            refreshed.refresh_choices();
            if let Some(index) = refreshed
                .consists
                .iter()
                .position(|p| Some(p) == consist.as_ref())
            {
                refreshed.cycle_consist(index as i32);
            }
            refreshed.path = refreshed
                .paths
                .iter()
                .position(|p| Some(p) == path.as_ref())
                .map_or(0, |i| i + 1);
            refreshed.start_time_s = self.start_time_s;
            refreshed.season = self.season;
        }
        refreshed.environment = self.environment;
        refreshed.weather = self.weather;
        *self = refreshed;
    }
    pub fn service_indices(&self) -> Vec<usize> {
        self.services
            .iter()
            .enumerate()
            .filter(|(index, s)| {
                self.service_playable(*index)
                    && self
                        .routes
                        .get(self.route)
                        .is_some_and(|r| r == &route_label(s))
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub fn service_playable(&self, index: usize) -> bool {
        self.catalogue.ready(index).is_some()
    }
    pub fn route_playable(&self, index: usize) -> bool {
        self.routes.get(index).is_some_and(|label| {
            self.services
                .iter()
                .enumerate()
                .any(|(i, service)| self.service_playable(i) && &route_label(service) == label)
        })
    }
    pub(crate) fn catalogue_progress(&self) -> (usize, usize, usize) {
        (
            self.catalogue
                .results
                .values()
                .filter(|result| result.is_ok())
                .count(),
            self.catalogue.results.len(),
            self.services.len(),
        )
    }

    /// Don't silently substitute stock or scenery when launching from home.
    pub(crate) fn quick_trip(&self) -> bool {
        self.service_playable(self.service)
            && self.default_trip_quality(self.service) == (false, false)
            && self.consists.get(self.consist).is_some_and(|train| {
                self.catalogue
                    .ready(self.service)
                    .is_some_and(|audit| audit.path == *train)
            })
            && self.launch_validation_reason().is_none()
            && !self.selected_audit_pending()
    }

    pub fn catalogue_pending(&self) -> bool {
        self.catalogue.pending()
    }
    pub fn catalogue_status(&self) -> String {
        self.catalogue.status()
    }
    pub fn catalogue_revision(&self) -> u64 {
        self.catalogue.revision
    }
    pub(crate) fn catalogue_report(&self) -> serde_json::Value {
        serde_json::json!({
            "pending": self.catalogue_pending(),
            "services_checked": self.catalogue.results.len(),
            "services_total": self.services.len(),
            "visible_routes": self.routes.iter().enumerate()
                .filter(|(i, _)| self.route_playable(*i)).map(|(_, name)| name).collect::<Vec<_>>(),
            "playable_services": self.services.iter().enumerate().filter_map(|(i, service)| {
                self.catalogue.ready(i).map(|audit| serde_json::json!({
                    "name": service.name, "source": service.source, "train": audit.path,
                }))
            }).collect::<Vec<_>>(),
            "selected_service": self.current().map(|s| &s.source),
            "selected_train": self.consists.get(self.consist),
        })
    }
    fn refresh_playable_catalogue(&mut self) {
        for service in &mut self.services {
            service.inspect_content();
        }
        self.routes =
            self.services
                .iter()
                .map(route_label)
                .fold(Vec::new(), |mut routes, label| {
                    if !routes.contains(&label) {
                        routes.push(label);
                    }
                    routes
                });
        self.route = self
            .current()
            .and_then(|service| {
                self.routes
                    .iter()
                    .position(|label| label == &route_label(service))
            })
            .unwrap_or(0);
        self.catalogue = playable_catalogue::PlayableCatalogue::start(
            self.services.clone(),
            self.consists.clone(),
            player_data_dir(),
        );
    }
    fn poll_playable_catalogue(&mut self) -> bool {
        let was_playable = self.service_playable(self.service);
        if !self.catalogue.poll() {
            return false;
        }
        if self
            .catalogue
            .results
            .get(&self.service)
            .is_some_and(Result::is_err)
            && let Some(index) = (0..self.services.len())
                .filter(|&i| self.service_playable(i))
                // Let the first offered trip include a model and landscape.
                // Generic physics exercises remain available by explicit choice.
                .filter(|&i| {
                    !self.catalogue.pending() || self.default_trip_quality(i) == (false, false)
                })
                .min_by_key(|&i| self.default_trip_quality(i))
        {
            self.service = index;
            let label = route_label(&self.services[index]);
            self.route = self.routes.iter().position(|r| r == &label).unwrap_or(0);
            self.refresh_choices();
        } else if !was_playable && self.service_playable(self.service) {
            let time = self.start_time_s;
            let season = self.season;
            self.refresh_choices();
            self.start_time_s = time;
            self.season = season;
        }
        true
    }
    fn default_trip_quality(&self, index: usize) -> (bool, bool) {
        let model = self.catalogue.ready(index).is_some_and(|audit| {
            audit.resource_sizes.iter().any(|resource| {
                resource
                    .path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("s"))
            })
        });
        let landscape = self
            .services
            .get(index)
            .is_some_and(|s| s.content.world && s.content.terrain);
        (!model, !landscape)
    }
    pub fn cycle_route(&mut self, delta: i32) {
        self.route = cycle(self.route, self.routes.len(), delta);
        self.service = self.service_indices().first().copied().unwrap_or(0);
        self.refresh_choices();
    }
    pub fn cycle_service(&mut self, delta: i32) {
        let indices = self.service_indices();
        let i = indices.iter().position(|i| *i == self.service).unwrap_or(0);
        self.service = indices
            .get(cycle(i, indices.len(), delta))
            .copied()
            .unwrap_or(0);
        self.refresh_choices();
    }
    pub fn cycle_consist(&mut self, delta: i32) {
        self.consist = cycle(self.consist, self.consists.len(), delta);
        self.pending_reaudit = None;
        let mut paths = self.consists.clone();
        if self.consist < paths.len() {
            paths.swap(0, self.consist);
        }
        self.audits
            .request(self.auditor.trainset_roots.clone(), &paths, false);
        self.restore_cached_audits();
        self.update_audit_status();
    }
    pub fn select_custom_consist(&mut self, path: PathBuf) {
        if let Some(parent) = path.parent() {
            self.consist_directories.remove(parent);
        }
        self.refresh_choices();
        if !self.consists.contains(&path) {
            self.consists.push(path.clone());
        }
        if let Some(index) = self.consists.iter().position(|p| p == &path) {
            self.cycle_consist(index as i32 - self.consist as i32);
        }
        self.refresh_playable_catalogue();
    }
    pub fn original_installations(&self) -> Vec<(PathBuf, String)> {
        let mut result = self.original_roots.clone();
        for root in openrailsrs_formats::resource_links::configured() {
            if !result.iter().any(|(path, _)| path == &root) {
                let name = root.file_name().unwrap_or_default().to_string_lossy();
                result.push((root.clone(), format!("Instalación original · {name}")));
            }
        }
        for (directory, label) in &self.stock_sources {
            if directory.parent().is_some_and(|p| {
                p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("TRAINS"))
            }) && let Some(root) = directory
                .parent()
                .and_then(Path::parent)
                .and_then(|p| p.canonicalize().ok())
                && !result.iter().any(|(p, _)| p == &root)
            {
                result.push((root, label.clone()));
            }
        }
        for service in &self.services {
            if let Some(root) = service
                .scenery_root
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .and_then(|p| p.canonicalize().ok())
                && root.join("TRAINS/TRAINSET").is_dir()
                && !result.iter().any(|(p, _)| p == &root)
            {
                result.push((
                    root,
                    service
                        .edition
                        .clone()
                        .unwrap_or_else(|| "Instalación original".into()),
                ));
            }
        }
        result
    }
    pub fn refresh_choices(&mut self) {
        self.refresh_choices_with_library(&player_data_dir().join("rolling-stock/TRAINS/CONSISTS"));
    }
    /// Re-read manually completed resources without blocking or changing the choices.
    pub fn reaudit_selected(&mut self) -> Result<String, String> {
        self.launch_validation.invalidate();
        self.refresh_playable_catalogue();
        let path = self
            .consists
            .get(self.consist)
            .cloned()
            .ok_or("No hay una formación seleccionada")?;

        if self.audits.error().is_some() {
            self.audits = crate::launch_audits::LaunchAudits::new();
        }
        self.consist_audits.remove(&path);
        self.pending_reaudit = Some(path.clone());
        self.audits
            .request(self.auditor.trainset_roots.clone(), &[path], true);
        if let Some(error) = self.audits.error() {
            return Err(error.into());
        }
        let message = "Revisando los archivos de la formación…".to_string();
        self.status = message.clone();
        Ok(message)
    }
    pub fn selected_audit_pending(&self) -> bool {
        self.consists
            .get(self.consist)
            .is_some_and(|p| !self.consist_audits.contains_key(p))
    }
    pub(crate) fn cancel_unused_audits(&mut self) {
        self.audits.cancel();
        self.launch_validation.invalidate();
        self.pending_reaudit = None;
    }
    pub fn audit_error(&self) -> Option<&str> {
        self.audits.error()
    }
    pub fn reaudit_pending(&self) -> bool {
        self.pending_reaudit.is_some()
    }
    pub fn poll_consist_audits(&mut self) -> bool {
        let catalogue_changed = self.poll_playable_catalogue();
        let audits_changed = self.audits.poll();
        if audits_changed {
            self.restore_cached_audits();
        }
        if audits_changed && self.audits.error().is_some() {
            self.pending_reaudit = None;
            self.update_audit_status();
        } else if audits_changed
            && let Some(path) = &self.pending_reaudit
            && let Some(audit) = self.consist_audits.get(path)
        {
            self.status = format!("Auditoría actualizada: {}", audit.label());
            self.pending_reaudit = None;
        } else if audits_changed {
            self.update_audit_status();
        }
        let mut changed = catalogue_changed | audits_changed | self.launch_validation.poll();
        if !self.selected_audit_pending() && self.audit_error().is_none() {
            let key = self.selection_key();
            if self.launch_validation.needs_request(&key)
                && let Ok(selection) = self.launch_selection()
            {
                self.launch_validation
                    .request(key, selection, player_data_dir());
                changed = true;
            }
        }
        changed
    }

    fn selection_key(&self) -> SelectionKey {
        SelectionKey {
            service: self.service,
            consist: self.consists.get(self.consist).cloned(),
            path: self.path,
            start_time: self.start_time_s.to_bits(),
            season: self.season,
        }
    }

    pub fn launch_validation_reason(&self) -> Option<&str> {
        self.launch_validation.reason(&self.selection_key())
    }
    fn restore_cached_audits(&mut self) {
        for path in &self.consists {
            if let Some(audit) = self.audits.cached(&self.auditor.trainset_roots, path) {
                self.consist_audits.insert(path.clone(), audit.clone());
            }
        }
    }
    fn update_audit_status(&mut self) {
        self.status = if let Some(error) = self.audits.error() {
            error.into()
        } else if self.selected_audit_pending() {
            "Revisando los archivos de la formación… Podés seguir eligiendo ruta y servicio".into()
        } else {
            "Elegí el servicio y pulsá Iniciar partida".into()
        };
    }
    fn refresh_choices_with_library(&mut self, library: &Path) {
        self.launch_validation.invalidate();
        self.audits.cancel();
        self.pending_reaudit = None;
        self.consists.clear();
        self.paths.clear();
        self.consist = 0;
        self.path = 0;
        self.preview = ServicePreview::default();
        let Some(choice) = self.current().cloned() else {
            self.status = "No hay servicios instalados".into();
            return;
        };
        // Resolve rolling stock in the selected content pack, including routes
        // that reuse a folder name from another pack.
        self.auditor = openrailsrs_train::ConsistAuditor::new(trainset_roots(&choice));
        self.consist_audits.clear();
        // Original author packages may supply rolling stock independently of a
        // route. Keep their native TRAINS layout in the user's writable library.
        let setup = service_setup(&choice, &player_data_dir());
        self.preview = setup.preview;
        self.consists = setup.consists;
        self.start_time_s = setup.start_time_s;
        self.season = setup.season;
        if let Some(root) = &choice.scenery_root {
            if let Some(content) = root.parent().and_then(Path::parent) {
                for con in files_with_extension(&content.join("TRAINS/CONSISTS"), "con") {
                    if !self.consists.contains(&con) {
                        self.consists.push(con);
                    }
                }
            }
            self.paths = files_with_extension(&root.join("PATHS"), "pat");
        }
        // A content pack owns its stock files, not the maps they can drive on.
        // List formations from every installed route; absolute CON paths keep
        // editions with matching filenames separate and preserve provenance.
        let mut content_roots = std::collections::HashSet::new();
        let mut directories = vec![];
        for service in &self.services {
            if let Some(content) = service
                .scenery_root
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::parent)
                && content_roots.insert(absolute(content))
            {
                directories.push(content.join("TRAINS/CONSISTS"));
            }
        }
        directories.extend(self.stock_sources.iter().map(|(dir, _)| dir.clone()));
        directories.push(crate::player_settings::player_data_dir().join("custom-consists"));
        let mut seen: std::collections::HashSet<_> = self.consists.iter().cloned().collect();
        for directory in directories {
            let cached = self
                .consist_directories
                .entry(directory.clone())
                .or_insert_with(|| files_with_extension(&directory, "con"));
            self.consists.extend(
                cached
                    .iter()
                    .filter(|path| seen.insert((*path).clone()))
                    .cloned(),
            );
        }
        for con in files_with_extension(library, "con") {
            if !self.consists.contains(&con) {
                self.consists.push(con);
            }
        }
        // A service enters the picker only after this train passes full launch
        // validation. Start its list on that train rather than a missing author CON.
        if let Some(audit) = self.catalogue.ready(self.service)
            && let Some(index) = self.consists.iter().position(|p| p == &audit.path)
        {
            self.consist = index;
            self.consist_audits
                .insert(audit.path.clone(), audit.clone());
            self.audits
                .remember(self.auditor.trainset_roots.clone(), audit.clone());
        }
        // Parsing every shared vehicle, shape and cab used to freeze this frame.
        // Audit the selected formation first; reuse completed reports on return.
        let mut prioritized = self.consists.clone();
        if self.consist < prioritized.len() {
            prioritized.swap(0, self.consist);
        }
        self.audits
            .request(self.auditor.trainset_roots.clone(), &prioritized, false);
        self.restore_cached_audits();
        self.update_audit_status();
    }
    pub fn consist_label(&self) -> String {
        self.consists
            .get(self.consist)
            .map(|p| {
                p.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| "Formación de la actividad".into())
    }
    pub fn path_label(&self) -> String {
        // Paths belong to the selected map; the stock library is independent.
        if self.path == 0 {
            "Recorrido del servicio".into()
        } else {
            self.paths
                .get(self.path - 1)
                .map(|p| {
                    p.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                })
                .unwrap_or_default()
        }
    }
    pub fn consist_origin_label(&self, index: usize) -> String {
        let Some(path) = self.consists.get(index) else {
            return String::new();
        };
        if let Some((_, label)) = self
            .stock_sources
            .iter()
            .find(|(directory, _)| path.parent() == Some(directory.as_path()))
        {
            return label.clone();
        }
        if let Some(root) = path.parent().and_then(Path::parent).and_then(Path::parent) {
            if let Some(service) = self.services.iter().find(|s| {
                s.scenery_root
                    .as_deref()
                    .and_then(Path::parent)
                    .and_then(Path::parent)
                    == Some(root)
            }) {
                return route_label(service);
            }
            return root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        "Biblioteca de trenes".into()
    }
    pub fn route_scenery_root(&self, index: usize) -> Option<&Path> {
        let label = self.routes.get(index)?;
        self.services
            .iter()
            .find(|s| &route_label(s) == label)?
            .scenery_root
            .as_deref()
    }
    pub fn consist_status(&self) -> String {
        self.consists
            .get(self.consist)
            .and_then(|p| self.consist_audits.get(p))
            .map(|r| format!("{}\n{}", r.label(), r.compatibility_summary()))
            .unwrap_or_else(|| {
                if self.selected_audit_pending() {
                    "Revisando archivos de la formación…".into()
                } else {
                    "Se valida al importar la actividad".into()
                }
            })
    }
    pub fn prepare(&self) -> Result<QueuedPlayerLaunch, String> {
        self.prepare_in(&player_data_dir())
    }
    pub fn prepare_with_setup(
        &self,
        setup: &crate::journey_setup::JourneySetup,
    ) -> Result<QueuedPlayerLaunch, String> {
        self.prepare_setup_in(&player_data_dir(), setup, None, &[])
    }
    fn prepare_in(&self, data_dir: &Path) -> Result<QueuedPlayerLaunch, String> {
        self.prepare_setup_in(data_dir, &Default::default(), None, &[])
    }
    pub fn prepare_configured(
        &self,
        settings: &crate::player_settings::PlayerSettings,
    ) -> Result<QueuedPlayerLaunch, String> {
        let challenge = settings
            .journey_setup
            .weather_challenge(settings.weather_seed);
        self.prepare_setup_in(
            &player_data_dir(),
            &settings.journey_setup,
            challenge.as_ref().or_else(|| {
                (settings.weather_profile == crate::weather_state::WeatherProfile::Edited)
                    .then_some(&settings.weather_track)
            }),
            &settings
                .vehicle_profiles
                .values()
                .cloned()
                .collect::<Vec<_>>(),
        )
    }
    fn launch_selection(&self) -> Result<LaunchSelection, String> {
        if self.path > self.paths.len() {
            return Err("Recorrido desconocido".into());
        }
        Ok(LaunchSelection {
            choice: self
                .current()
                .cloned()
                .ok_or("No hay un servicio seleccionado")?,
            consist: self.consists.get(self.consist).cloned(),
            selected_audit: self
                .consists
                .get(self.consist)
                .and_then(|p| self.consist_audits.get(p))
                .cloned(),
            path: self
                .path
                .checked_sub(1)
                .and_then(|i| self.paths.get(i))
                .cloned(),
            path_label: self.path_label(),
            start_time_s: self.start_time_s,
            season: self.season,
            auditor: self.auditor.clone(),
        })
    }

    fn prepare_setup_in(
        &self,
        data_dir: &Path,
        setup: &crate::journey_setup::JourneySetup,
        weather: Option<&openrailsrs_scenarios::weather_track::WeatherTrack>,
        profiles: &[openrailsrs_core::vehicle_profile::VehicleProfile],
    ) -> Result<QueuedPlayerLaunch, String> {
        if self.selected_audit_pending() {
            return Err("La formación todavía se está revisando; esperá su diagnóstico".into());
        }
        let (_, value) = self
            .launch_selection()?
            .scenario(data_dir, setup, weather, profiles)?;
        let choice = self.current().ok_or("No hay un servicio seleccionado")?;
        let text = toml::to_string_pretty(&value).map_err(|e| e.to_string())?;
        let path = absolute(&data_dir.join("launch.toml"));
        atomic_write(&path, text.as_bytes())?;
        Ok(QueuedPlayerLaunch {
            path,
            route_root: choice.scenery_root.clone(),
            weather: self.weather,
            environment: crate::environment::EnvironmentSelection {
                manual_weather: self.weather,
                ..self.environment
            },
            resume: None,
            weather_checkpoint: None,
            player_options: None,
        })
    }
}

#[derive(Default)]
struct ServiceSetup {
    preview: ServicePreview,
    consists: Vec<PathBuf>,
    start_time_s: f64,
    season: usize,
}

fn service_setup(choice: &ServiceChoice, data_dir: &Path) -> ServiceSetup {
    let mut setup = ServiceSetup {
        start_time_s: 43200.0,
        ..Default::default()
    };
    if !choice.native_activity
        && let Ok(s) = load_scenario(&choice.source)
    {
        setup.preview = ServicePreview {
            electric_pickups: s.train.electric_pickups.clone(),
            author_consist: Some(absolute(
                &choice.source.parent().unwrap().join(&s.train.consist),
            )),
            description: s.scenario.description.clone(),
            stops: s
                .route
                .stops
                .iter()
                .map(|stop| stop.name.clone().unwrap_or_else(|| stop.node.clone()))
                .collect(),
            scheduled_minutes: s.route.stops.last().map(|stop| stop.depart_s / 60.0),
        };
        setup.consists.push(absolute(
            &choice.source.parent().unwrap().join(&s.train.consist),
        ));
        setup.start_time_s = s.scenario.start_time_s.unwrap_or(43200.0);
        setup.season = match s.scenario.season.as_deref() {
            Some("summer") => 1,
            Some("autumn") => 2,
            Some("winter") => 3,
            _ => 0,
        };
    } else if let Some(id) = &choice.native_timetable {
        if let Some(root) = &choice.scenery_root {
            match openrailsrs_msts::prepare_timetable_consist(
                root,
                &choice.source,
                id,
                &data_dir.join("cache/timetable"),
            ) {
                Ok(consist) => {
                    setup.preview.author_consist = Some(consist.clone());
                    setup.consists.push(consist);
                }
                Err(error) => setup.preview.description = error.to_string(),
            }
            if let Ok(table) =
                openrailsrs_formats::timetable::NativeTimetable::from_path(&choice.source)
                && let Some(service) = table.services.iter().find(|s| s.id == *id)
            {
                setup.preview.stops = service
                    .stops
                    .iter()
                    .map(|s| s.station.split('$').next().unwrap_or("").trim().to_string())
                    .collect();
                setup.start_time_s = openrailsrs_formats::timetable::timetable_time_s(
                    service.start.split('$').next().unwrap_or("").trim(),
                )
                .unwrap_or(43200.0);
                if setup.preview.description.is_empty() {
                    setup.preview.description = format!("Horario original · {}", table.description);
                }
            }
        }
    } else if choice.native_activity {
        match openrailsrs_formats::ActivityFile::from_path(&choice.source) {
            Ok(activity) => {
                setup.start_time_s = activity.start_time_s;
                setup.season = match activity
                    .season
                    .as_deref()
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("summer") => 1,
                    Some("autumn") => 2,
                    Some("winter") => 3,
                    _ => 0,
                };
                setup.preview.description = format!(
                    "Actividad original · {} paradas en el horario del autor. La libreta muestra sus nombres al iniciar.",
                    activity.player_stops.len()
                );
                if let Some(root) = &choice.scenery_root {
                    let con = if !activity.player_consist.trim().is_empty() {
                        Some(activity.player_consist.clone())
                    } else {
                        activity
                            .player_service_id
                            .as_deref()
                            .and_then(|id| {
                                openrailsrs_formats::ActivityFile::train_config_from_service(
                                    root, id,
                                )
                            })
                            .map(|name| format!("{name}.con"))
                    };
                    if let Some(con) = con {
                        let normalized = con.replace('\\', "/");
                        if let Some(name) = Path::new(&normalized).file_name() {
                            let candidate = root
                                .parent()
                                .and_then(Path::parent)
                                .unwrap_or(root)
                                .join("TRAINS/CONSISTS")
                                .join(name);
                            let con =
                                openrailsrs_formats::resolve_path_case_insensitive(&candidate)
                                    .unwrap_or(candidate);
                            setup.preview.author_consist = Some(con.clone());
                            setup.consists.push(con);
                        }
                    }
                }
            }
            Err(error) => {
                setup.preview.description =
                    format!("No se pudo leer la actividad original: {error}")
            }
        }
    }
    setup
}

fn trainset_roots(choice: &ServiceChoice) -> Vec<PathBuf> {
    let mut roots: Vec<_> = choice
        .scenery_root
        .as_deref()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(|p| vec![p.join("TRAINS/TRAINSET")])
        .unwrap_or_default();
    roots.extend(
        openrailsrs_formats::resource_links::configured()
            .into_iter()
            .map(|r| r.join("TRAINS/TRAINSET")),
    );
    roots
}

#[cfg(test)]
impl PlayerLaunchMenu {
    pub(crate) fn test_refresh_catalogue(&mut self) {
        self.refresh_choices();
        self.refresh_playable_catalogue();
        self.test_wait_for_catalogue();
    }
    pub(crate) fn test_wait_for_catalogue(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while self.catalogue_pending() {
            assert!(std::time::Instant::now() < deadline, "catalogue timed out");
            self.poll_playable_catalogue();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    pub(crate) fn test_playable_routes(&mut self, labels: Vec<String>) {
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let fixture = discover_example_services(&project, None)
            .into_iter()
            .find(|s| s.source.ends_with("player_lab/scenario.toml"))
            .unwrap();
        self.services = labels
            .iter()
            .map(|label| {
                let mut service = fixture.clone();
                service.edition = Some(label.clone());
                service
            })
            .collect();
        self.routes = labels;
        self.route = 0;
        self.service = 0;
        self.test_refresh_catalogue();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelectionKey {
    service: usize,
    consist: Option<PathBuf>,
    path: usize,
    start_time: u64,
    season: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct LaunchSelection {
    choice: ServiceChoice,
    consist: Option<PathBuf>,
    selected_audit: Option<openrailsrs_train::ConsistAudit>,
    path: Option<PathBuf>,
    path_label: String,
    start_time_s: f64,
    season: usize,
    auditor: openrailsrs_train::ConsistAuditor,
}
impl LaunchSelection {
    pub(crate) fn validate(&self, data_dir: &Path) -> Result<(), String> {
        self.scenario(data_dir, &Default::default(), None, &[])
            .map(|_| ())
    }

    fn scenario(
        &self,
        data_dir: &Path,
        setup: &crate::journey_setup::JourneySetup,
        weather: Option<&openrailsrs_scenarios::weather_track::WeatherTrack>,
        profiles: &[openrailsrs_core::vehicle_profile::VehicleProfile],
    ) -> Result<(ScenarioFile, toml::Value), String> {
        let choice = &self.choice;
        crate::content_package::check_dependencies(&choice.source)?;
        if let Some(reason) = choice.content.blocking_reason() {
            return Err(reason);
        }
        if let Some(audit) = self.selected_audit.as_ref()
            && !audit.player_ready()
        {
            return Err(audit.label());
        }
        let imported_dir = if choice.native_activity {
            native_launch_network(
                choice
                    .scenery_root
                    .as_deref()
                    .ok_or("Falta la ruta original")?,
                data_dir,
            )?
        } else {
            dispatch_network_dir(&choice.route_dir)
        };
        let (mut value, mut scenario) = if let Some(id) = &choice.native_timetable {
            let root = choice
                .scenery_root
                .as_deref()
                .ok_or("Falta la ruta original")?;
            let con = self
                .consist
                .as_ref()
                .ok_or("Falta la formación del horario")?;
            let scenario = openrailsrs_msts::import_native_timetable_with_consist(
                root,
                &choice.source,
                id,
                &imported_dir,
                con,
            )
            .map_err(|e| e.to_string())?;
            (
                toml::Value::try_from(&scenario).map_err(|e| e.to_string())?,
                scenario,
            )
        } else if choice.native_activity {
            let native = choice
                .scenery_root
                .as_deref()
                .ok_or("Falta la ruta original")?;
            let imported = openrailsrs_msts::import_activity_with_track(
                native,
                &choice.source,
                Some(&imported_dir),
            )
            .map_err(|e| e.to_string())?;
            let s: ScenarioFile = toml::from_str(&imported).map_err(|e| e.to_string())?;
            (
                toml::from_str::<toml::Value>(&imported).map_err(|e| e.to_string())?,
                s,
            )
        } else {
            let text = std::fs::read_to_string(&choice.source).map_err(|e| e.to_string())?;
            (
                toml::from_str::<toml::Value>(&text).map_err(|e| e.to_string())?,
                load_scenario(&choice.source).map_err(|e| e.to_string())?,
            )
        };
        scenario.route.path = if choice.native_activity || self.path.is_some() {
            &imported_dir
        } else {
            &choice.route_dir
        }
        .to_string_lossy()
        .into_owned();
        if !scenario.train.announcements.events.is_empty() {
            let source = choice.source.parent().unwrap_or(std::path::Path::new("."));
            scenario.train.announcements.root =
                absolute(&source.join(&scenario.train.announcements.root))
                    .to_string_lossy()
                    .into_owned();
        }
        for service in &mut scenario.extra_trains {
            if !choice.native_activity
                && service.consist == "../chiltern/consists/birmingham_pullman.con"
                && let Some(original) = choice.scenery_root.as_deref().and_then(curated_pullman)
            {
                service.consist = original.to_string_lossy().into_owned();
            }
            if !Path::new(&service.consist).is_absolute() {
                let root = if choice.native_activity {
                    choice
                        .scenery_root
                        .as_deref()
                        .and_then(Path::parent)
                        .and_then(Path::parent)
                        .ok_or("No se encuentra el Content del tráfico")?
                } else {
                    choice.source.parent().unwrap_or(Path::new("."))
                };
                service.consist = absolute(&root.join(&service.consist))
                    .to_string_lossy()
                    .into_owned();
            }
            crate::content_package::check_dependencies(Path::new(&service.consist))?;
            let audit = self.auditor.inspect_traffic(Path::new(&service.consist));
            if !(if service.parked {
                audit.content_valid()
            } else {
                audit.player_ready()
            }) {
                return Err(format!("{}: {}", service.id, audit.label()));
            }
        }
        if let Some(con) = self.consist.as_ref() {
            let authored = if Path::new(&scenario.train.consist).is_absolute() {
                PathBuf::from(&scenario.train.consist)
            } else {
                choice
                    .source
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(&scenario.train.consist)
            };
            if absolute(&authored) != absolute(con) {
                scenario.train.electric_pickups.clear();
            }
            scenario.train.consist = con.to_string_lossy().into_owned();
        } else if !Path::new(&scenario.train.consist).is_absolute() {
            let root = choice
                .scenery_root
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .ok_or("No se encuentra el Content del material rodante")?;
            scenario.train.consist = root
                .join(&scenario.train.consist)
                .to_string_lossy()
                .into_owned();
        }
        let con = Path::new(&scenario.train.consist);
        crate::content_package::check_dependencies(con)?;
        let audit = self
            .selected_audit
            .clone()
            .filter(|audit| audit.path == con)
            .unwrap_or_else(|| self.auditor.clone().inspect(con));
        if !audit.player_ready() {
            return Err(audit.label());
        }
        let consist = openrailsrs_train::load_consist_with_asset_root(
            con,
            openrailsrs_train::consist_asset_root(con),
        )
        .map_err(|e| e.to_string())?;
        let railway = crate::train_availability::railway_info(
            choice.scenery_root.as_deref().unwrap_or(&choice.route_dir),
            (!choice.native_activity).then_some(choice.source.as_path()),
        );
        let compatibility = crate::train_availability::route_status(
            &audit,
            &railway,
            &scenario.train.electric_pickups,
        );
        if let Some(reason) = compatibility.reasons.first() {
            return Err(reason.clone());
        }
        let original_path = self.path.is_none();
        let length = consist
            .vehicles
            .iter()
            .map(|v| match v {
                openrailsrs_train::Vehicle::Loco(l) => l.length_m,
                openrailsrs_train::Vehicle::Wagon(w) => w.length_m,
            })
            .sum();
        if original_path && choice.native_activity && choice.native_timetable.is_none() {
            let imported = openrailsrs_msts::import_activity_with_consist_length(
                choice
                    .scenery_root
                    .as_deref()
                    .ok_or("Falta la ruta original")?,
                &choice.source,
                &imported_dir,
                length,
            )
            .map_err(|e| e.to_string())?;
            let native: ScenarioFile = toml::from_str(&imported).map_err(|e| e.to_string())?;
            scenario.route = native.route;
            scenario.route.path = imported_dir.to_string_lossy().into_owned();
        }
        if !original_path {
            let pat_path = self.path.as_ref().ok_or("Recorrido desconocido")?;
            let loaded =
                openrailsrs_route::load_route_from_dir(&imported_dir).map_err(|e| e.to_string())?;
            let pat =
                openrailsrs_formats::PathFile::from_path(pat_path).map_err(|e| e.to_string())?;
            let hints = openrailsrs_msts::placement_for_pat_with_consist(
                &loaded.graph,
                &loaded.msts_aliases,
                pat_path,
                0.0,
                Some(length),
            )
            .map_err(|e| e.to_string())?;
            scenario.route.waypoints = openrailsrs_msts::pat_waypoints_with_offset(
                &loaded.graph,
                &loaded.msts_aliases,
                &pat,
                &hints.start,
                &hints.destination,
                hints.start_offset_m,
            )
            .map_err(|e| e.to_string())?;
            scenario.route.start = hints.start;
            scenario.route.destination = hints.destination;
            scenario.route.start_offset_m = Some(hints.start_offset_m);
            scenario.route.switches = hints.switches;
            scenario.route.stops.clear(); // A replacement PAT is an exploration, not the original stopping timetable.
            scenario.scenario.name = format!("Exploración · {}", self.path_label);
            scenario.scenario.description="Recorrido libre hasta el final del itinerario seleccionado. Respetá las señales y los límites de velocidad.".into();
        }
        scenario.scenario.start_time_s = Some(self.start_time_s.rem_euclid(86400.0));
        scenario.scenario.season =
            Some(["spring", "summer", "autumn", "winter"][self.season % 4].into());
        scenario.output.csv = "player-data/run.csv".into();
        scenario.output.metadata = "player-data/run.json".into();
        scenario.simulation.time_step = 0.05;
        setup.apply(&mut scenario)?;
        for profile in profiles {
            scenario
                .train
                .vehicle_profiles
                .retain(|p| p.source_sha256 != profile.source_sha256);
            scenario.train.vehicle_profiles.push(profile.clone());
        }
        if let Some(track) = weather {
            if !track.valid() {
                return Err("Perfil meteorológico inválido".into());
            }
            scenario.simulation.weather_track = Some(track.clone());
        }
        // Validate content and stopping order before submitting a background scene load.
        openrailsrs_sim::LiveTraffic::validate_scenario(Path::new("."), &scenario)?;
        let updated = toml::Value::try_from(&scenario).map_err(|e| e.to_string())?;
        for (key, entry) in updated.as_table().ok_or("Servicio inválido")? {
            value
                .as_table_mut()
                .ok_or("Servicio inválido")?
                .insert(key.clone(), entry.clone());
        }
        value.as_table_mut().ok_or("Servicio inválido")?.insert(
            "player_setup".into(),
            toml::Value::try_from(setup).map_err(|e| e.to_string())?,
        );
        Ok((scenario, value))
    }
}

pub fn cycle(index: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        0
    } else {
        (index as i32 + delta).rem_euclid(len as i32) as usize
    }
}
/// Discover complete scenario files, including nested examples. Reports,
/// overlays, timetables and campaigns do not deserialize as playable scenarios.
fn curated_pullman(route: &Path) -> Option<PathBuf> {
    let content = route.parent()?.parent()?;
    std::fs::read_dir(content.join("TRAINS/CONSISTS"))
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.is_file()
                && path.file_name().is_some_and(|name| {
                    name.to_string_lossy()
                        .eq_ignore_ascii_case("Birmingham Pullman.con")
                })
        })
}

/// User services reference local assets; their display identity travels with
/// the service rather than grouping every installed route under one name.
fn custom_service_choice(source: &Path) -> Option<ServiceChoice> {
    let scenario = load_scenario(source).ok()?;
    let text = std::fs::read_to_string(source).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    let parent = source.parent()?;
    let root = value
        .get("player_native_root")
        .and_then(toml::Value::as_str)
        .map(|path| absolute(&parent.join(path)));
    let label = value
        .get("player_route_label")
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|label| {
            !label.is_empty()
                && label.chars().count() <= 100
                && !label.chars().any(char::is_control)
        })
        .unwrap_or("Servicios propios");
    Some(ServiceChoice {
        name: scenario.scenario.name,
        route_dir: absolute(&parent.join(scenario.route.path)),
        source: source.to_path_buf(),
        scenery_root: root,
        native_activity: false,
        native_timetable: None,
        edition: Some(label.into()),
        content: Default::default(),
    })
}

fn discover_example_services(project: &Path, chiltern: Option<&Path>) -> Vec<ServiceChoice> {
    let examples = absolute(&project.join("examples"));
    // Keep the full station journey as the default, independent of directory order.
    let mut files: Vec<_> = [
        "chiltern_extended",
        "chiltern_traffic",
        "chiltern_local",
        "chiltern",
        "smoke",
        "steam",
        "sce",
    ]
    .iter()
    .map(|folder| examples.join(folder).join("scenario.toml"))
    .collect();
    let mut pending = vec![examples.clone()];
    let mut discovered = Vec::new();
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "toml") {
                discovered.push(entry.path());
            }
        }
    }
    discovered.sort();
    files.extend(discovered);
    let mut seen = HashSet::new();
    let mut services = Vec::new();
    for path in files {
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains(".tmp."))
        {
            continue;
        }
        let source = absolute(&path);
        if !seen.insert(source.clone()) {
            continue;
        }
        let Ok(scenario) = load_scenario(&source) else {
            continue;
        };
        let Some(dir) = source.parent() else { continue };
        let route_dir = absolute(&dir.join(&scenario.route.path));
        if !route_dir.join("track.toml").is_file() {
            continue;
        }
        // A prepared native pilot owns its metadata; never substitute Chiltern
        // scenery for another route just because it lives under examples/.
        let native = dir
            .ancestors()
            .take_while(|d| d.starts_with(&examples))
            .find_map(|d| {
                let text = std::fs::read_to_string(d.join("native-content.json")).ok()?;
                let metadata: NativeContent = serde_json::from_str(&text).ok()?;
                let root = absolute(&d.join(metadata.route_root));
                root.join("WORLD").is_dir().then_some(root)
            });
        let scenery_root = native.or_else(|| {
            is_chiltern_corridor(&route_dir)
                .then(|| chiltern.map(Path::to_path_buf))
                .flatten()
        });
        services.push(ServiceChoice {
            name: scenario.scenario.name,
            source,
            route_dir,
            scenery_root,
            native_activity: false,
            native_timetable: None,
            edition: None,
            content: Default::default(),
        });
    }
    for service in &mut services {
        service.inspect_content();
    }
    let mut names = HashMap::<String, usize>::new();
    for service in &services {
        *names.entry(service.name.clone()).or_default() += 1;
    }
    for service in &mut services {
        if names[&service.name] > 1 {
            let relative = service
                .source
                .strip_prefix(&examples)
                .unwrap_or(&service.source);
            service.name = format!("{} · {}", service.name, relative.display());
        }
    }
    services
}
fn route_label(s: &ServiceChoice) -> String {
    let label = if let Some(edition) = &s.edition {
        edition.clone()
    } else if let Some(root) = &s.scenery_root {
        root.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else if is_chiltern_corridor(&s.route_dir) {
        "Chiltern".into()
    } else {
        s.route_dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    if s.content.laboratory {
        format!("Laboratorio · {label}")
    } else {
        label
    }
}

fn is_chiltern_corridor(route: &Path) -> bool {
    route.file_name().is_some_and(|f| {
        matches!(
            f.to_str(),
            Some("chiltern" | "chiltern_local" | "chiltern_extended" | "chiltern_traffic")
        )
    })
}

#[derive(Deserialize)]
struct NativeContent {
    route_root: PathBuf,
}
pub fn absolute(p: &Path) -> PathBuf {
    if let Ok(p) = p.canonicalize() {
        p
    } else if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    }
}
fn native_timetable_choices(
    root: &Path,
    imported: &Path,
    edition: Option<String>,
) -> Vec<ServiceChoice> {
    let mut files = files_with_extension(&root.join("ACTIVITIES"), "timetable_or");
    files.extend(files_with_extension(
        &root.join("ACTIVITIES/OpenRails"),
        "timetable_or",
    ));
    files.sort();
    files.dedup();
    let mut choices = vec![];
    for source in files.into_iter().take(64) {
        if let Ok(table) = openrailsrs_formats::timetable::NativeTimetable::from_path(&source) {
            for service in table.services {
                choices.push(ServiceChoice {
                    name: format!(
                        "Horario · {} · {}",
                        source.file_stem().unwrap_or_default().to_string_lossy(),
                        service.id
                    ),
                    source: source.clone(),
                    route_dir: imported.to_path_buf(),
                    scenery_root: Some(root.to_path_buf()),
                    native_activity: true,
                    native_timetable: Some(service.id),
                    edition: edition.clone(),
                    content: Default::default(),
                });
            }
        }
    }
    choices
}

fn files_with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let dir = openrailsrs_formats::resolve_path_case_insensitive(dir)
        .unwrap_or_else(|| dir.to_path_buf());
    let mut files = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(extension))
        })
        .map(|p| absolute(&p))
        .collect::<Vec<_>>();
    files.sort();
    files
}
pub fn default_chiltern_root() -> Option<PathBuf> {
    let p = std::env::var_os("CHILTERN_ROUTE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h).join("Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern")
            })
        })?;
    if p.join("WORLD").is_dir() {
        return Some(p);
    }
    crate::official_content::prepared_author_route("chiltern-v4", "Chiltern")
}
#[derive(Clone, Debug)]
pub struct QueuedPlayerLaunch {
    pub path: PathBuf,
    pub route_root: Option<PathBuf>,
    pub weather: PlayerWeather,
    pub environment: crate::environment::EnvironmentSelection,
    pub resume: Option<PathBuf>,
    pub weather_checkpoint: Option<crate::weather_state::WeatherCheckpoint>,
    pub player_options: Option<crate::saved_game::SavedPlayerOptions>,
}
#[derive(Resource, Default)]
pub struct PlayerLaunchQueue(pub Option<QueuedPlayerLaunch>);
#[derive(Resource, Clone, Debug, Default)]
pub struct ActivePlayerContent {
    pub route_root: Option<PathBuf>,
    pub description: String,
    pub weather: PlayerWeather,
    pub environment: crate::environment::EnvironmentSelection,
}

/// Use the full imported network for dispatch/PAT choices on a compact service corridor.
// Activities always use their own original TDB lengths and topology. The
// packaged Chiltern reference graph also contains calibrated physics sections;
// neither that graph nor a compact practice corridor is an activity database.
// Generated formations stay in the player's cache, including read-only packs.
fn native_launch_network(native: &Path, data_dir: &Path) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    // import_route's verified source cache includes TDB, TSection overlays,
    // signal scripts and the importer's compiler fingerprint.
    let track = openrailsrs_msts::import_route(native)
        .map_err(|e| format!("No se pudo preparar la red original: {e}"))?;
    let mut digest = Sha256::new();
    digest.update(b"native-launch-network-v1");
    digest.update(absolute(native).as_os_str().as_encoded_bytes());
    digest.update(track.as_bytes());
    let cache = data_dir
        .join("native-routes")
        .join(hex::encode(digest.finalize()));
    let graph = cache.join("track.toml");
    if std::fs::read_to_string(&graph).ok().as_deref() != Some(track.as_str()) {
        atomic_write(&graph, track.as_bytes())?;
    }
    Ok(cache)
}

pub fn dispatch_network_dir(corridor: &Path) -> PathBuf {
    if corridor.file_name().is_some_and(|n| {
        matches!(
            n.to_str(),
            Some("chiltern_local" | "chiltern_extended" | "chiltern_traffic")
        )
    }) {
        let full = corridor.parent().unwrap_or(Path::new(".")).join("chiltern");
        if full.join("track.toml").is_file() {
            return full;
        }
    }
    corridor.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_activity_check_cancels_old_replies_and_reaudit_invalidates_readiness() {
        let temp = tempfile::tempdir().unwrap();
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(temp.path(), None);
        menu.services = vec![ServiceChoice {
            name: "Own".into(),
            source: project.join("examples/smoke/scenario.toml"),
            route_dir: project.join("examples/smoke/routes/test"),
            scenery_root: None,
            native_activity: false,
            native_timetable: None,
            edition: None,
            content: Default::default(),
        }];
        menu.service = 0;
        menu.consists = vec![temp.path().join("own.con")];
        menu.consist_audits.insert(
            menu.consists[0].clone(),
            openrailsrs_train::ConsistAudit {
                vehicles: 1,
                powered_vehicles: 1,
                ..Default::default()
            },
        );
        let (started, start_rx) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        menu.launch_validation =
            crate::launch_preflight::LaunchPreflight::with_validator(move |_, _| {
                started.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            });
        let first = menu.selection_key();
        menu.launch_validation.request(
            first.clone(),
            menu.launch_selection().unwrap(),
            temp.path().into(),
        );
        start_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(menu.launch_validation_reason().is_some());
        menu.start_time_s += 900.;
        let next = menu.selection_key();
        menu.launch_validation
            .request(next, menu.launch_selection().unwrap(), temp.path().into());
        release.send(()).unwrap();
        start_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        menu.launch_validation.poll();
        assert!(
            menu.launch_validation_reason().is_some(),
            "old successful result must not enable the new selection"
        );
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while menu.launch_validation_reason().is_some() {
            assert!(std::time::Instant::now() < deadline);
            menu.launch_validation.poll();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(menu.launch_validation.reason(&first).is_some());
        menu.launch_validation.invalidate();
        assert!(menu.launch_validation_reason().is_some());
        assert!(!temp.path().join("launch.toml").exists());
    }
    #[test]
    fn custom_local_service_keeps_its_route_identity_and_relative_paths() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("local.toml");
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/smoke/scenario.toml");
        let scenario = std::fs::read_to_string(example).unwrap();
        std::fs::write(&source, format!("player_route_label = \"Mitre · Retiro–Tigre · local\"\nplayer_native_root = \"original/ROUTES/RET-TIG\"\n{scenario}")).unwrap();
        let choice = custom_service_choice(&source).unwrap();
        assert_eq!(route_label(&choice), "Mitre · Retiro–Tigre · local");
        assert_eq!(choice.route_dir, temp.path().join("routes/test"));
        assert_eq!(
            choice.scenery_root,
            Some(temp.path().join("original/ROUTES/RET-TIG"))
        );
        let unlabelled = temp.path().join("unlabelled.toml");
        std::fs::write(&unlabelled, scenario).unwrap();
        assert_eq!(
            route_label(&custom_service_choice(&unlabelled).unwrap()),
            "Servicios propios"
        );
    }

    fn wait_for_audits(menu: &mut PlayerLaunchMenu) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while menu.consist_audits.len() < menu.consists.len() {
            assert!(
                std::time::Instant::now() < deadline,
                "{} · {}/{} · pendientes {:?}",
                menu.status,
                menu.consist_audits.len(),
                menu.consists.len(),
                menu.consists
                    .iter()
                    .filter(|p| !menu.consist_audits.contains_key(*p))
                    .collect::<Vec<_>>()
            );
            menu.poll_consist_audits();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    fn wait_for_reaudit(menu: &mut PlayerLaunchMenu) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while menu.reaudit_pending() {
            assert!(std::time::Instant::now() < deadline, "{}", menu.status);
            menu.poll_consist_audits();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    #[test]
    fn installed_catalogue_refresh_preserves_trip_and_preview() {
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(&project, None);
        menu.service = menu
            .services
            .iter()
            .position(|s| s.source.ends_with("examples/chiltern_local/scenario.toml"))
            .unwrap();
        menu.route = menu
            .routes
            .iter()
            .position(|name| name == "Chiltern")
            .unwrap();
        menu.refresh_choices();
        assert_eq!(
            menu.preview.stops,
            ["Northolt Park", "South Ruislip", "West Ruislip"]
        );
        assert_eq!(menu.preview.scheduled_minutes, Some(12.5));
        let source = menu.current().unwrap().source.clone();
        let consist = menu.consists[menu.consist].clone();
        menu.start_time_s = 12345.0;
        menu.season = 3;
        menu.weather = PlayerWeather::Snow;
        menu.environment.time = crate::environment::EnvironmentSource::LocalNow;
        menu.refresh_installed_content();
        assert_eq!(menu.current().unwrap().source, source);
        assert_eq!(menu.consists[menu.consist], consist);
        assert_eq!(menu.start_time_s, 12345.0);
        assert_eq!(menu.season, 3);
        assert_eq!(menu.weather, PlayerWeather::Snow);
        assert_eq!(
            menu.environment.time,
            crate::environment::EnvironmentSource::LocalNow
        );
        assert_eq!(
            menu.preview.stops,
            ["Northolt Park", "South Ruislip", "West Ruislip"]
        );
    }
    #[test]
    #[ignore = "requires the original Chiltern installation; prints route-switch timings"]
    fn native_menu_route_switch_timing() {
        let native = PathBuf::from(
            std::env::var_os("OPENRAILSRS_NATIVE_ROUTE").expect("original Chiltern route"),
        );
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(&project, Some(native));
        wait_for_audits(&mut menu);
        let chiltern = menu.routes.iter().position(|r| r == "Chiltern").unwrap();
        let mitre = menu
            .routes
            .iter()
            .position(|r| r.to_ascii_lowercase().contains("mitre"))
            .unwrap();
        for _ in 0..3 {
            for route in [mitre, chiltern] {
                let start = std::time::Instant::now();
                menu.cycle_route(route as i32 - menu.route as i32);
                println!(
                    "MENU_SWITCH {} {:.3} ms · {} formations",
                    menu.routes[menu.route],
                    start.elapsed().as_secs_f64() * 1000.,
                    menu.consists.len()
                );
                wait_for_audits(&mut menu);
            }
        }
    }
    #[test]
    #[ignore = "requires the original Demo Model 1 and its imported graph"]
    fn native_demo_launch_uses_the_chosen_formation_head() {
        let content = PathBuf::from(
            std::env::var_os("OPENRAILSRS_NATIVE_DEMO").expect("original Demo Model 1 folder"),
        );
        let track =
            PathBuf::from(std::env::var_os("OPENRAILSRS_DEMO_TRACK").expect("imported SCE folder"));
        let native = content.join("ROUTES/SCE");
        let source = native.join("ACTIVITIES/MT_MT_0930 Edinburgh-Glasgow Queen Street.act");
        let con = content.join("TRAINS/CONSISTS/MT_MT_Class 47 & 6 mk2 PP.con");
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(&project, None);
        menu.services = vec![ServiceChoice {
            name: "Demo native".into(),
            source: source.clone(),
            route_dir: track.clone(),
            scenery_root: Some(native.clone()),
            native_activity: true,
            native_timetable: None,
            edition: None,
            content: Default::default(),
        }];
        menu.services[0].inspect_content();
        menu.routes = vec!["SCE".into()];
        menu.route = 0;
        menu.service = 0;
        menu.consist = 0;
        menu.path = 0;
        menu.consist_audits
            .insert(con.clone(), menu.auditor.inspect(&con));
        menu.consists = vec![con];
        menu.start_time_s = 34140.0;
        menu.season = 1;
        let output = tempfile::tempdir().unwrap();
        let request = menu.prepare_in(output.path()).unwrap();
        let launched = load_scenario(&request.path).unwrap();
        let rear: ScenarioFile = toml::from_str(
            &openrailsrs_msts::import_activity_with_track(&native, &source, Some(&track)).unwrap(),
        )
        .unwrap();
        assert!(
            (launched.route.start_offset_m.unwrap()
                - rear.route.start_offset_m.unwrap()
                - 139.9032)
                .abs()
                < 0.01
        );
        assert_eq!(launched.route.path, track.to_string_lossy());
        assert_eq!(launched.scenario.start_time_s, Some(34140.0));
        assert_eq!(request.route_root, Some(native));
        assert_eq!(launched.route.destination, "n62");
        let stops = &launched.route.stops;
        assert_eq!(stops.len(), 3);
        assert_eq!(stops[0].name.as_deref(), Some("Edinburgh Waverley"));
        assert_eq!(stops[1].name.as_deref(), Some("Haymarket"));
        assert_eq!(stops[2].name.as_deref(), Some("Linlithgow"));
        assert_eq!(stops[2].dwell_s, 600.0);
        assert_eq!(stops[2].passengers_off, 40);
        if let Some(path) = std::env::var_os("OPENRAILSRS_DEMO_LAUNCH_OUT") {
            std::fs::copy(&request.path, path).unwrap();
        }
    }
    #[test]
    fn separately_installed_author_formation_can_be_reaudited_after_resource_changes() {
        let temp = tempfile::tempdir().unwrap();
        let trains = temp.path().join("rolling-stock/TRAINS");
        let library = trains.join("CONSISTS");
        let stock = trains.join("TRAINSET/AuthorStock");
        std::fs::create_dir_all(&library).unwrap();
        std::fs::create_dir_all(&stock).unwrap();
        std::fs::write(stock.join("original.eng"),"Wagon ( original Mass ( 40t ) Size ( 3m 4m 20m ) ) Engine ( original MaxPower ( 500kW ) )").unwrap();
        let consist = library.join("original.con");
        std::fs::write(
            &consist,
            "Train ( TrainCfg ( original Engine ( EngineData ( original AuthorStock ) ) ) )",
        )
        .unwrap();
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(&project, None);
        menu.refresh_choices_with_library(&library);
        // Select the fixture first; this unit test must not wait for every
        // unrelated multi-gigabyte native formation in the user's library.
        let index = menu.consists.iter().position(|p| p == &consist).unwrap();
        menu.cycle_consist(index as i32 - menu.consist as i32);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while menu.selected_audit_pending() {
            assert!(std::time::Instant::now() < deadline, "{}", menu.status);
            menu.poll_consist_audits();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(menu.consists.contains(&consist));
        assert!(menu.consist_audits[&consist].player_ready());
        menu.consist = menu.consists.iter().position(|p| p == &consist).unwrap();
        menu.start_time_s = 12300.0;
        let selection = (
            menu.route,
            menu.service,
            menu.consist,
            menu.path,
            menu.start_time_s,
        );
        std::fs::write(stock.join("original.eng"), "Wagon ( original Mass ( 40t ) Size ( 3m 4m 20m ) WagonShape ( original.s ) ) Engine ( original MaxPower ( 500kW ) )").unwrap();
        menu.reaudit_selected().unwrap();
        wait_for_reaudit(&mut menu);
        assert!(!menu.consist_audits[&consist].player_ready());
        std::fs::write(stock.join("original.s"), "(shape (texture_filenames 0))").unwrap();
        menu.reaudit_selected().unwrap();
        wait_for_reaudit(&mut menu);
        assert!(menu.consist_audits[&consist].player_ready());
        assert!(menu.consist_audits[&consist].missing_resources.is_empty());
        std::fs::remove_file(stock.join("original.s")).unwrap();
        menu.reaudit_selected().unwrap();
        wait_for_reaudit(&mut menu);
        assert!(!menu.consist_audits[&consist].player_ready());
        assert_eq!(
            (
                menu.route,
                menu.service,
                menu.consist,
                menu.path,
                menu.start_time_s
            ),
            selection
        );
    }
    #[test]
    fn installed_formations_are_available_on_each_map_with_their_own_origin() {
        let temp = tempfile::tempdir().unwrap();
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(&project, None);
        menu.services.clear();
        let mut originals = vec![];
        for name in ["route-a", "route-b"] {
            let content = temp.path().join(name);
            let native = content.join("ROUTES").join(name);
            let stock = content.join("Trains/Trainset/SharedName");
            let library = content.join("Trains/Consists");
            std::fs::create_dir_all(&native).unwrap();
            std::fs::create_dir_all(&stock).unwrap();
            std::fs::create_dir_all(&library).unwrap();
            let con = library.join("original.con");
            std::fs::write(
                &con,
                "Train ( TrainCfg ( original Engine ( EngineData ( power SharedName ) ) ) )",
            )
            .unwrap();
            std::fs::write(stock.join("power.eng"), "Wagon ( power Mass ( 40t ) Size ( 3m 4m 20m ) ) Engine ( power MaxPower ( 500kW ) )").unwrap();
            originals.push(con);
            menu.services.push(ServiceChoice {
                name: name.into(),
                source: native.join("activity.act"),
                route_dir: native.clone(),
                scenery_root: Some(native),
                native_activity: true,
                native_timetable: None,
                edition: None,
                content: Default::default(),
            });
        }
        menu.routes = menu.services.iter().map(route_label).collect();
        for service in 0..2 {
            menu.service = service;
            menu.refresh_choices_with_library(&temp.path().join("empty-library"));
            let example = absolute(&project.join("examples/routes/mitre/consists/caf_6000.con"));
            assert!(menu.consists.contains(&example));
            for con in &originals {
                assert!(menu.consists.contains(con));
                // Audit this fixture first; unrelated installed packs must not
                // decide whether cross-route selection works.
                let index = menu.consists.iter().position(|p| p == con).unwrap();
                menu.cycle_consist(index as i32 - menu.consist as i32);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while menu.selected_audit_pending() {
                    assert!(std::time::Instant::now() < deadline, "{}", menu.status);
                    menu.poll_consist_audits();
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                assert!(menu.consist_audits[con].player_ready());
            }
        }
    }
    #[test]
    fn launch_waits_for_the_selected_audit_and_rejects_an_incomplete_formation() {
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let temp = tempfile::tempdir().unwrap();
        let mut menu = PlayerLaunchMenu::discover(&project, None);
        let service = menu
            .services
            .iter()
            .position(|s| s.source.ends_with("smoke/scenario.toml"))
            .unwrap();
        menu.service = service;
        let con = temp.path().join("missing.con");
        menu.consists = vec![con.clone()];
        menu.consist = 0;
        menu.consist_audits.clear();
        let error = menu.prepare_in(temp.path()).unwrap_err();
        assert!(error.contains("todavía se está revisando"), "{error}");
        assert!(std::fs::read_dir(temp.path()).unwrap().next().is_none());
        menu.consist_audits.insert(
            con.clone(),
            openrailsrs_train::ConsistAudit {
                path: con,
                errors: vec!["Falta el recurso original".into()],
                ..Default::default()
            },
        );
        let error = menu.prepare_in(temp.path()).unwrap_err();
        assert!(error.contains("Falta el recurso original"), "{error}");
        assert!(std::fs::read_dir(temp.path()).unwrap().next().is_none());
    }
    #[test]
    fn native_activity_selection_uses_authors_formation_clock_and_season() {
        let temp = tempfile::tempdir().unwrap();
        let native = temp.path().join("ROUTES/Own");
        let consists = temp.path().join("TRAINS/CONSISTS");
        std::fs::create_dir_all(native.join("ACTIVITIES")).unwrap();
        std::fs::create_dir_all(native.join("SERVICES")).unwrap();
        std::fs::create_dir_all(&consists).unwrap();
        let source = native.join("ACTIVITIES/own.act");
        std::fs::write(&source, "Tr_Activity ( Tr_Activity_Header ( Name ( Own ) StartTime ( 6 15 0 ) Season ( Winter ) ) Player_Service_Definition ( author Player_Traffic_Definition ( 22500 ) ) )").unwrap();
        std::fs::write(
            native.join("SERVICES/author.srv"),
            "Tr_Service_Definition ( Train_Config ( Authors_Own ) )",
        )
        .unwrap();
        let original = consists.join("AUTHORS_OWN.CON");
        std::fs::write(&original, "Train ( TrainCfg ( Own ) )").unwrap();
        let mut menu = PlayerLaunchMenu::discover(temp.path(), None);
        menu.services = vec![ServiceChoice {
            name: "Own".into(),
            source,
            route_dir: native.clone(),
            scenery_root: Some(native),
            native_activity: true,
            native_timetable: None,
            edition: None,
            content: Default::default(),
        }];
        menu.service = 0;
        menu.start_time_s = 43200.;
        menu.season = 0;
        menu.refresh_choices_with_library(&temp.path().join("empty"));
        assert_eq!(menu.start_time_s, 22500.);
        assert_eq!(menu.season, 3);
        assert_eq!(menu.preview.author_consist.as_ref(), Some(&original));
        assert_eq!(menu.consists.first(), Some(&original));
    }

    #[test]
    fn native_launch_cache_uses_original_lengths_and_tracks_source_edits() {
        let temp = tempfile::tempdir().unwrap();
        let native = temp.path().join("author");
        let data = temp.path().join("player");
        std::fs::create_dir(&native).unwrap();
        let fixture = include_str!("../../openrailsrs-msts/tests/fixtures/minimal.tdb");
        std::fs::write(native.join("route.tdb"), fixture).unwrap();
        let first = native_launch_network(&native, &data).unwrap();
        let track = std::fs::read_to_string(first.join("track.toml")).unwrap();
        assert!(first.starts_with(&data));
        assert_eq!(first, native_launch_network(&native, &data).unwrap());
        std::fs::write(native.join("route.tdb"), fixture.replace("1000.0", "800.0")).unwrap();
        let changed = native_launch_network(&native, &data).unwrap();
        assert_ne!(first, changed);
        assert_ne!(
            track,
            std::fs::read_to_string(changed.join("track.toml")).unwrap()
        );
        assert_eq!(std::fs::read_dir(&native).unwrap().count(), 1);
    }

    #[test]
    fn extended_and_traffic_examples_keep_native_chiltern_scenery() {
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = tempfile::tempdir().unwrap();
        let native = content.path().join("ROUTES/Chiltern");
        std::fs::create_dir_all(native.join("WORLD")).unwrap();
        std::fs::create_dir_all(native.join("ACTIVITIES")).unwrap();
        let activity = native.join("ACTIVITIES/author.act");
        std::fs::write(&activity, "").unwrap();
        let menu = PlayerLaunchMenu::discover(&project, Some(native.clone()));
        assert_eq!(menu.routes[0], "Chiltern");
        assert_eq!(menu.current().unwrap().scenery_root.as_ref(), Some(&native));
        for folder in [
            "chiltern",
            "chiltern_local",
            "chiltern_extended",
            "chiltern_traffic",
        ] {
            let source = absolute(&project.join("examples").join(folder).join("scenario.toml"));
            let service = menu.services.iter().find(|s| s.source == source).unwrap();
            assert_eq!(service.scenery_root.as_ref(), Some(&native), "{folder}");
        }
        let imported = absolute(&project.join("examples/chiltern"));
        let original = menu.services.iter().find(|s| s.source == activity).unwrap();
        assert!(original.native_activity);
        assert_eq!(original.route_dir, imported);
        for folder in ["chiltern_local", "chiltern_extended", "chiltern_traffic"] {
            assert_eq!(
                absolute(&dispatch_network_dir(
                    &project.join("examples").join(folder)
                )),
                imported
            );
        }
    }
    #[test]
    fn examples_catalog_discovers_nested_scenarios_and_skips_non_playable_files() {
        let project = tempfile::tempdir().unwrap();
        let examples = project.path().join("examples/custom/scenarios");
        std::fs::create_dir_all(&examples).unwrap();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut scenario = load_scenario(root.join("examples/smoke/scenario.toml")).unwrap();
        scenario.route.path = "..".into();
        scenario.scenario.name = "Servicio de ejemplo".into();
        std::fs::write(examples.parent().unwrap().join("track.toml"), "").unwrap();
        for file in ["first.toml", "second.toml", "scenario.tmp.toml"] {
            std::fs::write(examples.join(file), toml::to_string(&scenario).unwrap()).unwrap();
        }
        std::fs::write(examples.join("run.toml"), "elapsed_s = 100\n").unwrap();
        std::fs::write(
            examples.join("scenario.overlay.toml"),
            "[train]\nstart_speed_mps = 1\n",
        )
        .unwrap();
        let services = discover_example_services(project.path(), None);
        assert_eq!(services.len(), 2);
        assert_ne!(services[0].name, services[1].name);
        assert!(services.iter().all(|s| s.scenery_root.is_none()));
        let menu = PlayerLaunchMenu::discover(&root, None);
        assert!(menu.services.iter().any(|s| {
            s.source
                .ends_with("mitre_campaign/scenarios/retiro_olivos.toml")
        }));
        assert!(
            menu.services
                .iter()
                .any(|s| s.source.ends_with("sce/scenario_multi_body.toml"))
        );
    }
    #[test]
    fn native_pilot_keeps_its_own_scenery_and_route_label() {
        let project = tempfile::tempdir().unwrap();
        let dir = project.path().join("examples/belgrano_cc");
        let native = project.path().join("Content/ROUTES/BelgranoCC");
        std::fs::create_dir_all(native.join("WORLD")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut scenario = load_scenario(root.join("examples/smoke/scenario.toml")).unwrap();
        scenario.scenario.name = "Piloto nativo".into();
        scenario.route.path = ".".into();
        std::fs::write(
            dir.join("scenario.toml"),
            toml::to_string(&scenario).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("track.toml"), "").unwrap();
        std::fs::write(
            dir.join("native-content.json"),
            serde_json::json!({"route_root":native}).to_string(),
        )
        .unwrap();
        let menu = PlayerLaunchMenu::discover(project.path(), Some(native.clone()));
        let pilot = menu
            .services
            .iter()
            .find(|s| s.name == "Piloto nativo")
            .unwrap();
        assert_eq!(pilot.scenery_root.as_ref(), Some(&absolute(&native)));
        assert!(menu.routes.iter().any(|r| r == "BelgranoCC"));
        // Other author packages may already be installed in the user's library.
        // They must not become activities belonging to this TOML pilot's route.
        assert!(
            !menu.services.iter().any(|s| {
                s.native_activity && s.scenery_root.as_ref() == Some(&absolute(&native))
            })
        );
    }
    #[test]
    fn curated_traffic_finds_original_pullman_without_bundling_downloaded_resources() {
        let content = tempfile::tempdir().unwrap();
        let cons = content.path().join("TRAINS/CONSISTS");
        let stock = content.path().join("TRAINS/TRAINSET/DMU");
        std::fs::create_dir_all(&stock).unwrap();
        std::fs::create_dir_all(&cons).unwrap();
        std::fs::write(stock.join("power.eng"), "Wagon ( power Mass ( 40t ) Size ( 3m 4m 20m ) ) Engine ( power MaxPower ( 500kW ) MaxForce ( 100kN ) )").unwrap();
        let original = cons.join("BIRMINGHAM PULLMAN.CON");
        std::fs::write(
            &original,
            "Train ( TrainCfg ( Pullman Engine ( EngineData ( power DMU ) UiD ( 0 ) ) ) )",
        )
        .unwrap();
        let native = content.path().join("ROUTES/Chiltern");
        assert_eq!(curated_pullman(&native), Some(original.clone()));
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut menu = PlayerLaunchMenu::discover(&root, Some(native));
        menu.service = menu
            .services
            .iter()
            .position(|s| s.source.ends_with("chiltern_traffic/scenario.toml"))
            .unwrap();
        menu.refresh_choices();
        // This fixture verifies authored rolling stock, not a downloaded landscape.
        menu.services[menu.service].content.laboratory = true;
        menu.consists = vec![original.clone()];
        menu.consist = 0;
        menu.consist_audits
            .insert(original.clone(), menu.auditor.inspect(&original));
        let request = menu.prepare_in(content.path()).unwrap();
        let launched = load_scenario(request.path).unwrap();
        assert_eq!(launched.extra_trains.len(), 2);
        assert!(
            launched
                .extra_trains
                .iter()
                .all(|s| Path::new(&s.consist) == original)
        );
        assert_eq!(launched.extra_trains[0].id, "Pullman adelantado");
        assert_eq!(launched.extra_trains[1].id, "Pullman contrario");
    }

    #[test]
    fn selected_menu_service_is_written_and_loadable() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = tempfile::tempdir().unwrap();
        // A launch test must not rely on an installed MSTS Content. The project
        // Pullman physics fixtures intentionally omit its authored cab assets.
        let stock = dir.path().join("TRAINS/TRAINSET/DMU");
        let cons = dir.path().join("TRAINS/CONSISTS");
        std::fs::create_dir_all(&stock).unwrap();
        std::fs::create_dir_all(&cons).unwrap();
        std::fs::write(
            stock.join("power.eng"),
            "Wagon ( power Mass ( 40t ) Size ( 3m 4m 20m ) ) Engine ( power MaxPower ( 500kW ) MaxForce ( 100kN ) )",
        )
        .unwrap();
        let con = cons.join("test.con");
        std::fs::write(
            &con,
            "Train ( TrainCfg ( test Engine ( EngineData ( power DMU ) UiD ( 0 ) ) ) )",
        )
        .unwrap();
        let mut menu = PlayerLaunchMenu::discover(&root, Some(dir.path().join("ROUTES/Chiltern")));
        let mut authored = load_scenario(&menu.current().unwrap().source).unwrap();
        authored.route.path = menu
            .current()
            .unwrap()
            .route_dir
            .to_string_lossy()
            .into_owned();
        authored.train.consist = con.to_string_lossy().into_owned();
        for service in &mut authored.extra_trains {
            service.consist = con.to_string_lossy().into_owned();
        }
        let source = dir.path().join("traffic.toml");
        std::fs::write(&source, toml::to_string_pretty(&authored).unwrap()).unwrap();
        menu.services[menu.service].source = source.clone();
        menu.services[menu.service].content.laboratory = true;
        menu.consist_audits
            .insert(con.clone(), menu.auditor.inspect(&con));
        menu.consists = vec![con];
        menu.start_time_s = 45000.0;
        menu.season = 3;
        menu.weather = PlayerWeather::Rain;
        let request = menu.prepare_in(dir.path()).unwrap();
        let scenario = load_scenario(&request.path).unwrap();
        assert_eq!(scenario.route.stops.len(), 6);
        assert_eq!(scenario.scenario.start_time_s, Some(45000.0));
        assert_eq!(scenario.scenario.season.as_deref(), Some("winter"));
        assert_eq!(request.weather, PlayerWeather::Rain);
        assert!(crate::live::LiveDrive::from_scenario_path(&request.path).is_ok());
        assert_eq!(scenario.extra_trains.len(), 2);
        assert!(
            scenario
                .extra_trains
                .iter()
                .all(|s| Path::new(&s.consist).is_absolute())
        );

        let wagon = stock.join("static.wag");
        std::fs::write(&wagon, "Wagon ( static Mass ( 20t ) Size ( 3m 4m 18m ) )").unwrap();
        let parked = cons.join("parked.con");
        std::fs::write(
            &parked,
            "Train ( TrainCfg ( parked Wagon ( WagonData ( static DMU ) UiD ( 1 ) ) ) )",
        )
        .unwrap();
        authored.extra_trains[0].consist = parked.to_string_lossy().into_owned();
        authored.extra_trains[0].parked = true;
        std::fs::write(&source, toml::to_string_pretty(&authored).unwrap()).unwrap();
        let parked_request = menu.prepare_in(dir.path()).unwrap();
        let parked_launch = load_scenario(parked_request.path).unwrap();
        assert!(parked_launch.extra_trains[0].parked);
        assert_eq!(Path::new(&parked_launch.extra_trains[0].consist), parked);

        let previous_launch = std::fs::read(&request.path).unwrap();
        authored.extra_trains[0].consist = dir
            .path()
            .join("missing.con")
            .to_string_lossy()
            .into_owned();
        std::fs::write(&source, toml::to_string_pretty(&authored).unwrap()).unwrap();
        let error = menu.prepare_in(dir.path()).unwrap_err();
        assert!(error.contains(&authored.extra_trains[0].id), "{error}");
        assert_eq!(std::fs::read(&request.path).unwrap(), previous_launch);
    }

    #[test]
    fn catalog_contains_whole_station_service() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let menu = PlayerLaunchMenu::discover(&root, None);
        assert!(
            menu.services
                .iter()
                .any(|s| s.name.contains("Northolt Park"))
        );
        assert_eq!(menu.path, 0);
        assert!(!menu.consists.is_empty());
        assert!(menu.current().unwrap().route_dir.is_absolute());
    }
}
