use std::path::Path;

use openrailsrs_formats::{ActivityFile, PathFile, TrItemKind, TrackDbFile};
use openrailsrs_msts::{import_activity, import_route, import_route_with_activity};

// ── Helpers ───────────────────────────────────────────────────────────────────

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

// ── Parser unit tests ─────────────────────────────────────────────────────────

#[test]
fn parse_minimal_tdb() {
    let tdb =
        TrackDbFile::from_path(fixtures_dir().join("minimal.tdb")).expect("parse minimal.tdb");

    // 3 TrackNode entries: node 1 (End), 2 (Vector), 3 (End).
    assert_eq!(
        tdb.nodes.len(),
        3,
        "expected 3 nodes, got {}",
        tdb.nodes.len()
    );

    let ids: Vec<u32> = tdb.nodes.iter().map(|n| n.id).collect();
    assert!(ids.contains(&1), "node 1 missing");
    assert!(ids.contains(&2), "node 2 missing");
    assert!(ids.contains(&3), "node 3 missing");

    // Node 2 should be a Vector with length 1000 m.
    let n2 = tdb.nodes.iter().find(|n| n.id == 2).unwrap();
    match &n2.kind {
        openrailsrs_formats::TrackNodeKind::Vector { length_m, .. } => {
            assert!(
                (*length_m - 1000.0).abs() < 1.0,
                "expected ~1000 m, got {length_m}"
            );
        }
        other => panic!("node 2 should be Vector, got {other:?}"),
    }
}

#[test]
fn parse_native_tdb_vector_geometry() {
    let tdb = TrackDbFile::from_path(fixtures_dir().join("native_msts.tdb"))
        .expect("parse native_msts.tdb");
    let n2 = tdb.nodes.iter().find(|n| n.id == 2).expect("node 2");
    match &n2.kind {
        openrailsrs_formats::TrackNodeKind::Vector {
            length_m, geometry, ..
        } => {
            assert!(
                (*length_m - 25.0).abs() < 1e-6,
                "single-section native vector should use fallback length until tsection.dat is consulted, got {length_m}"
            );
            let geometry = geometry.expect("native vector geometry");
            assert_eq!(geometry.start.tile_x, -6079);
            assert_eq!(geometry.start.tile_z, 14925);
            assert!((geometry.start.x - 663.423).abs() < 1e-3);
            assert!((geometry.start.y - 37.2162).abs() < 1e-4);
            assert!((geometry.start.z - 824.8589).abs() < 1e-4);
            assert_eq!(geometry.end, geometry.start);
        }
        other => panic!("node 2 should be Vector, got {other:?}"),
    }
}

#[test]
fn parse_minimal_pat() {
    let pat = PathFile::from_path(fixtures_dir().join("minimal.pat")).expect("parse minimal.pat");

    assert_eq!(pat.name, "TestPath");
    assert_eq!(pat.pdps.len(), 2);
    assert_eq!(pat.start_node(), Some(1));
    assert_eq!(pat.end_node(), Some(3));
}

// ── Import tests ──────────────────────────────────────────────────────────────

#[test]
fn import_route_produces_valid_toml() {
    let toml_str = import_route(&fixtures_dir()).expect("import route");

    let value: toml::Value = toml::from_str(&toml_str).expect("generated TOML is not valid");

    assert!(
        value.get("route").and_then(|r| r.get("id")).is_some(),
        "[route].id missing"
    );

    let nodes = value
        .get("nodes")
        .and_then(|v| v.as_array())
        .expect("nodes array missing");
    let edges = value
        .get("edges")
        .and_then(|v| v.as_array())
        .expect("edges array missing");

    assert!(!nodes.is_empty(), "nodes array is empty");
    assert_eq!(
        edges.len(),
        2,
        "expected forward + reverse edges, got {}",
        edges.len()
    );

    let forward = edges
        .iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some("e2"))
        .expect("forward e2");
    let reverse = edges
        .iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some("e2_r"))
        .expect("reverse e2_r");
    assert_eq!(
        forward.get("from").and_then(|v| v.as_str()),
        reverse.get("to").and_then(|v| v.as_str())
    );
    assert_eq!(
        forward.get("to").and_then(|v| v.as_str()),
        reverse.get("from").and_then(|v| v.as_str())
    );

    let length = forward
        .get("length_m")
        .and_then(|v| v.as_float())
        .expect("edge.length_m missing");
    assert!(
        (length - 1000.0).abs() < 1.0,
        "edge length should be ~1000 m, got {length}"
    );

    let speed_kmh = forward
        .get("speed_limit_kmh")
        .and_then(|v| v.as_float())
        .expect("edge.speed_limit_kmh missing");
    assert!(
        speed_kmh > 0.0,
        "speed_limit_kmh should be positive, got {speed_kmh}"
    );
}

#[test]
fn import_route_toml_loads_with_route_crate() {
    let toml_str = import_route(&fixtures_dir()).expect("import route");
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("track.toml"), &toml_str).expect("write track.toml");
    let graph = openrailsrs_route::load_track_graph_from_route_dir(dir.path())
        .expect("load imported track.toml");
    assert!(
        graph.edges_iter().next().is_some(),
        "graph should have edges"
    );
}

#[test]
fn import_native_route_emits_world_coordinates() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::copy(
        fixtures_dir().join("native_msts.tdb"),
        dir.path().join("native_msts.tdb"),
    )
    .expect("copy native tdb");

    let toml_str = import_route(dir.path()).expect("import native route");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");
    let nodes = value
        .get("nodes")
        .and_then(|v| v.as_array())
        .expect("nodes array");
    let n3 = nodes
        .iter()
        .find(|n| n.get("id").and_then(|v| v.as_str()) == Some("n3"))
        .expect("n3");
    let x_m = n3.get("x_m").and_then(as_f64).expect("n3.x_m");
    let y_m = n3.get("y_m").and_then(as_f64).expect("n3.y_m");
    // Signed internal tile X + whole-world Z negation (Open Rails convention).
    assert!((x_m - (-6079.0 * 2048.0 + 663.423)).abs() < 1e-3);
    assert!((y_m - (-(14925.0 * 2048.0 + 824.8589))).abs() < 1e-3);
}

#[test]
fn import_activity_produces_scenario() {
    let act_path = fixtures_dir().join("minimal.act");
    let scenario_toml = import_activity(&fixtures_dir(), &act_path).expect("import activity");

    // Must be valid TOML.
    let value: toml::Value =
        toml::from_str(&scenario_toml).expect("generated scenario TOML is not valid");

    // Must have [scenario], [route], [train] sections.
    assert!(
        value.get("scenario").is_some(),
        "[scenario] section missing"
    );
    assert!(value.get("route").is_some(), "[route] section missing");
    assert!(value.get("train").is_some(), "[train] section missing");

    // Check name was propagated.
    let name = value["scenario"]["name"].as_str().unwrap_or_default();
    assert_eq!(name, "Minimal Test Activity");

    // Author duration is an estimate; it must not cut off a playable service.
    let duration = value["simulation"]["duration"].as_float().unwrap_or(0.0);
    assert!(
        duration >= 5400.0 * 3.0,
        "expected a separate execution horizon, got {duration}"
    );
}

#[test]
fn native_timetable_skips_obsolete_signal_ids_without_inventing_a_platform() {
    let dir = tempfile::tempdir().unwrap();
    let native = fixtures_dir().join("with_signals");
    std::fs::copy(native.join("route.tdb"), dir.path().join("route.tdb")).unwrap();
    std::fs::copy(
        fixtures_dir().join("minimal.pat"),
        dir.path().join("minimal.pat"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("track.toml"),
        import_route(&native).unwrap(),
    )
    .unwrap();
    let activity = dir.path().join("mismatched.act");
    std::fs::write(
        &activity,
        r#"Tr_Activity (
        Tr_Activity_Header ( Name ( "Mismatched edition" ) StartTime ( 8 0 0 ) Player_Path ( "minimal.pat" ) )
        Tr_Activity_File ( Player_Service_Definition ( player
            Player_Traffic_Definition ( 28800
                ArrivalTime ( 28800 ) DepartTime ( 28860 )
                DistanceDownPath ( 250 ) PlatformStartID ( 1 )
            )
        ) )
    )"#,
    )
    .unwrap();
    let text =
        openrailsrs_msts::import_activity_with_track(dir.path(), &activity, Some(dir.path()))
            .unwrap();
    let scenario: openrailsrs_scenarios::ScenarioFile = toml::from_str(&text).unwrap();
    assert!(
        scenario.route.stops.is_empty(),
        "an obsolete signal ID must never become a guessed station"
    );
}

#[test]
fn playable_native_activity_places_the_head_and_preserves_activity_overlays() {
    use openrailsrs_msts::{import_activity_with_consist_length, import_activity_with_track};
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        fixtures_dir().join("minimal.act"),
        dir.path().join("minimal.act"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("minimal.pat"),
        "TrackPDP ( 0 0 100 0 0 1 0 ) TrackPDP ( 0 0 1000 0 0 1 0 )",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("track.toml"),
        r#"
[route]
id = "native"
[[nodes]]
id = "a"
x_m = 0.0
y_m = 0.0
[[nodes]]
id = "b"
x_m = 1000.0
y_m = 0.0
[[edges]]
id = "e1"
from = "a"
to = "b"
length_m = 1000.0
speed_limit_kmh = 80.0
grade_percent = 0.0
"#,
    )
    .unwrap();
    let act = dir.path().join("minimal.act");
    let rear: toml::Value =
        toml::from_str(&import_activity_with_track(dir.path(), &act, Some(dir.path())).unwrap())
            .unwrap();
    let head: toml::Value = toml::from_str(
        &import_activity_with_consist_length(dir.path(), &act, dir.path(), 70.0).unwrap(),
    )
    .unwrap();
    assert!((rear["route"]["start_offset_m"].as_float().unwrap() - 100.0).abs() < 0.01);
    assert!((head["route"]["start_offset_m"].as_float().unwrap() - 170.0).abs() < 0.01);
    std::fs::write(
        dir.path().join("scenario.overlay.toml"),
        "[route]\nassume_signals_clear = true\n[simulation]\ntime_step = 0.05\n",
    )
    .unwrap();
    let calibrated: toml::Value = toml::from_str(
        &import_activity_with_consist_length(dir.path(), &act, dir.path(), 70.0).unwrap(),
    )
    .unwrap();
    assert_eq!(
        calibrated["route"]["start_offset_m"].as_float(),
        Some(170.0)
    );
    assert_eq!(
        calibrated["route"]["assume_signals_clear"].as_bool(),
        Some(true)
    );
    assert_eq!(calibrated["simulation"]["time_step"].as_float(), Some(0.05));
    assert!(
        import_activity_with_consist_length(dir.path(), &act, dir.path(), f64::INFINITY).is_err()
    );
}

// ── Sub-phase A: TrItemTable signals ─────────────────────────────────────────

#[test]
fn with_events_vector_node_pins_and_refs() {
    use openrailsrs_formats::TrackNodeKind;
    let tdb = TrackDbFile::from_path(fixtures_dir().join("with_events/route.tdb"))
        .expect("parse with_events/route.tdb");
    let n2 = tdb.nodes.iter().find(|n| n.id == 2).expect("node 2");
    match &n2.kind {
        TrackNodeKind::Vector {
            pins,
            item_ids,
            length_m,
            ..
        } => {
            assert_eq!(*pins, (1, 3), "unexpected pins: {pins:?}");
            assert_eq!(item_ids.as_slice(), &[1, 2, 3]);
            assert!((*length_m - 1000.0).abs() < 1.0);
        }
        other => panic!("expected Vector, got {other:?}"),
    }
}

#[test]
fn parse_tritem_table_extracts_signal() {
    let tdb = TrackDbFile::from_path(fixtures_dir().join("with_signals/route.tdb"))
        .expect("parse with_signals/route.tdb");

    assert_eq!(tdb.items.len(), 1, "expected one TrItem");
    let item = &tdb.items[0];
    assert_eq!(item.id, 1, "TrItemId mismatch");
    assert!(
        (item.distance_m - 250.0).abs() < 1e-6,
        "expected 250 m, got {}",
        item.distance_m
    );
    assert!(
        matches!(item.kind, TrItemKind::Signal { .. }),
        "expected SignalItem, got {:?}",
        item.kind
    );

    // The vector node 2 must reference TrItemId 1 via TrItemRefs.
    let n2 = tdb
        .nodes
        .iter()
        .find(|n| n.id == 2)
        .expect("node 2 missing");
    match &n2.kind {
        openrailsrs_formats::TrackNodeKind::Vector { item_ids, .. } => {
            assert_eq!(item_ids.as_slice(), &[1u32], "TrItemRefs not parsed");
        }
        other => panic!("expected Vector, got {other:?}"),
    }
}

#[test]
fn import_route_emits_signals_section() {
    let dir = fixtures_dir().join("with_signals");
    let toml_str = import_route(&dir).expect("import route with signals");

    let value: toml::Value = toml::from_str(&toml_str).expect("generated TOML must be valid");

    let signals = value
        .get("signals")
        .and_then(|v| v.as_array())
        .expect("[[signals]] section missing");

    assert_eq!(signals.len(), 1, "expected exactly one signal");
    let sig = &signals[0];
    assert_eq!(
        sig.get("id").and_then(|v| v.as_str()),
        Some("sig1"),
        "signal id should be 'sig1'"
    );
    assert_eq!(
        sig.get("edge_id").and_then(|v| v.as_str()),
        Some("e2"),
        "signal must be projected onto edge e2"
    );
    let pos = sig
        .get("position_m")
        .and_then(|v| v.as_float())
        .unwrap_or_default();
    assert!(
        (pos - 250.0).abs() < 1e-6,
        "expected position_m=250, got {pos}"
    );
    assert_eq!(
        sig.get("aspect").and_then(|v| v.as_str()),
        Some("stop"),
        "default initial aspect must be 'stop'"
    );
}

#[test]
fn import_route_without_signals_omits_section() {
    // The minimal.tdb fixture has no TrItemTable; the generated TOML must not
    // include a `[[signals]]` array (skip_serializing_if = "Vec::is_empty").
    let toml_str = import_route(&fixtures_dir()).expect("import minimal route");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");
    assert!(
        value.get("signals").is_none(),
        "minimal route must not emit a signals section, got: {toml_str}"
    );
}

// ── Sub-phase B: TrafficService → extra_trains ──────────────────────────────

fn as_f64(value: &toml::Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|i| i as f64))
}

#[test]
fn parse_activity_collects_traffic_services() {
    let act = ActivityFile::from_path(fixtures_dir().join("with_traffic/traffic.act"))
        .expect("parse traffic activity");

    assert_eq!(act.services.len(), 2, "expected 2 services");
    assert_eq!(act.services[0].name, "freight_north");
    assert_eq!(act.services[0].path_file, "service1.pat");
    assert!((act.services[0].start_time_s - 30600.0).abs() < 1e-6);
    assert_eq!(act.services[1].name, "express");
    assert_eq!(act.services[1].path_file, "service2.pat");
    assert!((act.services[1].start_time_s - 29400.0).abs() < 1e-6);
    assert_eq!(act.season.as_deref(), Some("Summer"));
}

#[test]
fn import_activity_emits_extra_trains_from_traffic() {
    let dir = fixtures_dir().join("with_traffic");
    let act_path = dir.join("traffic.act");
    let toml_str = import_activity(&dir, &act_path).expect("import activity with traffic");

    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");
    let extras = value
        .get("extra_trains")
        .and_then(|v| v.as_array())
        .expect("[[extra_trains]] missing");
    assert_eq!(extras.len(), 2, "expected 2 extra trains");

    let svc1 = &extras[0];
    assert_eq!(
        svc1.get("id").and_then(|v| v.as_str()),
        Some("freight_north")
    );
    let t1 = as_f64(svc1.get("start_time_s").expect("start_time_s")).unwrap_or_default();
    assert!((t1 - 1800.0).abs() < 1e-6, "expected 1800s, got {t1}");
    assert_eq!(svc1.get("start").and_then(|v| v.as_str()), Some("n3"));
    assert_eq!(svc1.get("destination").and_then(|v| v.as_str()), Some("n1"));
    assert_eq!(
        svc1.get("output_csv").and_then(|v| v.as_str()),
        Some("run_freight_north.csv")
    );

    let svc2 = &extras[1];
    assert_eq!(svc2.get("id").and_then(|v| v.as_str()), Some("express"));
    let t2 = as_f64(svc2.get("start_time_s").expect("start_time_s")).unwrap_or_default();
    assert!((t2 - 600.0).abs() < 1e-6, "expected 600s, got {t2}");
    let scenario: openrailsrs_scenarios::ScenarioFile = toml::from_str(&toml_str).unwrap();
    assert!(
        scenario
            .extra_trains
            .iter()
            .all(|train| train.activity_uids.is_empty()),
        "metadata-only imports must not fabricate stock identities"
    );
}

#[test]
fn import_activity_without_traffic_keeps_extra_trains_empty() {
    // The minimal.act fixture has no Traffic_Definition → extra_trains must be absent.
    let act_path = fixtures_dir().join("minimal.act");
    let toml_str = import_activity(&fixtures_dir(), &act_path).expect("import minimal activity");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");
    let extras = value
        .get("extra_trains")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    assert_eq!(extras, 0, "minimal activity should not emit extra_trains");
}

// ── Sub-phase C: Activity events and restrictions ──────────────────────────

#[test]
fn parse_activity_collects_events_and_restrictions() {
    let act = ActivityFile::from_path(fixtures_dir().join("with_events/events.act"))
        .expect("parse events activity");

    assert_eq!(act.failed_signals, vec![1u32]);
    assert_eq!(act.restricted_zones.len(), 1);
    let z = &act.restricted_zones[0];
    assert_eq!(z.item_id_start, 1);
    assert_eq!(z.item_id_end, 2);
    assert!((z.max_speed_mps - 10.0).abs() < 1e-6);

    assert_eq!(act.activity_objects.len(), 1);
    let obj = &act.activity_objects[0];
    assert_eq!(obj.item_id, 2);
    assert_eq!(obj.workers, 50);
    assert_eq!(obj.kind, "PickupWagon");
}

#[test]
fn parse_activity_collects_position_restricted_zones() {
    let act = ActivityFile::from_path(fixtures_dir().join("with_events/position_restricted.act"))
        .expect("parse position zone activity");
    assert_eq!(act.restricted_zones.len(), 1);
    let z = &act.restricted_zones[0];
    assert_eq!(z.item_id_start, 0);
    assert_eq!(z.position_start, Some([-6100.0, 14934.0, -761.0, -908.0]));
    assert_eq!(z.position_end, Some([-6100.0, 14934.0, -798.0, -856.0]));
}

#[test]
fn import_route_with_activity_applies_failed_signals_and_restrictions() {
    let dir = fixtures_dir().join("with_events");
    let act_path = dir.join("events.act");
    let toml_str = import_route_with_activity(&dir, &act_path).expect("import route w/ activity");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");

    // Failed signal: signal "sig1" must be forced to "stop".
    let signals = value
        .get("signals")
        .and_then(|v| v.as_array())
        .expect("signals missing");
    let sig1 = signals
        .iter()
        .find(|s| s.get("id").and_then(|v| v.as_str()) == Some("sig1"))
        .expect("sig1 missing");
    assert_eq!(
        sig1.get("aspect").and_then(|v| v.as_str()),
        Some("stop"),
        "failed signal must be aspect=stop"
    );

    // Restricted zone touches edge e2: speed_limit_kmh must equal 36.0 (10 m/s).
    let edges = value
        .get("edges")
        .and_then(|v| v.as_array())
        .expect("edges missing");
    let e2 = edges
        .iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some("e2"))
        .expect("e2 missing");
    let lim = as_f64(e2.get("speed_limit_kmh").expect("speed_limit_kmh")).unwrap_or_default();
    assert!(
        (lim - 36.0).abs() < 1e-6,
        "expected speed_limit_kmh=36, got {lim}"
    );
}

#[test]
fn import_route_applies_speed_post_limits() {
    let dir = fixtures_dir().join("with_events");
    let toml_str = import_route(&dir).expect("import route");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");
    let edges = value
        .get("edges")
        .and_then(|v| v.as_array())
        .expect("edges missing");
    let e2 = edges
        .iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some("e2"))
        .expect("e2 missing");
    let lim = as_f64(e2.get("speed_limit_kmh").expect("speed_limit_kmh")).unwrap_or_default();
    assert!(
        (lim - 90.0).abs() < 1e-6,
        "speed post must not lower the preceding kilometre: {lim}"
    );
    let posts = value["edge_profiles"]["e2"]["speed_posts"]
        .as_array()
        .unwrap();
    assert_eq!(posts.len(), 1);
    assert!((as_f64(&posts[0]["speed_limit_kmh"]).unwrap() - 50.0 * 1.609344).abs() < 1e-3);
    assert_eq!(as_f64(&posts[0]["position_m"]).unwrap(), 500.0);
}

#[test]
fn import_activity_with_objects_emits_route_stops() {
    let dir = fixtures_dir().join("with_events");
    let act_path = dir.join("events.act");
    let toml_str = import_activity(&dir, &act_path).expect("import activity with events");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");

    let route = value.get("route").expect("[route] missing");
    let stops = route
        .get("stops")
        .and_then(|v| v.as_array())
        .expect("[[route.stops]] missing");
    assert_eq!(stops.len(), 1, "expected 1 stop, got {}", stops.len());
    let stop = &stops[0];

    // TrItem 2 sits at distance 800m on a 1000m vector node going n2→n3,
    // so it should map to n3 (closer endpoint).
    assert_eq!(stop.get("node").and_then(|v| v.as_str()), Some("n3"));
    let on = stop
        .get("passengers_on")
        .and_then(|v| v.as_integer())
        .unwrap_or(0);
    assert_eq!(on, 50, "PickupWagon must populate passengers_on");
}

// ── Sub-phase D: ScenarioMeta start_time_s / season ─────────────────────────

#[test]
fn import_activity_propagates_start_time_and_season() {
    let dir = fixtures_dir().join("with_traffic");
    let act_path = dir.join("traffic.act");
    let toml_str = import_activity(&dir, &act_path).expect("import activity");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");

    let scenario = value.get("scenario").expect("[scenario] missing");
    // StartTime 8 0 0 → 28800 seconds.
    let st = as_f64(scenario.get("start_time_s").expect("start_time_s missing"))
        .expect("start_time_s should be numeric");
    assert!((st - 28800.0).abs() < 1e-6, "expected 28800s, got {st}");
    assert_eq!(
        scenario.get("season").and_then(|v| v.as_str()),
        Some("summer"),
        "season must be lowercased"
    );
}

#[test]
fn import_activity_without_season_omits_field() {
    // The minimal.act fixture declares no Season → `season` must be omitted
    // (skip_serializing_if = "Option::is_none").
    let act_path = fixtures_dir().join("minimal.act");
    let toml_str = import_activity(&fixtures_dir(), &act_path).expect("import minimal activity");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");
    let scenario = value.get("scenario").expect("[scenario] missing");
    assert!(
        scenario.get("season").is_none(),
        "minimal activity must omit season"
    );
}

// ── SoundRegions: TDB + activity overrides → scenario.toml ──────────────────

#[test]
fn parse_tdb_collects_sound_source_items() {
    let tdb = TrackDbFile::from_path(fixtures_dir().join("with_sound_regions").join("route.tdb"))
        .expect("parse tdb");

    let kinds: Vec<&TrItemKind> = tdb.items.iter().map(|i| &i.kind).collect();
    let sound_count = kinds
        .iter()
        .filter(|k| matches!(k, TrItemKind::SoundSource { .. }))
        .count();
    assert_eq!(sound_count, 2, "expected 2 SoundSourceItem entries");

    let with_files = tdb
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            TrItemKind::SoundSource { sms_file: Some(f) } => Some(f.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(with_files.len(), 2, "both items should reference an .sms");
    assert!(with_files.iter().any(|f| f.ends_with("depot.sms")));
    assert!(with_files.iter().any(|f| f.ends_with("tunnel.sms")));
}

#[test]
fn parse_activity_collects_sound_region_overrides() {
    let act = ActivityFile::from_path(fixtures_dir().join("with_sound_regions").join("sound.act"))
        .expect("parse act");

    assert_eq!(
        act.sound_regions.len(),
        2,
        "expected 2 SoundRegion overrides"
    );

    let tunnel = act
        .sound_regions
        .iter()
        .find(|r| r.tr_item_id == 2)
        .expect("override for TrItemId 2");
    assert_eq!(tunnel.kind, "tunnel");
    assert!((tunnel.volume - 0.7).abs() < 1e-6);
    assert_eq!(tunnel.radius_m, Some(80.0));

    let depot = act
        .sound_regions
        .iter()
        .find(|r| r.tr_item_id == 1)
        .expect("override for TrItemId 1");
    assert_eq!(depot.kind, "depot");
    assert!((depot.volume - 0.5).abs() < 1e-6);
    assert!(depot.radius_m.is_none(), "depot has no explicit radius");
}

#[test]
fn import_activity_emits_sound_regions_section() {
    let dir = fixtures_dir().join("with_sound_regions");
    let act_path = dir.join("sound.act");
    let toml_str = import_activity(&dir, &act_path).expect("import activity");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");

    let regions = value
        .get("sound_regions")
        .and_then(|v| v.as_array())
        .expect("[[sound_regions]] missing");
    assert_eq!(regions.len(), 2, "expected 2 emitted regions");

    let ids: Vec<&str> = regions
        .iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_str()))
        .collect();
    assert!(ids.contains(&"sr1"), "missing region sr1");
    assert!(ids.contains(&"sr2"), "missing region sr2");

    for r in regions {
        let edge = r.get("edge_id").and_then(|v| v.as_str()).unwrap_or("");
        assert_eq!(edge, "e2", "vector node 2 produces edge e2");
    }
}

#[test]
fn import_activity_applies_sound_region_overrides() {
    let dir = fixtures_dir().join("with_sound_regions");
    let act_path = dir.join("sound.act");
    let toml_str = import_activity(&dir, &act_path).expect("import activity");
    let value: toml::Value = toml::from_str(&toml_str).expect("valid TOML");

    let regions = value
        .get("sound_regions")
        .and_then(|v| v.as_array())
        .expect("[[sound_regions]] missing");

    let by_id = |id: &str| -> &toml::Value {
        regions
            .iter()
            .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id))
            .unwrap_or_else(|| panic!("region {id} not found"))
    };

    let tunnel = by_id("sr2");
    assert_eq!(tunnel.get("kind").and_then(|v| v.as_str()), Some("tunnel"));
    let radius =
        as_f64(tunnel.get("radius_m").expect("radius_m")).expect("radius_m must be numeric");
    assert!(
        (radius - 80.0).abs() < 1e-6,
        "tunnel override radius_m must be 80 m, got {radius}"
    );
    let vol = as_f64(tunnel.get("base_volume").expect("base_volume"))
        .expect("base_volume must be numeric");
    assert!(
        (vol - 0.7).abs() < 1e-3,
        "tunnel override base_volume must be 0.7, got {vol}"
    );

    let depot = by_id("sr1");
    assert_eq!(depot.get("kind").and_then(|v| v.as_str()), Some("depot"));
    let depot_radius =
        as_f64(depot.get("radius_m").expect("radius_m")).expect("radius_m must be numeric");
    assert!(
        (depot_radius - 50.0).abs() < 1e-6,
        "depot keeps default 50 m radius (no override), got {depot_radius}"
    );
}

// ── Engine traction curve propagation ────────────────────────────────────────

#[test]
fn engine_traction_curve_parsed() {
    use openrailsrs_formats::EngineFile;
    use openrailsrs_formats::parse_from_first_paren;

    let eng_src = r#"
( Engine
    ( MassKG 80000 )
    ( MaxPower 3000000 )
    ( MaxVelocity 120 )
    ( MaxTractiveEffortCurves
        ( CurveEntry 0.0 350000 )
        ( CurveEntry 10.0 280000 )
        ( CurveEntry 30.0 120000 )
    )
)
"#;
    let ast = parse_from_first_paren(eng_src).unwrap();
    let eng = EngineFile::from_ast(&ast).unwrap();

    assert_eq!(eng.traction_curve.len(), 3, "expected 3 curve points");
    // First point: 0.0 km/h → 0.0 m/s, force 350 000 N.
    let (v0, f0) = eng.traction_curve[0];
    assert!(v0.abs() < 1e-6, "first velocity should be 0 m/s");
    assert!(
        (f0 - 350_000.0).abs() < 1.0,
        "first force should be 350 000 N"
    );
}

#[test]
fn chiltern_birmingham_import_checks_pat_placement_and_route_edition() {
    use openrailsrs_formats::ActivityFile;
    use openrailsrs_msts::import_activity_with_summary;
    use openrailsrs_msts::path_placement::{
        placement_from_imported_route, read_distance_down_path,
    };

    let route_dir = std::path::Path::new(
        "/home/cristian/Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern",
    );
    let act = route_dir.join("ACTIVITIES/RS_Let's go to Birmingham.act");
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
    if !out.join("track.toml").exists() || !act.exists() {
        return;
    }
    let activity = ActivityFile::from_path(&act).expect("parse act");
    let pat = route_dir.join("PATHS/RS_Let's go to Birmingham.pat");
    let offset = read_distance_down_path(route_dir, "RS_Let's go to Birmingham").unwrap_or(0.0);
    let direct = placement_from_imported_route(&out, &pat, offset).expect("direct placement");
    // Marylebone's curved platform 6 is e17431_r. Snapping to the
    // neighbouring edge's straight chord used to select n17368 instead.
    assert_eq!(
        direct.start, "n17361",
        "TrackPDP snap using Marylebone's native platform geometry"
    );
    assert!(
        (direct.start_offset_m - 200.941).abs() < 1.0,
        "expected ~201 m along the native platform edge, got {}",
        direct.start_offset_m
    );
    assert_ne!(
        direct.destination, "n17381",
        "destination must follow the full PAT beyond the neighbouring platform stub"
    );
    // The historical oracle graph has calibrated segment lengths. Native AI
    // subpaths must use the actual edition's TDB geometry, rather than treating
    // those legacy oracle values as native metre offsets.
    let native = tempfile::tempdir().expect("native edition graph");
    std::fs::write(
        native.path().join("track.toml"),
        import_route(route_dir).expect("import original TDB"),
    )
    .expect("write native graph");
    if out.join("scenario.overlay.toml").is_file() {
        std::fs::copy(
            out.join("scenario.overlay.toml"),
            native.path().join("scenario.overlay.toml"),
        )
        .expect("copy test overlay without changing its source");
    }
    let imported = import_activity_with_summary(route_dir, &act, Some(native.path()));
    let tdb = TrackDbFile::from_path(route_dir.join("Chiltern.tdb")).expect("native database");
    // OR logs and skips stale PlatformStartID entries. The native PAT placement
    // must remain valid and no adjacent signal may become a guessed platform.
    for stop in &activity.player_stops {
        if tdb.items.iter().any(|item| {
            item.id == stop.platform_start_id && !matches!(item.kind, TrItemKind::Platform { .. })
        }) {
            assert!(
                imported.is_ok(),
                "native activity import failed: {:?}",
                imported.as_ref().err()
            );
        }
    }
    let (toml, _, overlay_applied) = imported.expect("import activity");
    let scenario: openrailsrs_scenarios::ScenarioFile = toml::from_str(&toml).unwrap();
    for object in &activity.static_trains {
        let actor = scenario
            .extra_trains
            .iter()
            .find(|train| train.id == format!("act-static-{}", object.id))
            .expect("retain every original static actor");
        let expected = object.entries.iter().filter(|entry| {
            !matches!(entry, openrailsrs_formats::ConsistEntry::Wagon { path, .. } if path == "trains//.wag")
        }).map(|entry| openrailsrs_core::activity::native_vehicle_uid(object.id, entry.uid().unwrap()).unwrap()).collect::<Vec<_>>();
        assert_eq!(
            actor.activity_uids, expected,
            "retain every nonempty original car and its order"
        );
    }
    assert!(
        scenario
            .native_activity
            .as_ref()
            .unwrap()
            .diagnostics
            .iter()
            .any(|message| message.contains("WagonData vacío")),
        "diagnose original empty placeholders"
    );
    assert!(
        toml.contains("start = \"n17361\""),
        "player_path={} service={:?} offset={offset} direct_start={} scenario:\n{}",
        activity.player_path,
        activity.player_service_id,
        direct.start,
        toml.lines().take(20).collect::<Vec<_>>().join("\n")
    );
    assert!(
        !toml.contains("destination = \"n17381\""),
        "scenario must not keep the 3-node stub destination"
    );
    if out.join("scenario.overlay.toml").exists() {
        assert!(overlay_applied, "expected scenario.overlay.toml merge");
        assert!(toml.contains("[validate]"), "overlay should add validate");
        assert!(
            toml.contains("duration = 65"),
            "overlay should set duration"
        );
    }
}

/// Headless dump for [`docs/TRACK_MSTS.md`]: Birmingham `.pat` PDPs vs placement.
///
/// ```bash
/// cargo test -p openrailsrs-msts document_birmingham_pat_for_study -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs MSTS Chiltern + examples/chiltern/track.toml"]
fn document_birmingham_pat_for_study() {
    use openrailsrs_msts::path_placement::{
        placement_from_imported_route, read_distance_down_path,
    };

    let route_dir = std::path::Path::new(
        "/home/cristian/Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern",
    );
    let graph_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/chiltern");
    let pat = route_dir.join("PATHS/RS_Let's go to Birmingham.pat");
    if !pat.exists() || !graph_dir.join("track.toml").exists() {
        eprintln!("skip: Chiltern MSTS or examples/chiltern missing");
        return;
    }

    let path_file = PathFile::from_path(&pat).expect("parse Birmingham.pat");
    eprintln!("pat name: {}", path_file.name);
    eprintln!("pdps: {}", path_file.pdps.len());
    eprintln!("first 10 PDPs (node_id?, junction_flag, invalid_flag, world?):");
    for (i, p) in path_file.pdps.iter().take(10).enumerate() {
        eprintln!(
            "  [{i}] {:?} {} {} world={}",
            p.node_id,
            p.junction_flag,
            p.invalid_flag,
            p.world.is_some()
        );
    }
    eprintln!("last 5 PDPs:");
    for (i, p) in path_file
        .pdps
        .iter()
        .enumerate()
        .skip(path_file.pdps.len().saturating_sub(5))
    {
        eprintln!(
            "  [{i}] {:?} {} {}",
            p.node_id, p.junction_flag, p.invalid_flag
        );
    }

    let offset = read_distance_down_path(route_dir, "RS_Let's go to Birmingham").unwrap_or(0.0);
    eprintln!("DistanceDownPath (srv): {offset:.3} m");
    let hints = placement_from_imported_route(&graph_dir, &pat, offset).expect("placement");
    eprintln!(
        "placement: start={} dest={} offset={:.3} switches={}",
        hints.start,
        hints.destination,
        hints.start_offset_m,
        hints.switches.len()
    );
    for sw in &hints.switches {
        eprintln!("  switch {} -> {:?}", sw.node, sw.position);
    }
}
