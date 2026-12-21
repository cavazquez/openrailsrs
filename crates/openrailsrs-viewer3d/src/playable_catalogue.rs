//! Discover playable services off the render thread using the real launch checks.
//! Keep rejected services in the installation inventory, outside the game picker.
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver},
};

#[derive(Debug, Default)]
pub(super) struct PlayableCatalogue {
    replies: Option<Mutex<Receiver<(usize, Result<openrailsrs_train::ConsistAudit, String>)>>>,
    cancelled: Arc<AtomicU64>,
    pub results: HashMap<usize, Result<openrailsrs_train::ConsistAudit, String>>,
    remaining: usize,
    pub revision: u64,
    error: Option<String>,
}

impl Drop for PlayableCatalogue {
    fn drop(&mut self) {
        self.cancelled.fetch_add(1, Ordering::Relaxed);
    }
}

impl PlayableCatalogue {
    pub fn start(services: Vec<ServiceChoice>, consists: Vec<PathBuf>, data_dir: PathBuf) -> Self {
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicU64::new(1));
        let stop = cancelled.clone();
        let remaining = services.len();
        let spawned = std::thread::Builder::new()
            .name("menu-playable-services".into())
            .spawn(move || {
                let mut auditors =
                    HashMap::<Vec<PathBuf>, openrailsrs_train::ConsistAuditor>::new();
                let mut services: Vec<_> = services.into_iter().enumerate().collect();
                // Reject incomplete scenery promptly, then offer complete
                // landscapes before the explicitly labelled track-only labs.
                services.sort_by_key(|(_, s)| {
                    (
                        s.content.blocking_reason().is_none(),
                        !(s.content.world && s.content.terrain),
                    )
                });
                for (index, choice) in services {
                    if stop.load(Ordering::Relaxed) != 1 {
                        break;
                    }
                    let _scope = openrailsrs_formats::cancellation::Scope::new(stop.clone(), 1);
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        check_service(choice, &consists, &data_dir, &stop, &mut auditors)
                    }))
                    .unwrap_or_else(|_| Err("No se pudo comprobar el servicio".into()));
                    if sender.send((index, result)).is_err() {
                        break;
                    }
                }
            });
        Self {
            replies: Some(Mutex::new(receiver)),
            cancelled,
            remaining,
            error: spawned
                .err()
                .map(|e| format!("No se pudo revisar el catálogo: {e}")),
            results: HashMap::new(),
            revision: 0,
        }
    }

    pub fn pending(&self) -> bool {
        self.remaining > 0 && self.error.is_none()
    }

    pub fn ready(&self, index: usize) -> Option<&openrailsrs_train::ConsistAudit> {
        self.results.get(&index)?.as_ref().ok()
    }

    pub fn poll(&mut self) -> bool {
        let Some(receiver) = &self.replies else {
            return false;
        };
        let receiver = receiver.lock().unwrap();
        let mut changed = false;
        loop {
            match receiver.try_recv() {
                Ok((index, result)) => {
                    self.results.insert(index, result);
                    self.remaining = self.remaining.saturating_sub(1);
                    self.revision += 1;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.remaining > 0 && self.error.is_none() {
                        self.error = Some("La revisión del catálogo se interrumpió".into());
                        self.revision += 1;
                        changed = true;
                    }
                    break;
                }
            }
        }
        changed
    }

    pub fn status(&self) -> String {
        if let Some(error) = &self.error {
            error.clone()
        } else if self.pending() {
            "Buscando escenarios con trenes disponibles…".into()
        } else {
            "No hay escenarios con un tren disponible para jugar. Completá o importá contenido desde Biblioteca.".into()
        }
    }
}

fn check_service(
    mut choice: ServiceChoice,
    consists: &[PathBuf],
    data_dir: &Path,
    cancelled: &AtomicU64,
    auditors: &mut HashMap<Vec<PathBuf>, openrailsrs_train::ConsistAuditor>,
) -> Result<openrailsrs_train::ConsistAudit, String> {
    choice.inspect_content();
    if let Some(reason) = choice.content.blocking_reason() {
        return Err(reason);
    }
    crate::content_package::check_dependencies(&choice.source)?;
    let setup = service_setup(&choice, data_dir);
    let roots = trainset_roots(&choice);
    let auditor = auditors
        .entry(roots.clone())
        .or_insert_with(|| openrailsrs_train::ConsistAuditor::new(roots));
    let mut paths = setup.consists;
    for path in consists {
        if !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    let mut reason = "No hay formaciones instaladas para este servicio".to_string();
    for (index, path) in paths.into_iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) != 1 {
            return Err("Revisión cancelada".into());
        }
        let audit = auditor.inspect(&path);
        let result = if audit.player_ready() {
            LaunchSelection {
                choice: choice.clone(),
                consist: Some(path),
                selected_audit: Some(audit.clone()),
                path: None,
                path_label: "Recorrido del servicio".into(),
                start_time_s: setup.start_time_s,
                season: setup.season,
                auditor: auditor.clone(),
            }
            .validate(data_dir)
        } else {
            Err(audit.label())
        };
        match result {
            Ok(()) => return Ok(audit),
            Err(error) if index == 0 => reason = error,
            Err(_) => (),
        }
    }
    Err(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn project() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }

    fn choice(directory: &Path, consist: &Path) -> ServiceChoice {
        let project = project();
        let mut scenario =
            load_scenario(project.join("examples/player_lab/scenario.toml")).unwrap();
        let route_dir = project.join("examples/player_lab/route");
        scenario.route.path = route_dir.to_string_lossy().into_owned();
        scenario.train.consist = consist.to_string_lossy().into_owned();
        let source = directory.join("scenario.toml");
        std::fs::write(&source, toml::to_string(&scenario).unwrap()).unwrap();
        std::fs::write(
            directory.join("player-content.json"),
            r#"{"version":1,"kind":"laboratory"}"#,
        )
        .unwrap();
        ServiceChoice {
            name: "Playable catalogue regression".into(),
            source,
            route_dir,
            scenery_root: None,
            native_activity: false,
            native_timetable: None,
            edition: None,
            content: Default::default(),
        }
    }

    fn finish(catalogue: &mut PlayableCatalogue) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while catalogue.pending() {
            assert!(Instant::now() < deadline, "catalogue did not finish");
            catalogue.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(catalogue.error.is_none(), "{:?}", catalogue.error);
    }

    #[test]
    fn services_require_a_complete_train_and_accept_an_installed_alternative() {
        let temp = tempfile::tempdir().unwrap();
        let valid = project().join("examples/player_lab/consists/lab.con");
        let choice = choice(temp.path(), &temp.path().join("missing.con"));
        let mut without =
            PlayableCatalogue::start(vec![choice.clone()], vec![], temp.path().into());
        assert!(without.ready(0).is_none()); // pending entries cannot enter the picker
        finish(&mut without);
        assert!(without.results[&0].is_err());
        let mut installed =
            PlayableCatalogue::start(vec![choice], vec![valid.clone()], temp.path().into());
        finish(&mut installed);
        assert_eq!(installed.ready(0).unwrap().path, valid);
        assert!(!temp.path().join("launch.toml").exists());
    }

    #[test]
    fn a_valid_train_does_not_make_missing_scenery_or_ai_playable() {
        let temp = tempfile::tempdir().unwrap();
        let valid = project().join("examples/player_lab/consists/lab.con");
        let mut choice = choice(temp.path(), &valid);
        let bare_route = temp.path().join("route");
        std::fs::create_dir(&bare_route).unwrap();
        std::fs::copy(
            choice.route_dir.join("track.toml"),
            bare_route.join("track.toml"),
        )
        .unwrap();
        choice.route_dir = bare_route;
        let mut scenario = load_scenario(&choice.source).unwrap();
        scenario.route.path = choice.route_dir.to_string_lossy().into_owned();
        std::fs::write(&choice.source, toml::to_string(&scenario).unwrap()).unwrap();
        std::fs::remove_file(temp.path().join("player-content.json")).unwrap();
        let mut scenery = PlayableCatalogue::start(
            vec![choice.clone()],
            vec![valid.clone()],
            temp.path().into(),
        );
        finish(&mut scenery);
        assert!(
            scenery.results[&0]
                .as_ref()
                .unwrap_err()
                .contains("paisaje")
        );
        std::fs::write(
            temp.path().join("player-content.json"),
            r#"{"version":1,"kind":"laboratory"}"#,
        )
        .unwrap();
        let mut scenario = load_scenario(&choice.source).unwrap();
        let mut ai = load_scenario(project().join("examples/traffic_passing/scenario_meet.toml"))
            .unwrap()
            .extra_trains
            .remove(0);
        ai.consist = "missing-ai.con".into();
        ai.start = "yard_b".into();
        ai.destination = "yard_a".into();
        ai.waypoints.clear();
        scenario.extra_trains.push(ai);
        std::fs::write(&choice.source, toml::to_string(&scenario).unwrap()).unwrap();
        let mut traffic = PlayableCatalogue::start(vec![choice], vec![valid], temp.path().into());
        finish(&mut traffic);
        assert!(
            traffic.results[&0]
                .as_ref()
                .unwrap_err()
                .contains("express")
        );
    }

    #[test]
    fn electric_only_stock_without_supply_cannot_make_a_service_visible() {
        let temp = tempfile::tempdir().unwrap();
        let valid = project().join("examples/electric_supply/consists/two_pantographs.con");
        let choice = choice(temp.path(), &valid);
        let mut catalogue = PlayableCatalogue::start(vec![choice], vec![valid], temp.path().into());
        finish(&mut catalogue);
        assert!(
            catalogue.results[&0]
                .as_ref()
                .unwrap_err()
                .contains("sin alimentación")
        );
    }

    #[test]
    fn a_zero_based_collector_override_keeps_a_compatible_electric_service_playable() {
        let temp = tempfile::tempdir().unwrap();
        let valid = project().join("examples/electric_supply/consists/two_pantographs.con");
        let choice = choice(temp.path(), &valid);
        let mut scenario = load_scenario(&choice.source).unwrap();
        let mut original =
            load_scenario(project().join("examples/electric_supply/scenario_third_rail.toml"))
                .unwrap();
        let mut supply = original.route.electric_supply.take().unwrap();
        supply.sections.clear();
        scenario.route.electric_supply = Some(supply);
        scenario.train.electric_pickups = original.train.electric_pickups;
        scenario.train.presentation.clear();
        scenario.train.cab_equipment.clear();
        scenario.train.systems.clear();
        std::fs::write(&choice.source, toml::to_string(&scenario).unwrap()).unwrap();
        let mut catalogue = PlayableCatalogue::start(vec![choice], vec![valid], temp.path().into());
        finish(&mut catalogue);
        assert!(catalogue.ready(0).is_some(), "{:?}", catalogue.results);
    }

    #[test]
    fn completing_stock_and_reauditing_restores_the_service_and_selected_train() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("examples/repaired");
        std::fs::create_dir_all(folder.join("consists")).unwrap();
        let missing = folder.join("consists/repaired.con");
        choice(&folder, &missing);
        let mut menu = PlayerLaunchMenu::discover(temp.path(), None);
        menu.test_wait_for_catalogue();
        let deadline = Instant::now() + Duration::from_secs(30);
        while menu.selected_audit_pending() {
            assert!(Instant::now() < deadline);
            menu.poll_consist_audits();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!menu.route_playable(0));
        assert!(!menu.consist_audits[&missing].player_ready());
        let vehicles = project().join("examples/player_lab/vehicles");
        let text = std::fs::read_to_string(project().join("examples/player_lab/consists/lab.con"))
            .unwrap()
            .replace("vehicles/", &format!("{}/", vehicles.display()));
        std::fs::write(&missing, text).unwrap();
        menu.start_time_s = 12345.0;
        menu.season = 3;
        menu.reaudit_selected().unwrap();
        while menu.catalogue_pending() || menu.reaudit_pending() || menu.selected_audit_pending() {
            assert!(Instant::now() < deadline, "{}", menu.status);
            menu.poll_consist_audits();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(menu.route_playable(0));
        assert_eq!(menu.consists[menu.consist], missing);
        assert!(menu.consist_audits[&missing].player_ready());
        assert_eq!(menu.start_time_s, 12345.0);
        assert_eq!(menu.season, 3);
        menu.prepare_in(temp.path()).unwrap();
    }

    #[test]
    #[ignore = "requires an installed bundle in OPENRAILSRS_TEST_BUNDLE"]
    fn a_pristine_installed_bundle_offers_only_launchable_services() {
        let root =
            std::env::var("OPENRAILSRS_TEST_BUNDLE").expect("installed bundle resource root");
        let temp = tempfile::tempdir().unwrap();
        let services = discover_example_services(Path::new(&root), None);
        let mut consists = Vec::new();
        for service in &services {
            let setup = service_setup(service, temp.path());
            for path in setup.consists {
                if let Some(parent) = path.parent() {
                    for path in files_with_extension(parent, "con") {
                        if !consists.contains(&path) {
                            consists.push(path);
                        }
                    }
                }
            }
        }
        let mut catalogue =
            PlayableCatalogue::start(services.clone(), consists, temp.path().into());
        finish(&mut catalogue);
        let mut playable = 0;
        for (index, service) in services.iter().enumerate() {
            if let Some(audit) = catalogue.ready(index) {
                let setup = service_setup(service, temp.path());
                LaunchSelection {
                    choice: service.clone(),
                    consist: Some(audit.path.clone()),
                    selected_audit: Some(audit.clone()),
                    path: None,
                    path_label: String::new(),
                    start_time_s: setup.start_time_s,
                    season: setup.season,
                    auditor: openrailsrs_train::ConsistAuditor::new(trainset_roots(service)),
                }
                .validate(temp.path())
                .unwrap();
                println!(
                    "PLAYABLE {} · {}",
                    service.source.display(),
                    audit.path.display()
                );
                playable += 1;
            } else {
                println!(
                    "HIDDEN {} · {}",
                    service.source.display(),
                    catalogue.results[&index].as_ref().unwrap_err()
                );
            }
        }
        assert!(playable > 0, "a clean Snap must include a playable service");
        println!("CATALOGUE {playable}/{} playable", services.len());
        let mut menu = PlayerLaunchMenu::discover(Path::new(&root), None);
        menu.test_wait_for_catalogue();
        assert!(menu.service_playable(menu.service));
        if menu.services.iter().enumerate().any(|(i, _)| {
            menu.service_playable(i) && menu.default_trip_quality(i) == (false, false)
        }) {
            assert_eq!(
                menu.default_trip_quality(menu.service),
                (false, false),
                "prefer a modelled train and a ready landscape on a clean install"
            );
        }
        let initial_launch = menu
            .prepare_in(temp.path())
            .expect("the initial selected train must launch");
        let initial_selection = menu.catalogue_report();
        if let Ok(path) = std::env::var("OPENRAILSRS_TEST_CATALOGUE_REPORT") {
            std::fs::copy(
                &initial_launch.path,
                Path::new(&path).with_file_name("initial-launch.toml"),
            )
            .unwrap();
        }
        for route in 0..menu.routes.len() {
            if !menu.route_playable(route) {
                continue;
            }
            menu.cycle_route(route as i32 - menu.route as i32);
            assert!(!menu.service_indices().is_empty());
            for service in menu.service_indices() {
                menu.service = service;
                menu.refresh_choices();
                assert!(menu.consist_audits[&menu.consists[menu.consist]].player_ready());
                menu.prepare_in(temp.path())
                    .expect("every selectable service must launch with its selected train");
            }
        }
        if let Ok(path) = std::env::var("OPENRAILSRS_TEST_CATALOGUE_REPORT") {
            let mut report = menu.catalogue_report();
            report["initial_selection"] = initial_selection;
            report["initial_scenery_root"] = serde_json::json!(initial_launch.route_root);
            std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        }
    }
}
