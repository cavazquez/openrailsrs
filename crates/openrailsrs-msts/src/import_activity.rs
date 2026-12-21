//! Convert an MSTS Activity (`.act`) + Path (`.pat`) into an `openrailsrs` `scenario.toml`.

use std::collections::HashMap;
use std::path::Path;

use crate::native_route_cache::load_route_from_dir;
use openrailsrs_formats::{
    ActivityFile, ActivityObjectDef, PathFile, SoundRegionOverride, TrItemKind, TrackDbFile,
    TrackNodeKind, TrafficServiceDef,
};
use openrailsrs_scenarios::model::{
    GameplaySection, ObjectiveKind, OutputSection, RouteSection, ScenarioFile, ScenarioMeta,
    SimulationSection, SoundRegionDef, StopDef, SwitchDef, TrainEntryDef, TrainSection,
};

use crate::error::MstsError;
use crate::path_placement::{
    pat_waypoints_with_offset, placement_from_imported_route_with_consist, read_distance_down_path,
};

/// Parse an MSTS `.act` file (and the `.pat` it references) and produce a
/// `scenario.toml` TOML string compatible with `openrailsrs-scenarios`.
///
/// `route_dir` is used to resolve the `.pat` path found inside the `.act`.
pub fn import_activity(route_dir: &Path, act_path: &Path) -> Result<String, MstsError> {
    import_activity_with_track(route_dir, act_path, None)
}

/// Import activity using optional imported `track.toml` directory for route placement.
pub fn import_activity_with_track(
    route_dir: &Path,
    act_path: &Path,
    imported_route_dir: Option<&Path>,
) -> Result<String, MstsError> {
    let (toml, _, _) = import_activity_with_summary(route_dir, act_path, imported_route_dir)?;
    Ok(toml)
}

/// Same as `import_activity` but also returns the activity name and whether
/// `scenario.overlay.toml` was merged.
pub fn import_activity_with_summary(
    route_dir: &Path,
    act_path: &Path,
    imported_route_dir: Option<&Path>,
) -> Result<(String, String, bool), MstsError> {
    import_activity_with_length(route_dir, act_path, imported_route_dir, None)
}

/// Import a playable native activity using the chosen formation's length.
/// Open Rails places the rear traveller on TrackPDP[0]; our drive session uses
/// the head. Apply the conversion before merging the activity configuration.
pub fn import_activity_with_consist_length(
    route_dir: &Path,
    act_path: &Path,
    imported_route_dir: &Path,
    consist_length_m: f64,
) -> Result<String, MstsError> {
    if !consist_length_m.is_finite() || consist_length_m <= 0.0 {
        return Err(MstsError::msg(
            "Native formation length must be positive and finite",
        ));
    }
    let (text, _, _) = import_activity_with_length(
        route_dir,
        act_path,
        Some(imported_route_dir),
        Some(consist_length_m),
    )?;
    Ok(text)
}

fn import_activity_with_length(
    route_dir: &Path,
    act_path: &Path,
    imported_route_dir: Option<&Path>,
    consist_length_m: Option<f64>,
) -> Result<(String, String, bool), MstsError> {
    let activity = ActivityFile::from_path(act_path)?;
    import_activity_definition(
        route_dir,
        act_path,
        imported_route_dir,
        consist_length_m,
        activity,
    )
}

pub(crate) fn import_activity_definition(
    route_dir: &Path,
    act_path: &Path,
    imported_route_dir: Option<&Path>,
    consist_length_m: Option<f64>,
    activity: ActivityFile,
) -> Result<(String, String, bool), MstsError> {
    let pat_path = resolve_player_pat(route_dir, &activity);
    // A missing or unreadable player .pat is non-fatal: we proceed without
    // PAT-derived placement hints and rely on fallback node names.
    let path_file_opt = if pat_path.is_file() {
        Some(
            PathFile::from_path(&pat_path)
                .map_err(|e| MstsError::msg(format!("Native PAT {}: {e}", pat_path.display())))?,
        )
    } else {
        None
    };

    let service_id = service_id_for_player(&activity);
    // DistanceDownPath is OR service metadata — never a silent alias for spawn offset (#132).
    // TrackPDP world paths ignore it; non-world PAT may still walk an explicit offset.
    let start_offset_m = if path_file_opt.as_ref().is_some_and(|p| p.has_world_pdps()) {
        0.0
    } else {
        service_id
            .as_deref()
            .and_then(|id| read_distance_down_path(route_dir, id))
            .unwrap_or(0.0)
    };

    let (start_node, destination_node, route_switches, start_offset_m) =
        if let Some(track_dir) = imported_route_dir {
            match placement_from_imported_route_with_consist(
                track_dir,
                &pat_path,
                start_offset_m,
                consist_length_m,
            ) {
                Ok(hints) => (
                    hints.start,
                    hints.destination,
                    hints.switches,
                    hints.start_offset_m,
                ),
                Err(error) if path_file_opt.as_ref().is_some_and(|p| p.has_world_pdps()) => {
                    return Err(MstsError::msg(format!(
                        "Native player PAT {}: {error}",
                        pat_path.display()
                    )));
                }
                Err(_) => {
                    let (s, d, sw) = fallback_route_nodes(path_file_opt.as_ref());
                    (s, d, sw, start_offset_m)
                }
            }
        } else {
            let (s, d, sw) = fallback_route_nodes(path_file_opt.as_ref());
            (s, d, sw, 0.0)
        };

    let route_waypoints =
        if let (Some(track_dir), Some(path_file)) = (imported_route_dir, path_file_opt.as_ref()) {
            load_route_from_dir(track_dir)
                .ok()
                .and_then(|loaded| {
                    let mut graph = loaded.graph.clone();
                    for sw in &route_switches {
                        let pos = match sw.position {
                            openrailsrs_scenarios::model::SwitchPositionDef::Straight => {
                                openrailsrs_track::SwitchPosition::Straight
                            }
                            openrailsrs_scenarios::model::SwitchPositionDef::Diverging => {
                                openrailsrs_track::SwitchPosition::Diverging
                            }
                        };
                        let _ = graph.set_switch(&sw.node, pos);
                    }
                    pat_waypoints_with_offset(
                        &graph,
                        &loaded.msts_aliases,
                        path_file,
                        &start_node,
                        &destination_node,
                        start_offset_m,
                    )
                    .ok()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

    let start_offset_m = if imported_route_dir.is_some() {
        start_offset_m
    } else {
        0.0
    };

    // Use the consist path as-is; fall back to the player service `.srv` Train_Config name.
    let player_consist_str = resolve_player_consist(route_dir, &activity);

    // MSTS Duration is a menu estimate, not an activity failure timer. OR's
    // Activity runtime does not enforce it. Keep a separate bounded headless
    // execution horizon; explicit gameplay deadlines remain authoritative.
    let duration_s = 7200.0_f64.max(activity.duration_s * 3.0);

    let extra_trains = build_extra_trains(
        route_dir,
        &activity,
        &player_consist_str,
        imported_route_dir,
    )?;
    let stops = build_stops_from_objects(route_dir, &activity);
    let sound_regions = build_sound_regions(route_dir, &activity);

    let mut scenario = ScenarioFile {
        native_activity: None,
        scenario: ScenarioMeta {
            name: activity.name.clone(),
            description: format!(
                "Imported from MSTS activity: {}. Author's duration estimate: {} s (not a deadline).",
                act_path.display(),
                activity.duration_s
            ),
            start_time_s: if activity.start_time_s > 0.0 {
                Some(activity.start_time_s)
            } else {
                None
            },
            season: activity.season.as_ref().map(|s| s.to_ascii_lowercase()),
        },
        route: RouteSection {
            legs: vec![],
            electric_supply: None,
            path: ".".to_string(),
            start: start_node,
            destination: destination_node,
            start_offset_m: if start_offset_m > 0.0 {
                Some(start_offset_m)
            } else {
                None
            },
            stops,
            switches: route_switches,
            waypoints: route_waypoints,
            assume_signals_clear: false,
            edge_speed_limits: vec![],
        },
        train: TrainSection {
            rack: None,
            bogie_dynamics: vec![],
            freight: None,
            systems: vec![],
            platform_sides: vec![],
            announcements: Default::default(),
            presentation: vec![],
            vehicle_profiles: vec![],
            cab_equipment: vec![],
            power_load: Default::default(),
            electric_pickups: vec![],
            consist: player_consist_str,
            davis: None,
            max_capacity: None,
        },
        gameplay: GameplaySection {
            shunting: vec![],
            objective: ObjectiveKind::Arrive,
            time_limit_seconds: None,
            difficulty: openrailsrs_scenarios::model::Difficulty::Normal,
            penalty_per_second_late: 0.0,
        },
        simulation: SimulationSection {
            yard_operations: Default::default(),
            rail_operations: Default::default(),
            weather_track: None,
            native_physics: None,
            duration: duration_s,
            time_step: 1.0,
            seed: 42,
            driver_brake_full_scale_psi: None,
            brake_cylinder_full_scale_psi: None,
            // A native activity's speed posts inform the driver and TCS; they
            // do not silently cancel motive force through the legacy guard.
            legacy_power_cap: false,
            train_air_lap_hold: false,
            train_air_full_release_s: 3.0,
            brake_shoe_speed_factor: false,
            brake_skid_limit: false,
            multi_body: false,
            coupler_kind: String::new(),
            multi_body_scalar_coast_below_v_mps: None,
            orts_inherit_partial_run_up: false,
        },
        output: OutputSection {
            csv: "run.csv".to_string(),
            metadata: "run.json".to_string(),
        },
        extra_trains,
        sound_regions,
        validate: None,
    };

    if path_file_opt
        .as_ref()
        .is_some_and(|p| p.node_flags.iter().any(|f| f & 3 != 0))
    {
        let track_dir = imported_route_dir.ok_or_else(|| {
            MstsError::msg("Import track.toml before a reversing native activity")
        })?;
        let length = match consist_length_m {
            Some(length) => length,
            None => {
                let con = {
                    let name = Path::new(&scenario.train.consist)
                        .file_name()
                        .ok_or_else(|| MstsError::msg("Missing formation name"))?;
                    route_dir
                        .ancestors()
                        .take(4)
                        .find_map(|base| {
                            openrailsrs_formats::resolve_path_case_insensitive(
                                &base.join("TRAINS/CONSISTS").join(name),
                            )
                        })
                        .ok_or_else(|| {
                            MstsError::msg("The original formation is required for PAT reversals")
                        })?
                };
                let consist = openrailsrs_train::load_consist_with_asset_root(
                    &con,
                    openrailsrs_train::consist_asset_root(&con),
                )
                .map_err(|e| MstsError::msg(e.to_string()))?;
                consist.vehicle_lengths_m().iter().sum()
            }
        };
        let loaded = load_route_from_dir(track_dir).map_err(|e| MstsError::msg(e.to_string()))?;
        scenario.route.legs = crate::operational_path::operational_legs(
            &loaded.graph,
            &loaded.msts_aliases,
            &pat_path,
            length,
        )?;
        if let Some(first) = scenario.route.legs.first() {
            scenario.route.start.clone_from(&first.start);
            scenario.route.destination.clone_from(&first.destination);
            scenario.route.start_offset_m = Some(first.start_offset_m);
            scenario.route.switches.clone_from(&first.switches);
            scenario.route.waypoints.clear();
        }
    }

    if !activity.player_stops.is_empty() {
        let track_dir = imported_route_dir.ok_or_else(|| {
            MstsError::msg("Import track.toml before importing a native passenger timetable")
        })?;
        let tdb = load_first_tdb(route_dir).ok_or_else(|| {
            MstsError::msg("The passenger timetable requires its original track database")
        })?;
        let loaded = load_route_from_dir(track_dir).map_err(|e| MstsError::msg(e.to_string()))?;
        if scenario.route.legs.is_empty() {
            crate::native_timetable::apply(&activity, &tdb, &loaded.graph, &mut scenario.route)?;
        } else {
            crate::native_timetable::apply_legs(
                &activity,
                &tdb,
                &loaded.graph,
                &mut scenario.route,
            )?;
        }
    }

    crate::native_activity::apply(
        route_dir,
        act_path,
        &pat_path,
        imported_route_dir,
        &activity,
        &mut scenario,
    )?;
    let mut overlay_applied = false;
    if let Some(track_dir) = imported_route_dir {
        overlay_applied =
            openrailsrs_scenarios::apply_scenario_overlay_dir(&mut scenario, track_dir)
                .map_err(|e| MstsError::Msg(e.to_string()))?;
    }

    let toml = toml::to_string_pretty(&scenario)?;
    Ok((toml, activity.name, overlay_applied))
}

fn fallback_route_nodes(path_file: Option<&PathFile>) -> (String, String, Vec<SwitchDef>) {
    let start = path_file
        .and_then(|p| p.start_node())
        .map(|n| format!("n{n}"))
        .unwrap_or_else(|| "start".to_string());
    let destination = path_file
        .and_then(|p| p.end_node())
        .map(|n| format!("n{n}"))
        .unwrap_or_else(|| "end".to_string());
    (start, destination, Vec::new())
}

/// Convert every parseable `Service_Definition` into a `[[extra_trains]]` entry.
/// Missing native services are reported; original traffic is never silently dropped.
fn build_extra_trains(
    route_dir: &Path,
    activity: &ActivityFile,
    fallback_consist: &str,
    imported: Option<&Path>,
) -> Result<Vec<TrainEntryDef>, MstsError> {
    if activity.services.len() > 128 {
        return Err(MstsError::msg(
            "Native activity exceeds 128 traffic services",
        ));
    }
    let mut used_ids = std::collections::HashSet::new();
    activity
        .services
        .iter()
        .enumerate()
        .map(|(idx, svc)| {
            let mut service = build_one_extra_train(
                route_dir,
                svc,
                fallback_consist,
                idx,
                activity.start_time_s,
                imported,
            )
            .map_err(|e| MstsError::msg(format!("Native AI service {}: {e}", svc.name)))?;
            let base = sanitize_id(&svc.name);
            if !base.is_empty() && used_ids.insert(base.clone()) {
                service.id = base;
            } else {
                used_ids.insert(service.id.clone());
            }
            service.output_csv = format!("run_{}.csv", service.id);
            Ok(service)
        })
        .collect()
}
fn build_one_extra_train(
    route_dir: &Path,
    svc: &TrafficServiceDef,
    fallback_consist: &str,
    idx: usize,
    clock_start: f64,
    imported: Option<&Path>,
) -> Result<TrainEntryDef, MstsError> {
    let path = if svc.path_file.is_empty() {
        ActivityFile::path_from_service(route_dir, &svc.name)
            .ok_or_else(|| MstsError::msg("Missing original SRV/PathID"))?
    } else {
        svc.path_file.clone()
    };
    let pat_path = resolve_asset_path(route_dir, &path);
    let path_file = PathFile::from_path(&pat_path)?;
    let mut start = path_file
        .start_node()
        .map(|n| format!("n{n}"))
        .unwrap_or_else(|| "start".into());
    let mut destination = path_file
        .end_node()
        .map(|n| format!("n{n}"))
        .unwrap_or_else(|| "end".into());
    let mut consist = svc
        .consist
        .as_deref()
        .map(sanitize_path)
        .or_else(|| {
            ActivityFile::train_config_from_service(route_dir, &svc.name)
                .map(|n| format!("consists/{n}.con"))
        })
        .unwrap_or_else(|| fallback_consist.into());
    let mut switches = Vec::new();
    let mut waypoints = Vec::new();
    let mut start_offset_m = 0.;
    let mut stops = Vec::new();
    let mut legs = Vec::new();
    if let Some(imported) = imported {
        let filename = Path::new(&consist)
            .file_name()
            .ok_or_else(|| MstsError::msg("Invalid consist name"))?;
        let con = route_dir
            .ancestors()
            .take(4)
            .find_map(|root| {
                openrailsrs_formats::resolve_path_case_insensitive(
                    &root.join("TRAINS/CONSISTS").join(filename),
                )
            })
            .or_else(|| {
                openrailsrs_formats::resolve_path_case_insensitive(&route_dir.join(&consist))
            })
            .ok_or_else(|| MstsError::msg(format!("Missing original formation {consist}")))?;
        let formation = openrailsrs_train::load_consist_with_asset_root(
            &con,
            openrailsrs_train::consist_asset_root(&con),
        )
        .map_err(|e| MstsError::msg(e.to_string()))?;
        let length = formation
            .vehicles
            .iter()
            .map(|v| match v {
                openrailsrs_train::Vehicle::Loco(l) => l.length_m,
                openrailsrs_train::Vehicle::Wagon(w) => w.length_m,
            })
            .sum();
        let hints =
            placement_from_imported_route_with_consist(imported, &pat_path, 0., Some(length))?;
        start = hints.start;
        destination = hints.destination;
        switches = hints.switches;
        start_offset_m = hints.start_offset_m;
        let loaded = load_route_from_dir(imported).map_err(|e| MstsError::msg(e.to_string()))?;
        let mut graph = loaded.graph.clone();
        for sw in &switches {
            graph
                .set_switch(
                    &sw.node,
                    match sw.position {
                        openrailsrs_scenarios::model::SwitchPositionDef::Straight => {
                            openrailsrs_track::SwitchPosition::Straight
                        }
                        openrailsrs_scenarios::model::SwitchPositionDef::Diverging => {
                            openrailsrs_track::SwitchPosition::Diverging
                        }
                    },
                )
                .map_err(|e| MstsError::msg(e.to_string()))?;
        }
        if path_file.node_flags.iter().any(|f| f & 3 != 0) {
            legs = crate::operational_path::operational_legs(
                &graph,
                &loaded.msts_aliases,
                &pat_path,
                length,
            )?;
        }
        if let Some(first) = legs.first() {
            start.clone_from(&first.start);
            destination.clone_from(&first.destination);
            start_offset_m = first.start_offset_m;
            switches.clone_from(&first.switches);
        } else {
            waypoints = pat_waypoints_with_offset(
                &graph,
                &loaded.msts_aliases,
                &path_file,
                &start,
                &destination,
                start_offset_m,
            )?;
            // Keep the authored directed vectors, rather than re-running
            // node-only BFS later with a different/default switch layout.
            let edges = crate::path_placement::native_waypoint_edges_for_pat(
                &graph,
                &loaded.msts_aliases,
                &pat_path,
                &path_file,
                &waypoints,
            )?;
            if edges.is_empty() {
                return Err(MstsError::msg("Native AI PAT has no directed vectors"));
            }
            let end_chainage_m = crate::path_placement::native_terminal_chainage(
                &graph,
                &loaded.msts_aliases,
                &pat_path,
                &path_file,
                &edges,
            )?;
            destination = graph.edge(edges.last().unwrap()).unwrap().to.0.clone();
            switches = crate::path_placement::switches_for_edges(&graph, &edges);
            legs.push(openrailsrs_scenarios::model::RouteLeg {
                start: start.clone(),
                destination: destination.clone(),
                edges,
                start_offset_m,
                end_chainage_m,
                reversed: false,
                wait_s: 0.,
                stops: vec![],
                switches: switches.clone(),
                operations: vec![],
                service_id: None,
                not_before_s: None,
            });
            waypoints.clear();
        }
        if !svc.stops.is_empty() {
            let tdb = load_first_tdb(route_dir)
                .ok_or_else(|| MstsError::msg("Traffic timetable requires original TDB"))?;
            let native = ActivityFile {
                start_time_s: svc.start_time_s,
                player_stops: svc.stops.clone(),
                ..Default::default()
            };
            let mut route = openrailsrs_scenarios::model::RouteSection {
                start: start.clone(),
                destination: destination.clone(),
                switches: switches.clone(),
                waypoints: waypoints.clone(),
                start_offset_m: Some(start_offset_m),
                legs: legs.clone(),
                electric_supply: None,
                path: ".".into(),
                stops: Vec::new(),
                assume_signals_clear: false,
                edge_speed_limits: Vec::new(),
            };
            crate::native_timetable::apply_traffic(&native, &tdb, &graph, &mut route)?;
            start = route.start;
            destination = route.destination;
            switches = route.switches;
            waypoints = route.waypoints;
            stops = route.stops;
            legs = route.legs;
        }
        consist = con.to_string_lossy().into_owned();
    }
    let raw_id = sanitize_id(&svc.name);
    let id = format!(
        "{}-{}",
        if raw_id.is_empty() {
            "service"
        } else {
            &raw_id
        },
        idx + 1
    );
    Ok(TrainEntryDef {
        rack: None,
        bogie_dynamics: vec![],
        // Metadata-only imports do not load stock. A runnable import has
        // already resolved its original CON above and must retain real UIDs.
        activity_uids: imported
            .and(svc.uid)
            .map(|uid| crate::native_activity::service_uids(route_dir, &consist, uid))
            .transpose()?
            .unwrap_or_default(),
        legs,
        presentation: vec![],
        cab_equipment: vec![],
        parked: false,
        pre_roll_s: (-native_service_delay(svc.start_time_s, clock_start)).max(0.),
        relative_stop_times: true,
        freight: None,
        systems: vec![],
        electric_pickups: vec![],
        id: id.clone(),
        consist,
        start,
        destination,
        start_time_s: native_service_delay(svc.start_time_s, clock_start).max(0.),
        waypoints,
        start_offset_m,
        stops,
        davis: None,
        switches,
        output_csv: format!("run_{id}.csv"),
    })
}

fn native_service_delay(service: f64, activity: f64) -> f64 {
    (service - activity + 43200.).rem_euclid(86400.) - 43200.
}

/// Build a TOML-friendly identifier from an arbitrary service name.
fn sanitize_id(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    mapped.trim_matches('_').to_string()
}

/// Resolve the player `.pat` from `Player_Path`, `PathID`, or `Player_Service_Definition`.
fn resolve_player_pat(route_dir: &Path, activity: &ActivityFile) -> std::path::PathBuf {
    if !activity.player_path.trim().is_empty() {
        return resolve_asset_path(route_dir, &activity.player_path);
    }
    if let Some(id) = service_id_for_player(activity) {
        return resolve_asset_path(route_dir, &format!("PATHS/{id}.pat"));
    }
    route_dir.to_path_buf()
}

/// Player consist path, or the original `consists/<Train_Config>.con` filename.
fn resolve_player_consist(route_dir: &Path, activity: &ActivityFile) -> String {
    let direct = sanitize_path(&activity.player_consist);
    if !direct.is_empty() {
        return direct;
    }
    if let Some(name) = train_config_from_service(route_dir, activity) {
        // Train_Config is an author filename, not an internal service ID.
        // Zig Zag's tutorial#6_player_train must retain its # and spaces.
        return format!("consists/{}.con", sanitize_path(&name));
    }
    String::new()
}

fn service_id_for_player(activity: &ActivityFile) -> Option<String> {
    if let Some(id) = &activity.player_service_id
        && !id.trim().is_empty()
    {
        return Some(id.trim().to_string());
    }
    let path = activity.player_path.trim();
    if path.is_empty() {
        return None;
    }
    let normalized = path.replace('\\', "/");
    let stem = normalized
        .strip_prefix("PATHS/")
        .or_else(|| normalized.strip_prefix("paths/"))
        .unwrap_or(normalized.as_str());
    let stem = stem.strip_suffix(".pat").unwrap_or(stem);
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

fn train_config_from_service(route_dir: &Path, activity: &ActivityFile) -> Option<String> {
    let id = service_id_for_player(activity)?;
    ActivityFile::train_config_from_service(route_dir, &id)
}

/// Resolve an asset path that may use Windows backslashes and may be relative
/// to `route_dir`.
///
/// On case-sensitive file systems (Linux), MSTS content often uses Windows
/// casing that does not match the on-disk names (e.g. `.pat` vs `.PAT`).
/// After building the canonical path, this function falls back to a
/// case-insensitive directory scan when the exact path does not exist.
fn resolve_asset_path(base: &Path, asset: &str) -> std::path::PathBuf {
    let normalized = asset.trim().replace('\\', "/");
    let candidate = base.join(&normalized);
    if candidate.exists() {
        return candidate;
    }
    openrailsrs_formats::encoding::resolve_path_case_insensitive(&candidate).unwrap_or(candidate)
}

/// Strip leading path separators and replace backslashes to make the consist
/// path suitable as a TOML string.
fn sanitize_path(s: &str) -> String {
    s.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
}

/// Try to map every `ActivityObject` to a `[[route.stops]]` entry by resolving
/// the `TrItemId` to one of the endpoint nodes of its parent vector node.
///
/// If no `.tdb` is found in `route_dir`, or the item cannot be resolved, the
/// object is silently skipped (the user can edit `scenario.toml` manually).
fn build_stops_from_objects(route_dir: &Path, activity: &ActivityFile) -> Vec<StopDef> {
    if activity.activity_objects.is_empty() {
        return Vec::new();
    }
    let Some(tdb) = load_first_tdb(route_dir) else {
        return Vec::new();
    };

    let item_to_node = build_item_to_endpoint(&tdb);

    let mut out = Vec::new();
    let mut next_arrive = 600.0_f64;
    for (idx, obj) in activity.activity_objects.iter().enumerate() {
        let Some(node_id) = item_to_node.get(&obj.item_id) else {
            continue;
        };
        let arrive = next_arrive + (idx as f64) * 300.0;
        let depart = arrive + 60.0;
        out.push(stop_from_object(obj, node_id, arrive, depart));
        next_arrive = depart + 240.0;
    }
    out
}

fn stop_from_object(obj: &ActivityObjectDef, node_id: &str, arrive: f64, depart: f64) -> StopDef {
    let (passengers_on, passengers_off) =
        if obj.kind.eq_ignore_ascii_case("DropOffWagon") || obj.kind.eq_ignore_ascii_case("Drop") {
            (0u32, obj.workers)
        } else {
            (obj.workers, 0u32)
        };
    StopDef {
        name: None,
        offset_m: 0.0,
        node: node_id.to_string(),
        arrive_s: arrive,
        depart_s: depart,
        dwell_s: 60.0,
        passengers_on,
        passengers_off,
    }
}

/// Default radius applied to TDB sound sources that lack an activity override.
const DEFAULT_SOUND_REGION_RADIUS_M: f64 = 50.0;
/// Default base volume for ambient regions (matches a quiet idle layer).
const DEFAULT_SOUND_REGION_VOLUME: f32 = 0.4;

/// Combine `TDB SoundSourceItem`s with any `.act` overrides into the
/// `[[sound_regions]]` section of `scenario.toml`.
///
/// Items whose parent vector node never produced an edge (orphan refs) are
/// silently skipped, mirroring `build_stops_from_objects`.
fn build_sound_regions(route_dir: &Path, activity: &ActivityFile) -> Vec<SoundRegionDef> {
    let Some(tdb) = load_first_tdb(route_dir) else {
        return Vec::new();
    };

    let item_to_edge = build_item_to_edge(&tdb);
    let mut regions: Vec<SoundRegionDef> = Vec::new();

    for it in &tdb.items {
        if !matches!(it.kind, TrItemKind::SoundSource { .. }) {
            continue;
        }
        let Some(edge_id) = item_to_edge.get(&it.id) else {
            continue;
        };
        regions.push(SoundRegionDef {
            id: format!("sr{}", it.id),
            edge_id: edge_id.clone(),
            position_m: it.distance_m,
            radius_m: DEFAULT_SOUND_REGION_RADIUS_M,
            kind: "ambient".to_string(),
            base_volume: DEFAULT_SOUND_REGION_VOLUME,
        });
    }

    apply_sound_region_overrides(&mut regions, &activity.sound_regions);

    regions
}

/// Apply per-`TrItemId` activity overrides on top of TDB-defined sound regions.
fn apply_sound_region_overrides(regions: &mut [SoundRegionDef], overrides: &[SoundRegionOverride]) {
    if overrides.is_empty() {
        return;
    }
    for ov in overrides {
        let target_id = format!("sr{}", ov.tr_item_id);
        for region in regions.iter_mut() {
            if region.id != target_id {
                continue;
            }
            if !ov.kind.is_empty() {
                region.kind = ov.kind.to_ascii_lowercase();
            }
            if ov.volume > 0.0 {
                region.base_volume = ov.volume.clamp(0.0, 1.0) as f32;
            }
            if let Some(r) = ov.radius_m
                && r > 0.0
            {
                region.radius_m = r;
            }
        }
    }
}

/// Build a `TrItemId → "e{vector_node_id}"` map by replicating the edge id
/// scheme used by `import_route::convert_tdb_to_toml`.
fn build_item_to_edge(tdb: &TrackDbFile) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    for node in &tdb.nodes {
        let TrackNodeKind::Vector { item_ids, .. } = &node.kind else {
            continue;
        };
        let edge_id = format!("e{}", node.id);
        for item_id in item_ids {
            out.insert(*item_id, edge_id.clone());
        }
    }
    out
}

fn load_first_tdb(route_dir: &Path) -> Option<TrackDbFile> {
    let read = std::fs::read_dir(route_dir).ok()?;
    for entry in read {
        let Ok(e) = entry else { continue };
        let p = e.path();
        if p.extension()
            .map(|x| x.eq_ignore_ascii_case("tdb"))
            .unwrap_or(false)
        {
            return TrackDbFile::from_path(&p).ok();
        }
    }
    None
}

/// Build a `TrItemId → "n{end_node_id}"` map by walking every vector node and
/// projecting each referenced item onto the nearest endpoint pin.
fn build_item_to_endpoint(tdb: &TrackDbFile) -> HashMap<u32, String> {
    let mut item_distance: HashMap<u32, f64> = HashMap::new();
    for it in &tdb.items {
        item_distance.insert(it.id, it.distance_m);
    }

    let mut out = HashMap::new();
    for node in &tdb.nodes {
        let TrackNodeKind::Vector {
            length_m,
            pins,
            item_ids,
            ..
        } = &node.kind
        else {
            continue;
        };
        for item_id in item_ids {
            let dist = item_distance.get(item_id).copied().unwrap_or(0.0);
            let pin = if dist < length_m / 2.0 {
                pins.0
            } else {
                pins.1
            };
            out.insert(*item_id, format!("n{pin}"));
        }
    }
    out
}

#[cfg(test)]
mod original_filename_tests {
    use super::*;

    #[test]
    fn native_activity_keeps_speed_posts_out_of_the_legacy_power_guard() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let text = import_activity(&root, &root.join("minimal.act")).unwrap();
        let scenario: ScenarioFile = toml::from_str(&text).unwrap();
        assert!(!scenario.simulation.legacy_power_cap);
        // The path and switches remain the author's operational constraints;
        // only a driver/TCS command can request a speed-related power cut.
        assert_eq!(scenario.route.start, "n1");
        assert_eq!(scenario.route.destination, "n3");
    }

    #[test]
    fn metadata_only_traffic_defers_stock_but_runnable_requires_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/with_traffic");
        let activity = ActivityFile::from_path(root.join("traffic.act")).unwrap();
        let service = &activity.services[0];
        assert!(
            service.uid.is_some(),
            "fixture must exercise native identities"
        );
        let metadata = build_one_extra_train(&root, service, "consists/test.con", 0, 28800., None)
            .expect("metadata import does not load original stock");
        assert!(
            metadata.activity_uids.is_empty(),
            "do not invent original vehicle UIDs"
        );
        assert_eq!(metadata.consist, "consists/test.con");
        let cache = tempfile::tempdir().unwrap();
        let error = build_one_extra_train(
            &root,
            service,
            "consists/test.con",
            0,
            28800.,
            Some(cache.path()),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("Missing original formation"), "{error}");
    }

    #[test]
    fn service_formation_keeps_author_hash_and_spaces() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("SERVICES")).unwrap();
        std::fs::write(
            root.path().join("SERVICES/tutorial#6.srv"),
            "Service_Definition ( Train_Config ( \"Tutorial#6 Player Train\" ) )",
        )
        .unwrap();
        let ast = openrailsrs_formats::parse_activity_text("Tr_Activity ( Tr_Activity_File ( Player_Service_Definition ( tutorial#6 UiD ( 0 ) ) ) )").unwrap();
        let activity = ActivityFile::from_ast(&ast).unwrap();
        assert_eq!(
            resolve_player_consist(root.path(), &activity),
            "consists/Tutorial#6 Player Train.con"
        );
        assert_eq!(
            sanitize_id("Tutorial#6 Player Train"),
            "tutorial_6_player_train"
        );
    }
}
