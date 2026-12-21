mod cab;
mod dispatch;
mod oracle;
mod service;
mod textures;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use openrailsrs_export::{
    animated_replay_from_csv, textual_replay_from_csv, track_graph_to_ascii, track_graph_to_dot,
    track_graph_to_geojson,
};
use openrailsrs_formats::{
    CabControl, MstsFile, audit_vehicle_file, parse_from_first_paren, parse_msts_file,
    resolve_cab_assets,
};
use openrailsrs_msts::{
    import_activity_with_consist_length, import_activity_with_summary, import_route_with_summary,
};
use openrailsrs_route::load_track_graph_from_route_dir;
use openrailsrs_sim::{
    LiveMultiSim, ScriptedDriver, run_from_scenario_file, run_from_scenario_file_with_driver,
    run_multi_train_from_scenario_file,
};
use openrailsrs_validate::{
    CheckpointDiff, ComparisonReport, OrColumnMap, PhaseReport, ValidationConfig,
    compare_csv_files_with_config, compare_or_dump_checkpoints, compare_or_dump_phases,
    compare_or_dump_with_run,
};

#[derive(Parser)]
#[command(
    name = "openrailsrs",
    version,
    about = "Headless-first railway simulation (openrailsrs)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Enable `tracing` logs (RUST_LOG still applies).
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Import a native .timetable_or service and its reused-formation successors.
    ImportTimetable {
        route_dir: PathBuf,
        timetable: PathBuf,
        #[arg(long)]
        service: String,
        #[arg(long)]
        out_dir: PathBuf,
    },
    /// Inspect, validate or install author packages and the Open Rails catalogue.
    Content {
        #[arg(long)]
        list: bool,
        #[arg(long)]
        package: Option<String>,
        #[arg(long, conflicts_with = "package")]
        url: Option<String>,
        #[arg(long)]
        confirm_original: bool,
        /// Resolve a public original repository without downloading its archive.
        #[arg(long, requires = "url")]
        inspect_url: bool,
        /// Validate a package folder without downloading or installing it.
        #[arg(long, conflicts_with_all = ["url", "package", "list"])]
        check_package: Option<PathBuf>,
        #[arg(long)]
        destination: Option<PathBuf>,
    },
    /// Parse an MSTS-style file and print the generic AST.
    Inspect { file: PathBuf },
    /// Audit `.eng`/`.wag` field coverage: openrailsrs vs OpenBVE catalog.
    AuditVehicle {
        file: PathBuf,
        /// Emit JSON instead of human-readable text.
        #[arg(long)]
        json: bool,
    },
    /// Validate installed .con formations and their linked models, textures and cabs.
    AuditConsists {
        /// A .con file or a CONSISTS directory.
        path: PathBuf,
        /// Additional original TRAINSET root (preferred over project model fixtures).
        #[arg(long)]
        trainset_root: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Export the route track graph as Graphviz DOT.
    Graph {
        route: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Run headless simulation from a scenario TOML.
    Sim {
        scenario: PathBuf,
        /// Path to a ScriptedDriver CSV (time_s,throttle,brake). Uses AutoDriver if omitted.
        #[arg(long)]
        driver: Option<PathBuf>,
        /// Skip automatic `compare-or` even when `[validate].baseline_or` is set.
        #[arg(long)]
        no_validate: bool,
    },
    /// Run simulation and evaluate game rules (writes outcome.toml).
    PlayHeadless { scenario: PathBuf },
    /// Drive a complete station service using the Bevy player's physics and controller.
    PlayService {
        scenario: PathBuf,
        #[arg(long, default_value = "tmp/service")]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 0.05)]
        frame_dt: f64,
    },
    /// Run fixed-reference physics oracles and write a machine-readable report.
    OracleSuite {
        #[arg(long, default_value = "oracles/chiltern.toml")]
        manifest: PathBuf,
        #[arg(long, default_value = "tmp/oracles")]
        out_dir: PathBuf,
    },
    /// Compare two run CSV files (velocity, position, energy) with optional tolerances.
    Compare {
        run_a: PathBuf,
        run_b: PathBuf,
        /// Max RMS tolerance for velocity_mps (m/s). Omit to skip velocity check.
        #[arg(long)]
        max_velocity_rms: Option<f64>,
        /// Max peak absolute tolerance for velocity_mps (m/s).
        #[arg(long)]
        max_velocity_max: Option<f64>,
        /// Max RMS tolerance for odometer_m (m).
        #[arg(long)]
        max_position_rms: Option<f64>,
        /// Max peak absolute tolerance for odometer_m (m).
        #[arg(long)]
        max_position_max: Option<f64>,
        /// Max RMS tolerance for cumulative_energy_kwh (kWh).
        #[arg(long)]
        max_energy_rms: Option<f64>,
        /// Max peak absolute tolerance for cumulative_energy_kwh (kWh).
        #[arg(long)]
        max_energy_max: Option<f64>,
        /// Max RMS tolerance for throttle (0–1).
        #[arg(long)]
        max_throttle_rms: Option<f64>,
        /// Max peak absolute tolerance for throttle (0–1).
        #[arg(long)]
        max_throttle_max: Option<f64>,
        /// Max RMS tolerance for brake (0–1).
        #[arg(long)]
        max_brake_rms: Option<f64>,
        /// Max peak absolute tolerance for brake (0–1).
        #[arg(long)]
        max_brake_max: Option<f64>,
    },
    /// Compare an Open Rails dump.csv against an openrailsrs run CSV (resampled).
    CompareOr {
        /// Open Rails data-logger dump.csv (F12).
        or_dump: PathBuf,
        /// openrailsrs run.csv output.
        run_csv: PathBuf,
        /// Resampling step in seconds (default 0.1).
        #[arg(long, default_value_t = 0.1)]
        step: f64,
        /// Optional TOML column map for the OR dump (see docs/OR_TRACE_COMPARISON.md).
        #[arg(long)]
        map: Option<PathBuf>,
        #[arg(long)]
        max_velocity_rms: Option<f64>,
        #[arg(long)]
        max_velocity_max: Option<f64>,
        #[arg(long)]
        max_position_rms: Option<f64>,
        #[arg(long)]
        max_position_max: Option<f64>,
        #[arg(long)]
        max_energy_rms: Option<f64>,
        #[arg(long)]
        max_energy_max: Option<f64>,
        #[arg(long)]
        max_throttle_rms: Option<f64>,
        #[arg(long)]
        max_throttle_max: Option<f64>,
        #[arg(long)]
        max_brake_rms: Option<f64>,
        #[arg(long)]
        max_brake_max: Option<f64>,
        /// Time boundaries (seconds) for phased diagnostic, e.g. `0,20,65` → [0–20), [20–65].
        #[arg(long, value_delimiter = ',')]
        phase_bounds: Option<Vec<f64>>,
        /// Explicit checkpoint times (seconds) for pointwise OR vs sim deltas.
        #[arg(long, value_delimiter = ',')]
        checkpoints: Option<Vec<f64>>,
    },
    /// Convert an OR evaluation *Speed.csv into a ScriptedDriver CSV.
    OrEvalDriver {
        /// Open Rails evaluation speed log (`*Speed.csv`).
        or_eval: PathBuf,
        /// Output driver CSV (`time_s,throttle,brake`).
        #[arg(long)]
        out: PathBuf,
        /// Full-scale brake pressure for normalizing OR `BRAKEPRESSURE` (overrides scenario).
        #[arg(long)]
        brake_full_scale: Option<f64>,
        /// Load brake mapping defaults from `scenario.toml` (and runtime overlay).
        #[arg(long)]
        scenario: Option<PathBuf>,
    },
    /// Export GeoJSON for the route graph.
    ExportGeojson {
        route: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Print a small ASCII map of the route to stdout.
    AsciiMap {
        route: PathBuf,
        #[arg(long, default_value_t = 48)]
        width: usize,
        #[arg(long, default_value_t = 12)]
        height: usize,
    },
    /// Print a short textual replay of a run CSV (or animate it with --watch).
    Replay {
        csv: PathBuf,
        /// Max rows printed in static mode (ignored when --watch is active).
        #[arg(long, default_value_t = 25)]
        lines: usize,
        /// Animate the replay in the terminal, refreshing each row in place.
        #[arg(long)]
        watch: bool,
        /// Time acceleration factor for --watch mode (e.g. 10 = 10× faster than real-time).
        #[arg(long, default_value_t = 10.0)]
        speed: f64,
    },
    /// Run several scenarios in parallel (rayon).
    Batch {
        #[arg(required = true)]
        scenarios: Vec<PathBuf>,
    },
    /// Run multi-train simulation (block-occupancy aware, interleaved clock).
    SimMulti { scenario: PathBuf },
    /// Interactive cab mode: drive the train in real time with keyboard controls.
    Cab {
        scenario: PathBuf,
        /// Simulation speed multiplier (default 10× = 10 sim-seconds per real second).
        #[arg(long, default_value_t = 10.0)]
        speed: f64,
    },
    /// Real-time dispatch panel: monitor simulation with ratatui TUI.
    Dispatch {
        scenario: PathBuf,
        /// Simulation speed multiplier.
        #[arg(long, default_value_t = 10.0)]
        speed: f64,
    },
    /// Campaign management commands.
    Campaign {
        #[command(subcommand)]
        cmd: CampaignCmd,
    },
    /// Run a timetable (multi-train, non-interactive) and print per-train results.
    Timetable {
        #[command(subcommand)]
        cmd: TimetableCmd,
    },
    /// Import railway topology from an Overpass JSON file and write track.toml.
    ImportOsm {
        /// Path to the Overpass JSON file (see examples/osm/overpass_query.txt).
        input: PathBuf,
        /// Destination track.toml file (parent directory is created if needed).
        #[arg(long)]
        out: PathBuf,
        /// Route id written into [route] id in the output TOML.
        #[arg(long, default_value = "imported")]
        route_id: String,
        /// Default speed limit (km/h) for ways without a maxspeed tag.
        #[arg(long, default_value_t = 80.0)]
        default_speed: f64,
        /// Disable bidirectional edges (by default railway edges are added in both directions).
        #[arg(long)]
        one_way: bool,
    },
    /// Inspect an MSTS ASCII `.s` shape file: prints LOD / mesh / texture stats.
    ShapeDump {
        file: PathBuf,
        /// Emit structured stats as JSON instead of a human-readable summary.
        #[arg(long)]
        json: bool,
    },
    /// Export a baked MSTS `.s` mesh (+ UVs/normals) as Wavefront OBJ for Blender inspection.
    ShapeObjDump {
        file: PathBuf,
        /// Output `.obj` path.
        #[arg(short, long)]
        out: PathBuf,
        /// Camera distance (m) for LOD selection (matches live train when ~80).
        #[arg(long)]
        lod_distance_m: Option<f32>,
    },
    /// Inspect an MSTS `.w` world tile file: prints item counts per kind.
    WorldDump {
        file: PathBuf,
        /// Optional path to write a CSV with one row per item (kind,uid,file_name,x,y,z).
        #[arg(long)]
        csv: Option<PathBuf>,
    },
    /// Decode an MSTS `.ace` texture and write its mip 0 as a PNG.
    AceDecode {
        file: PathBuf,
        /// Output PNG file.
        out: PathBuf,
    },
    /// Export ACE textures to lossless DDS, retaining DXT blocks and mipmaps.
    /// Accepts a single ACE or a directory tree. Original content is untouched.
    TexturesDds {
        input: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
    },
    /// Build a lossless user cache from ACE/DDS, or inspect authored KTX2.
    TexturesKtx2 {
        input: PathBuf,
        /// Alternate cache directory; never overwrites original textures.
        #[arg(long)]
        cache_dir: Option<PathBuf>,
        #[arg(long)]
        rgba: bool,
    },
    /// Inspect an MSTS terrain `.y` tile: sample grid stats and optional mesh counts.
    TerrainDump {
        file: PathBuf,
        /// Emit structured stats as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Import a Microsoft Train Simulator route / activity.
    ImportMsts {
        /// Path to the MSTS route directory (must contain a *.tdb file).
        route_dir: PathBuf,
        /// Output directory for generated track.toml / scenario.toml files.
        /// Defaults to the current directory.
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Path to an MSTS activity file (*.act).  If omitted, only track.toml is generated.
        #[arg(long)]
        activity: Option<PathBuf>,
        /// Original .con to drive; validates resources and places the head from the native rear traveller.
        #[arg(long, requires = "activity", conflicts_with = "patch_coords")]
        consist: Option<PathBuf>,
        /// Only patch `x_m`/`y_m` on an existing `track.toml` (preserves edges/topology).
        #[arg(long)]
        patch_coords: bool,
    },
}

#[derive(Subcommand)]
enum TimetableCmd {
    /// Run all services in a timetable.toml and print a summary table.
    Run {
        /// Path to the timetable.toml file.
        timetable: PathBuf,
        /// Simulation speed multiplier (steps per second; higher = faster run).
        #[arg(long, default_value_t = 100.0)]
        speed: f64,
    },
}

#[derive(Subcommand)]
enum CampaignCmd {
    /// Show mission list and progress for a campaign.
    Status {
        /// Path to the campaign.toml file.
        campaign: PathBuf,
        /// Path to the progress.json file (created if missing).
        #[arg(long, default_value = "progress.json")]
        progress: PathBuf,
    },
    /// Run a mission from a campaign (headless simulation).
    Play {
        /// Path to the campaign.toml file.
        campaign: PathBuf,
        /// Mission id to play.
        mission: String,
        /// Path to the progress.json file.
        #[arg(long, default_value = "progress.json")]
        progress: PathBuf,
    },
    /// Reset all progress for a campaign.
    Reset {
        campaign: PathBuf,
        #[arg(long, default_value = "progress.json")]
        progress: PathBuf,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if cli.verbose {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
            )
            .try_init();
    }

    match cli.command {
        Commands::ImportTimetable {
            route_dir,
            timetable,
            service,
            out_dir,
        } => {
            std::fs::create_dir_all(&out_dir)?;
            let (track, _, _) = import_route_with_summary(&route_dir)?;
            std::fs::write(out_dir.join("track.toml"), track)?;
            let scenario = openrailsrs_msts::import_native_timetable(
                &route_dir, &timetable, &service, &out_dir,
            )?;
            std::fs::write(
                out_dir.join("scenario.toml"),
                toml::to_string_pretty(&scenario)?,
            )?;
            println!(
                "Horario original: {} · {} servicios · {} coches",
                service,
                scenario.route.legs.len(),
                openrailsrs_train::load_consist_from_path(&scenario.train.consist)?
                    .vehicles
                    .len()
            );
        }
        Commands::Content {
            list,
            package,
            url,
            confirm_original,
            inspect_url,
            check_package,
            destination,
        } => {
            let mut command =
                openrailsrs_content::installer_command().map_err(anyhow::Error::msg)?;
            if let Some(path) = check_package {
                command.arg("--check-package").arg(path);
            } else if list || (package.is_none() && url.is_none()) {
                command.arg("--list");
            } else if let Some(package) = package {
                command.args(["--package", &package]);
            } else if let Some(url) = url {
                command.args(["--url", &url]);
                if confirm_original {
                    command.arg("--confirm-original");
                }
            }
            if inspect_url {
                command.arg("--inspect-url");
            }
            if let Some(destination) = destination {
                command.arg("--destination").arg(destination);
            }
            let status = command.status()?;
            if !status.success() {
                anyhow::bail!("La instalación de contenido no se completó");
            }
        }

        Commands::AuditConsists {
            path,
            trainset_root,
            json,
        } => {
            let mut paths = if path.is_dir() {
                std::fs::read_dir(&path)?
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("con"))
                    })
                    .collect::<Vec<_>>()
            } else {
                vec![path]
            };
            paths.sort();
            let mut auditor = openrailsrs_train::ConsistAuditor::new(trainset_root);
            let reports = paths.iter().map(|p| auditor.inspect(p)).collect::<Vec<_>>();
            let valid = reports.iter().filter(|r| r.content_valid()).count();
            let ready = reports.iter().filter(|r| r.player_ready()).count();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "total": reports.len(), "content_valid": valid, "player_ready": ready,
                        "scope": "ENG/WAG, models, textures, cabs, optional SMS/WAV, declared subsystems/scripts, gauge and cant deficiency; resource completeness is not physics/script parity",
                        "formations": reports.iter().map(|r| serde_json::json!({"content_valid": r.content_valid(), "player_ready": r.player_ready(), "report": r})).collect::<Vec<_>>()
                    }))?
                );
            } else {
                println!(
                    "{} formations: {valid} complete, {ready} powered and player-ready",
                    reports.len()
                );
                for r in reports {
                    println!("{}: {}", r.path.display(), r.label());
                }
            }
        }
        Commands::AuditVehicle { file, json } => {
            let report = audit_vehicle_file(&file)
                .map_err(|e| anyhow::anyhow!("audit {}: {e}", file.display()))?;
            if json {
                let payload = serde_json::json!({
                    "path": report.path,
                    "vehicle_kind": format!("{:?}", report.vehicle_kind),
                    "typed_parse_ok": report.typed_parse_ok,
                    "typed_parse_error": report.typed_parse_error,
                    "symbols_in_file": report.symbols_in_file,
                    "known_fields": report.known_fields.iter().map(|e| serde_json::json!({
                        "token": e.token,
                        "category": e.category,
                        "openrailsrs": format!("{:?}", e.openrailsrs),
                        "openbve": format!("{:?}", e.openbve),
                        "notes": e.notes,
                    })).collect::<Vec<_>>(),
                    "unknown_symbols": report.unknown_symbols,
                    "gaps_openbve_parsed_we_dont": report.gaps_openbve_parsed_we_dont,
                    "orrs_only_in_file": report.orrs_only_in_file,
                    "openrailsrs_catalog_parsed_ratio": report.openrailsrs_catalog_parsed_ratio,
                    "openbve_catalog_parsed_ratio": report.openbve_catalog_parsed_ratio,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print!("{}", report.format_text());
            }
        }
        Commands::Inspect { file } => {
            if let Ok(parsed) = parse_msts_file(&file) {
                match parsed {
                    MstsFile::Engine(eng) => {
                        println!("EngineFile: {}", file.display());
                        println!("  name: {}", eng.name);
                        println!("  mass_kg: {:.0}", eng.mass_kg);
                        if let Some(shape) = eng.wagon_shape.as_deref() {
                            println!("  wagon_shape: {shape}");
                        }
                        print_engine_cab_summary(&file, &eng.cab);
                    }
                    MstsFile::CabView(cvf) => {
                        println!("CabViewFile: {}", file.display());
                        println!("  cab_view_type: {:?}", cvf.cab_view_type);
                        println!("  views: {}", cvf.views.len());
                        for (i, view) in cvf.views.iter().enumerate() {
                            println!(
                                "    [{i}] {} @ ({:.2}, {:.2}, {:.2})",
                                view.texture_ace,
                                view.position_m[0],
                                view.position_m[1],
                                view.position_m[2],
                            );
                        }
                        println!("  controls: {}", cvf.controls.len());
                        for (i, control) in cvf.controls.iter().enumerate() {
                            print_cab_control_summary(i, control);
                        }
                        let types = cvf.control_type_names();
                        if !types.is_empty() {
                            println!("  control_types: {}", types.join(", "));
                        }
                    }
                    other => {
                        println!("{other:#?}");
                    }
                }
            } else {
                let text = std::fs::read_to_string(&file)
                    .with_context(|| format!("read {}", file.display()))?;
                let ast = parse_from_first_paren(&text)
                    .map_err(|e| anyhow::anyhow!("parse {}: {e}", file.display()))?;
                println!("{ast}");
            }
        }
        Commands::Graph { route, out } => {
            let g = load_track_graph_from_route_dir(&route)
                .map_err(|e| anyhow::anyhow!("load route {}: {e}", route.display()))?;
            let dot = track_graph_to_dot(&g);
            std::fs::write(&out, dot).with_context(|| format!("write {}", out.display()))?;
            tracing::info!(path = %out.display(), "wrote DOT");
        }
        Commands::Sim {
            scenario,
            driver,
            no_validate,
        } => {
            let r = if let Some(driver_csv) = driver.as_ref() {
                let mut d = ScriptedDriver::from_csv(driver_csv)
                    .map_err(|e| anyhow::anyhow!("load driver {}: {e}", driver_csv.display()))?;
                run_from_scenario_file_with_driver(&scenario, &mut d)
                    .map_err(|e| anyhow::anyhow!("sim {}: {e}", scenario.display()))?
            } else {
                run_from_scenario_file(&scenario)
                    .map_err(|e| anyhow::anyhow!("sim {}: {e}", scenario.display()))?
            };
            println!(
                "done: reached={} t={:.3}s odometer={:.1}m energy_kwh={:.4}",
                r.metadata.reached_destination,
                r.metadata.final_time_s,
                r.metadata.final_odometer_m,
                r.metadata.cumulative_energy_kwh
            );
            if !no_validate {
                maybe_validate_scenario(&scenario)?;
            }
        }
        Commands::PlayHeadless { scenario } => {
            let o = openrailsrs_game::play_headless_from_scenario_file(&scenario)
                .map_err(|e| anyhow::anyhow!("play {}: {e}", scenario.display()))?;
            println!("=== PlayHeadless: {} ===", scenario.display());
            println!("success={} score={:.1}", o.success, o.score);
            if o.penalties.is_empty() {
                println!("penalties: none");
            } else {
                println!("penalties:");
                for p in &o.penalties {
                    println!("  - {p}");
                }
            }
            println!("\n--- timeline ---");
            for ev in &o.timeline {
                println!("  [{:>8.1}s] {:16} {}", ev.time_s, ev.kind, ev.detail);
            }
            if !o.stops.is_empty() {
                println!("\n--- stops ---");
                for s in &o.stops {
                    let arrive = s
                        .actual_arrive_s
                        .map(|t| format!("{t:.0}s"))
                        .unwrap_or_else(|| "MISSED".into());
                    let depart = s
                        .actual_depart_s
                        .map(|t| format!("{t:.0}s"))
                        .unwrap_or_else(|| "-".into());
                    println!(
                        "  {} arrive={} depart={} on_time={} early_dep={}",
                        s.node, arrive, depart, s.on_time, s.early_departure
                    );
                }
            }
            println!(
                "\nreached={} overspeed_events={} final_time={:.1}s",
                o.reached_destination, o.overspeed_events, o.final_time_s
            );
            println!("(outcome.toml written next to scenario)");
        }
        Commands::Compare {
            run_a,
            run_b,
            max_velocity_rms,
            max_velocity_max,
            max_position_rms,
            max_position_max,
            max_energy_rms,
            max_energy_max,
            max_throttle_rms,
            max_throttle_max,
            max_brake_rms,
            max_brake_max,
        } => {
            let config = validation_config_from_flags(
                max_velocity_rms,
                max_velocity_max,
                max_position_rms,
                max_position_max,
                max_energy_rms,
                max_energy_max,
                max_throttle_rms,
                max_throttle_max,
                max_brake_rms,
                max_brake_max,
            );
            let rep = compare_csv_files_with_config(&run_a, &run_b, &config)
                .map_err(|e| anyhow::anyhow!("compare: {e}"))?;
            print_comparison_report(&rep, "Compare")?;
            if !rep.pass {
                std::process::exit(1);
            }
        }
        Commands::CompareOr {
            or_dump,
            run_csv,
            step,
            map,
            max_velocity_rms,
            max_velocity_max,
            max_position_rms,
            max_position_max,
            max_energy_rms,
            max_energy_max,
            max_throttle_rms,
            max_throttle_max,
            max_brake_rms,
            max_brake_max,
            phase_bounds,
            checkpoints,
        } => {
            let column_map = if let Some(path) = map {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("read OR column map {}", path.display()))?;
                toml::from_str(&text)
                    .with_context(|| format!("parse OR column map {}", path.display()))?
            } else {
                OrColumnMap::default()
            };
            let config = validation_config_from_flags(
                max_velocity_rms,
                max_velocity_max,
                max_position_rms,
                max_position_max,
                max_energy_rms,
                max_energy_max,
                max_throttle_rms,
                max_throttle_max,
                max_brake_rms,
                max_brake_max,
            );
            let rep = compare_or_dump_with_run(&or_dump, &run_csv, &column_map, &config, step)
                .map_err(|e| anyhow::anyhow!("compare-or: {e}"))?;
            print_comparison_report(&rep, "Compare OR")?;
            if let Some(bounds) = phase_bounds {
                let phases = compare_or_dump_phases(&or_dump, &run_csv, &column_map, &bounds, step)
                    .map_err(|e| anyhow::anyhow!("compare-or phases: {e}"))?;
                print_phase_report(&phases)?;
            }
            if let Some(times) = checkpoints {
                let points =
                    compare_or_dump_checkpoints(&or_dump, &run_csv, &column_map, &times, step)
                        .map_err(|e| anyhow::anyhow!("compare-or checkpoints: {e}"))?;
                print_checkpoint_report(&points)?;
            }
            if !rep.pass {
                std::process::exit(1);
            }
        }
        Commands::OrEvalDriver {
            or_eval,
            out,
            brake_full_scale,
            scenario,
        } => {
            let mapping = if let Some(scenario_path) = scenario {
                let scenario_dir = scenario_path
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("scenario has no parent directory"))?;
                let mut sc = openrailsrs_scenarios::load_scenario(&scenario_path)
                    .map_err(|e| anyhow::anyhow!("load scenario: {e}"))?;
                openrailsrs_scenarios::apply_scenario_runtime_overlay_dir(&mut sc, scenario_dir)
                    .map_err(|e| anyhow::anyhow!("scenario overlay: {e}"))?;
                let mut mapping = sc.brake_mapping();
                if let Some(scale) = brake_full_scale {
                    mapping.driver_full_scale_psi = scale;
                }
                mapping
            } else {
                openrailsrs_validate::BrakeCommandMapping::from_scenario_fields(
                    brake_full_scale,
                    None,
                )
            };
            let rows = openrailsrs_validate::write_or_eval_driver_csv_with_mapping(
                &or_eval, &out, &mapping,
            )
            .map_err(|e| anyhow::anyhow!("or-eval-driver: {e}"))?;
            println!("wrote {} driver keyframes to {}", rows, out.display());
        }
        Commands::ExportGeojson { route, out } => {
            let g = load_track_graph_from_route_dir(&route)
                .map_err(|e| anyhow::anyhow!("load route: {e}"))?;
            let v = track_graph_to_geojson(&g);
            let s = serde_json::to_string_pretty(&v)?;
            std::fs::write(&out, s).with_context(|| format!("write {}", out.display()))?;
        }
        Commands::AsciiMap {
            route,
            width,
            height,
        } => {
            let g = load_track_graph_from_route_dir(&route)
                .map_err(|e| anyhow::anyhow!("load route: {e}"))?;
            print!("{}", track_graph_to_ascii(&g, width, height));
        }
        Commands::Replay {
            csv,
            lines,
            watch,
            speed,
        } => {
            if watch {
                animated_replay_from_csv(&csv, speed)
                    .map_err(|e| anyhow::anyhow!("replay: {e}"))?;
            } else {
                let t = textual_replay_from_csv(&csv, lines)
                    .map_err(|e| anyhow::anyhow!("replay: {e}"))?;
                print!("{t}");
            }
        }
        Commands::SimMulti { scenario } => {
            let result = run_multi_train_from_scenario_file(&scenario)
                .map_err(|e| anyhow::anyhow!("sim-multi {}: {e}", scenario.display()))?;
            println!("=== SimMulti: {} ===", scenario.display());
            for train in &result.results {
                let m = &train.sim_result.metadata;
                let block_waits = train
                    .sim_result
                    .events
                    .iter()
                    .filter(|e| matches!(e, openrailsrs_sim::SimEvent::BlockWait { .. }))
                    .count();
                println!(
                    "  [{}] reached={} t={:.1}s odometer={:.0}m energy={:.3}kwh block_waits={}",
                    train.id,
                    m.reached_destination,
                    m.final_time_s,
                    m.final_odometer_m,
                    m.cumulative_energy_kwh,
                    block_waits,
                );
            }
        }
        Commands::Cab { scenario, speed } => {
            cab::run_cab(&scenario, speed)?;
        }
        Commands::Dispatch { scenario, speed } => {
            dispatch::run_dispatch(&scenario, speed)?;
        }
        Commands::Campaign { cmd } => {
            use openrailsrs_campaign::{
                MissionState, load_campaign, load_progress, mission_statuses, record_result,
                save_progress,
            };
            use openrailsrs_game::evaluate::play_headless_from_scenario_file;
            match cmd {
                CampaignCmd::Status { campaign, progress } => {
                    let camp = load_campaign(&campaign)?;
                    let prog = load_progress(&progress)?;
                    let statuses = mission_statuses(&camp, &prog);

                    println!(
                        "\n  🚆  {}  —  {}\n",
                        camp.campaign.name, camp.campaign.description
                    );
                    println!(
                        "  {:<4}  {:<28}  {:<10}  {:<6}  Dificultad",
                        "ID", "Nombre", "Estado", "Score"
                    );
                    println!("  {}", "─".repeat(72));
                    for ms in &statuses {
                        let state_label = match ms.state {
                            MissionState::Locked => "🔒 bloqueada",
                            MissionState::Available => "▶ disponible",
                            MissionState::Completed => "✅ completada",
                        };
                        let score_str = ms
                            .best_score
                            .map(|s| format!("{s:3}/100{}", if ms.bonus { " ⭐" } else { "" }))
                            .unwrap_or_else(|| "  —".into());
                        println!(
                            "  {:<4}  {:<28}  {:<14}  {:<10}  {:?}",
                            ms.def.id, ms.def.name, state_label, score_str, ms.def.difficulty
                        );
                    }
                    println!();
                }
                CampaignCmd::Play {
                    campaign,
                    mission,
                    progress: progress_path,
                } => {
                    let camp = load_campaign(&campaign)?;
                    let mut prog = load_progress(&progress_path)?;
                    let statuses = mission_statuses(&camp, &prog);

                    let ms = statuses
                        .iter()
                        .find(|s| s.def.id == mission)
                        .ok_or_else(|| anyhow::anyhow!("misión no encontrada: {mission}"))?;

                    if ms.state == MissionState::Locked {
                        anyhow::bail!(
                            "misión bloqueada: {} — requiere: {:?}",
                            mission,
                            ms.def.requires
                        );
                    }

                    let camp_dir = campaign
                        .parent()
                        .ok_or_else(|| anyhow::anyhow!("campaign path has no parent"))?;
                    let scenario_path = camp_dir.join(&ms.def.scenario);

                    println!("▶  {} — {}", ms.def.name, ms.def.description);
                    let outcome = play_headless_from_scenario_file(&scenario_path)
                        .map_err(|e| anyhow::anyhow!("sim: {e}"))?;
                    let pct = (outcome.score.clamp(0.0, 100.0)) as u32;

                    println!(
                        "   Puntuación: {:.1}/100 → {}%  {} {}",
                        outcome.score,
                        pct,
                        if pct >= ms.def.bonus_threshold {
                            "⭐ BONUS"
                        } else {
                            ""
                        },
                        if pct >= ms.def.min_pass_score {
                            "✅ APROBADA"
                        } else {
                            "❌ No aprobada"
                        },
                    );

                    record_result(&mut prog, &mission, pct, ms.def.bonus_threshold);
                    save_progress(&progress_path, &prog)?;
                    println!("   Progreso guardado en {}", progress_path.display());
                }
                CampaignCmd::Reset {
                    campaign: _,
                    progress,
                } => {
                    if progress.exists() {
                        std::fs::remove_file(&progress)?;
                        println!("Progreso eliminado: {}", progress.display());
                    } else {
                        println!("No existe archivo de progreso: {}", progress.display());
                    }
                }
            }
        }
        Commands::ImportOsm {
            input,
            out,
            route_id,
            default_speed,
            one_way,
        } => {
            use openrailsrs_import::{OsmImportOptions, import_osm_file};
            let opts = OsmImportOptions {
                route_id: route_id.clone(),
                default_speed_kmh: default_speed,
                bidirectional: !one_way,
            };
            let toml_str = import_osm_file(&input, &opts)
                .map_err(|e| anyhow::anyhow!("import-osm {}: {e}", input.display()))?;
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&out, &toml_str)?;
            // Report summary.
            let nodes = toml_str
                .lines()
                .filter(|l| l.starts_with("[[nodes]]"))
                .count();
            let edges = toml_str
                .lines()
                .filter(|l| l.starts_with("[[edges]]"))
                .count();
            println!(
                "import-osm: wrote {} ({} nodes, {} edges)",
                out.display(),
                nodes,
                edges
            );
        }
        Commands::Timetable { cmd } => match cmd {
            TimetableCmd::Run { timetable, speed } => {
                let mut sim = LiveMultiSim::from_timetable(&timetable)
                    .map_err(|e| anyhow::anyhow!("timetable {}: {e}", timetable.display()))?;

                // Steps per frame sized so we finish without taking forever.
                let steps_per_frame = (speed as u32).max(1);
                let mut block_wait_total: u32 = 0;

                loop {
                    let snapshots = sim.step_frame(steps_per_frame);
                    // Count block-wait events (status transitions).
                    for snap in &snapshots {
                        if matches!(snap.status, openrailsrs_sim::TrainStatus::WaitingBlock) {
                            block_wait_total += 1;
                        }
                    }
                    if sim.all_arrived() || sim.sim_time() >= sim.duration() {
                        break;
                    }
                }

                let snapshots = sim.step_frame(0); // Final snapshot
                println!(
                    "\n  {:<8}  {:<10}  {:<8}  {:<8}  {:<10}  {:<12}  {:<10}",
                    "ID", "Destino", "Salida", "Llegada", "Distancia", "Energía", "Estado"
                );
                println!("  {}", "─".repeat(76));
                let mut trains_arrived: u32 = 0;
                let mut total_energy_kwh: f64 = 0.0;
                for snap in &snapshots {
                    let state_label = match snap.status {
                        openrailsrs_sim::TrainStatus::Running => "en marcha",
                        openrailsrs_sim::TrainStatus::WaitingBlock => "bloqueado",
                        openrailsrs_sim::TrainStatus::Arrived => {
                            trains_arrived += 1;
                            "LLEGÓ ✓"
                        }
                        openrailsrs_sim::TrainStatus::WaitingToDepart => "esperando",
                    };
                    let energy_kwh = snap.cumulative_energy_j / 3.6e6;
                    total_energy_kwh += energy_kwh;
                    println!(
                        "  {:<8}  {:<10}  {:<8.0}  {:<8.0}  {:<10.1}  {:<12.2}  {:<10}",
                        snap.id,
                        snap.id,
                        0.0_f64, // depart_s not stored in snapshot; use placeholder
                        snap.time_s,
                        snap.total_dist_m / 1000.0,
                        energy_kwh,
                        state_label,
                    );
                }
                let total = snapshots.len() as u32;
                let pct = (100 * trains_arrived).checked_div(total).unwrap_or(0);
                let mean_kwh = total_energy_kwh / total.max(1) as f64;
                println!();
                println!(
                    "  Red: {} trenes | Puntualidad {}% | Bloqueos totales: {} | Tiempo total {:.0} s | Energía media {:.2} kWh",
                    total,
                    pct,
                    block_wait_total,
                    sim.sim_time(),
                    mean_kwh,
                );
            }
        },
        Commands::ImportMsts {
            route_dir,
            out_dir,
            activity,
            consist,
            patch_coords,
        } => {
            let out = out_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            std::fs::create_dir_all(&out)
                .with_context(|| format!("create output dir {}", out.display()))?;

            if patch_coords {
                let track_out = out.join("track.toml");
                let patched = openrailsrs_msts::patch_track_coordinates(&route_dir, &track_out)
                    .map_err(|e| {
                        anyhow::anyhow!("patch coordinates {}: {e}", route_dir.display())
                    })?;
                println!(
                    "✓ track.toml  — patched {patched} node coordinate(s) → {}",
                    track_out.display()
                );
                return Ok(());
            }

            // 1. Import route: TDB → track.toml
            let (track_toml, n_nodes, n_edges) = import_route_with_summary(&route_dir)
                .map_err(|e| anyhow::anyhow!("import route {}: {e}", route_dir.display()))?;
            let track_out = out.join("track.toml");
            std::fs::write(&track_out, &track_toml)
                .with_context(|| format!("write {}", track_out.display()))?;
            println!(
                "✓ track.toml  — {} nodos, {} edges → {}",
                n_nodes,
                n_edges,
                track_out.display()
            );

            // 2. If an activity is given, import it: ACT + PAT → scenario.toml
            if let Some(act_path) = activity {
                let (scenario_toml, act_name, overlay_applied) = if let Some(con) = consist {
                    let con = con
                        .canonicalize()
                        .with_context(|| format!("original formation {}", con.display()))?;
                    let report = openrailsrs_train::ConsistAuditor::new(vec![]).inspect(&con);
                    anyhow::ensure!(
                        report.player_ready(),
                        "{}: {}",
                        con.display(),
                        report.label()
                    );
                    let text = import_activity_with_consist_length(
                        &route_dir,
                        &act_path,
                        &out,
                        report.length_m,
                    )
                    .map_err(|e| anyhow::anyhow!("import activity {}: {e}", act_path.display()))?;
                    let mut scenario: openrailsrs_scenarios::ScenarioFile = toml::from_str(&text)?;
                    scenario.train.consist = con.to_string_lossy().into_owned();
                    let name = scenario.scenario.name.clone();
                    (toml::to_string_pretty(&scenario)?, name, false)
                } else {
                    import_activity_with_summary(&route_dir, &act_path, Some(&out)).map_err(
                        |e| anyhow::anyhow!("import activity {}: {e}", act_path.display()),
                    )?
                };
                let scenario_out = out.join("scenario.toml");
                std::fs::write(&scenario_out, &scenario_toml)
                    .with_context(|| format!("write {}", scenario_out.display()))?;
                println!(
                    "✓ scenario.toml  — \"{}\" → {}{}",
                    act_name,
                    scenario_out.display(),
                    if overlay_applied {
                        " (merged scenario.overlay.toml)"
                    } else {
                        ""
                    }
                );
            } else {
                // Auto-discover any *.act files in route_dir
                let acts: Vec<_> = std::fs::read_dir(&route_dir)
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e.ok())
                    .filter(|e| {
                        e.path()
                            .extension()
                            .map(|x| x.eq_ignore_ascii_case("act"))
                            .unwrap_or(false)
                    })
                    .collect();

                for (i, act_entry) in acts.iter().enumerate() {
                    let act_path = act_entry.path();
                    match import_activity_with_summary(&route_dir, &act_path, Some(&out)) {
                        Ok((scenario_toml, act_name, overlay_applied)) => {
                            let fname = if i == 0 {
                                "scenario.toml".to_string()
                            } else {
                                format!("scenario_{i}.toml")
                            };
                            let scenario_out = out.join(&fname);
                            std::fs::write(&scenario_out, &scenario_toml)
                                .with_context(|| format!("write {}", scenario_out.display()))?;
                            println!(
                                "✓ {}  — \"{}\" → {}{}",
                                fname,
                                act_name,
                                scenario_out.display(),
                                if overlay_applied {
                                    " (merged scenario.overlay.toml)"
                                } else {
                                    ""
                                }
                            );
                        }
                        Err(e) => {
                            eprintln!("  warn: skipping {}: {e}", act_path.display());
                        }
                    }
                }
            }
        }
        Commands::PlayService {
            scenario,
            out_dir,
            frame_dt,
        } => {
            if !service::run(&scenario, &out_dir, frame_dt)? {
                std::process::exit(1);
            }
        }
        Commands::OracleSuite { manifest, out_dir } => {
            if !oracle::run(&manifest, &out_dir)? {
                std::process::exit(1);
            }
        }
        Commands::ShapeDump { file, json } => {
            run_shape_dump(&file, json)?;
        }
        Commands::ShapeObjDump {
            file,
            out,
            lod_distance_m,
        } => {
            run_shape_obj_dump(&file, &out, lod_distance_m)?;
        }
        Commands::WorldDump { file, csv } => {
            run_world_dump(&file, csv.as_deref())?;
        }
        Commands::AceDecode { file, out } => {
            run_ace_decode(&file, &out)?;
        }
        Commands::TexturesDds { input, out_dir } => {
            textures::export_dds(&input, &out_dir)?;
        }
        Commands::TexturesKtx2 {
            input,
            cache_dir,
            rgba,
        } => textures::cache_ktx2(&input, cache_dir.as_deref(), rgba)?,
        Commands::TerrainDump { file, json } => {
            run_terrain_dump(&file, json)?;
        }
        Commands::Batch { scenarios } => {
            use rayon::prelude::*;
            let results: Vec<_> = scenarios
                .par_iter()
                .map(|p| {
                    let res = run_from_scenario_file(p);
                    (p.clone(), res)
                })
                .collect();
            for (p, res) in results {
                match res {
                    Ok(r) => println!(
                        "OK {} reached={}",
                        p.display(),
                        r.metadata.reached_destination
                    ),
                    Err(e) => println!("ERR {}: {e}", p.display()),
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validation_config_from_flags(
    max_velocity_rms: Option<f64>,
    max_velocity_max: Option<f64>,
    max_position_rms: Option<f64>,
    max_position_max: Option<f64>,
    max_energy_rms: Option<f64>,
    max_energy_max: Option<f64>,
    max_throttle_rms: Option<f64>,
    max_throttle_max: Option<f64>,
    max_brake_rms: Option<f64>,
    max_brake_max: Option<f64>,
) -> ValidationConfig {
    ValidationConfig {
        max_velocity_rms,
        max_velocity_max,
        max_position_rms,
        max_position_max,
        max_energy_rms,
        max_energy_max,
        max_throttle_rms,
        max_throttle_max,
        max_brake_rms,
        max_brake_max,
    }
}

fn maybe_validate_scenario(scenario_path: &std::path::Path) -> anyhow::Result<()> {
    let scenario_dir = scenario_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("scenario path has no parent directory"))?;
    let scenario = openrailsrs_scenarios::load_scenario(scenario_path)
        .map_err(|e| anyhow::anyhow!("load scenario for validate: {e}"))?;
    let Some(validate) = scenario.validate else {
        return Ok(());
    };
    let Some(baseline_rel) = validate.baseline_or else {
        return Ok(());
    };
    let baseline_path = scenario_dir.join(baseline_rel);
    let run_csv = scenario_dir.join(&scenario.output.csv);
    if !baseline_path.is_file() {
        anyhow::bail!("validate baseline not found: {}", baseline_path.display());
    }
    if !run_csv.is_file() {
        anyhow::bail!(
            "validate run CSV not found: {} (run sim first)",
            run_csv.display()
        );
    }
    let rep = compare_or_dump_with_run(
        &baseline_path,
        &run_csv,
        &OrColumnMap::default(),
        &validate.thresholds,
        0.1,
    )
    .map_err(|e| anyhow::anyhow!("validate compare-or: {e}"))?;
    print_comparison_report(&rep, "Validate")?;
    if !rep.pass {
        std::process::exit(1);
    }
    Ok(())
}

fn print_comparison_report(rep: &ComparisonReport, title: &str) -> anyhow::Result<()> {
    let status = |p: bool| if p { "PASS ✓" } else { "FAIL ✗" };
    println!(
        "=== {title}: {} vs {} ({}) ===",
        rep.file_a, rep.file_b, rep.time_alignment
    );
    println!(
        "  velocity  rms={:.6}  max={:.6}  mean={:.6}  n={}  {}",
        rep.velocity.rms_diff,
        rep.velocity.max_abs_diff,
        rep.velocity.mean_abs_diff,
        rep.velocity.samples,
        status(rep.velocity_pass)
    );
    println!(
        "  position  rms={:.3}  max={:.3}  mean={:.3}  n={}  {}",
        rep.position.rms_diff,
        rep.position.max_abs_diff,
        rep.position.mean_abs_diff,
        rep.position.samples,
        status(rep.position_pass)
    );
    println!(
        "  energy    rms={:.6}  max={:.6}  mean={:.6}  n={}  {}",
        rep.energy.rms_diff,
        rep.energy.max_abs_diff,
        rep.energy.mean_abs_diff,
        rep.energy.samples,
        status(rep.energy_pass)
    );
    if let Some(th) = &rep.throttle {
        println!(
            "  throttle  rms={:.6}  max={:.6}  mean={:.6}  n={}  {}",
            th.rms_diff,
            th.max_abs_diff,
            th.mean_abs_diff,
            th.samples,
            status(rep.throttle_pass.unwrap_or(true))
        );
    }
    if let Some(br) = &rep.brake {
        println!(
            "  brake     rms={:.6}  max={:.6}  mean={:.6}  n={}  {}",
            br.rms_diff,
            br.max_abs_diff,
            br.mean_abs_diff,
            br.samples,
            status(rep.brake_pass.unwrap_or(true))
        );
    }
    println!("overall: {}", if rep.pass { "PASS" } else { "FAIL" });
    println!("\n--- full report (TOML) ---");
    println!("{}", toml::to_string_pretty(rep)?);
    Ok(())
}

fn print_phase_report(phases: &[PhaseReport]) -> anyhow::Result<()> {
    println!("\n=== Phase diagnostic (OR vs sim) ===");
    for phase in phases {
        println!(
            "  [{}]  velocity rms={:.3} max={:.3}  |  position rms={:.3} max={:.3}  n={}",
            phase.label,
            phase.velocity.rms_diff,
            phase.velocity.max_abs_diff,
            phase.position.rms_diff,
            phase.position.max_abs_diff,
            phase.velocity.samples,
        );
        if let Some(th) = &phase.throttle {
            println!(
                "           throttle rms={:.4} max={:.4}",
                th.rms_diff, th.max_abs_diff
            );
        }
        if let Some(br) = &phase.brake {
            println!(
                "           brake    rms={:.4} max={:.4}",
                br.rms_diff, br.max_abs_diff
            );
        }
    }
    Ok(())
}

fn print_checkpoint_report(points: &[CheckpointDiff]) -> anyhow::Result<()> {
    if points.is_empty() {
        println!("\n=== Checkpoints (OR vs sim) ===\n  (sin checkpoints)");
        return Ok(());
    }
    println!("\n=== Checkpoints (OR vs sim) ===");
    for p in points {
        println!(
            "  t={:>7.2}s | vel OR={:>7.3} sim={:>7.3} | Δv={:>6.3} m/s | dist OR={:>8.3} sim={:>8.3} | Δx={:>6.3} m",
            p.time_s,
            p.or_velocity_mps,
            p.sim_velocity_mps,
            p.velocity_abs_diff,
            p.or_distance_m,
            p.sim_distance_m,
            p.position_abs_diff,
        );
    }
    Ok(())
}

fn run_shape_dump(file: &std::path::Path, json: bool) -> anyhow::Result<()> {
    use openrailsrs_formats::ShapeFile;

    let shape = ShapeFile::from_path(file)
        .map_err(|e| anyhow::anyhow!("parse shape {}: {e}", file.display()))?;

    let lod_count = shape.lod_controls.len();
    let distance_levels: usize = shape
        .lod_controls
        .iter()
        .map(|c| c.distance_levels.len())
        .sum();
    let primitive_count: usize = shape
        .lod_controls
        .iter()
        .flat_map(|c| &c.distance_levels)
        .flat_map(|dl| &dl.sub_objects)
        .map(|so| so.primitives.len())
        .sum();
    let triangle_count: usize = shape
        .lod_controls
        .iter()
        .flat_map(|c| &c.distance_levels)
        .flat_map(|dl| &dl.sub_objects)
        .flat_map(|so| &so.primitives)
        .map(|p| p.triangle_count())
        .sum();
    let texture_count = shape.texture_filenames.len();
    let prim_state_count = shape.prim_states.len();
    let matrix_count = shape.matrices.len();
    let point_count = shape.points.len();
    let normal_count = shape.normals.len();
    let uv_count = shape.uvs.len();

    if json {
        let prim_states: Vec<_> = shape
            .prim_states
            .iter()
            .enumerate()
            .map(|(i, ps)| {
                serde_json::json!({
                    "index": i,
                    "name": ps.name,
                    "flags": ps.flags,
                    "shader_idx": ps.shader_idx,
                    "texture_idx": ps.texture_idx,
                    "tex_indices": ps.tex_indices,
                    "vertex_state_idx": ps.vertex_state_idx,
                    "z_bias": ps.z_bias,
                    "alpha_test_mode": ps.alpha_test_mode,
                    "z_buf_mode": ps.z_buf_mode,
                })
            })
            .collect();
        let value = serde_json::json!({
            "file": file.display().to_string(),
            "lod_controls": lod_count,
            "distance_levels": distance_levels,
            "primitives": primitive_count,
            "triangles": triangle_count,
            "points": point_count,
            "normals": normal_count,
            "uvs": uv_count,
            "prim_states": prim_state_count,
            "textures": texture_count,
            "texture_filenames": shape.texture_filenames,
            "shader_names": shape.shader_names,
            "prim_state_details": prim_states,
            "matrices": matrix_count,
            "lod_details": shape.lod_controls.iter().map(|control| {
                control.distance_levels.iter().map(|level| {
                    serde_json::json!({
                        "selection_m": level.selection_m,
                        "sub_objects": level.sub_objects.iter().map(|sub| {
                            sub.primitives.iter().map(|prim| {
                                serde_json::json!({"prim_state_idx": prim.prim_state_idx,
                                    "triangles": prim.triangle_count()})
                            }).collect::<Vec<_>>()
                        }).collect::<Vec<_>>()
                    })
                }).collect::<Vec<_>>()
            }).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("=== shape-dump: {} ===", file.display());
        println!("  lod_controls       : {lod_count}");
        println!("  distance_levels    : {distance_levels}");
        println!("  primitives         : {primitive_count}");
        println!("  triangles          : {triangle_count}");
        println!("  points/normals/uvs : {point_count}/{normal_count}/{uv_count}");
        println!("  prim_states        : {prim_state_count}");
        println!("  matrices           : {matrix_count}");
        println!("  textures           : {texture_count}");
        if !shape.shader_names.is_empty() {
            println!("  shaders            : {}", shape.shader_names.len());
            for (i, name) in shape.shader_names.iter().enumerate() {
                println!("    shader[{i}] {name}");
            }
        }
        for (i, name) in shape.texture_filenames.iter().enumerate() {
            println!("    [{i}] {name}");
        }
        if !shape.points.is_empty() {
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for p in &shape.points {
                for (i, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                    min[i] = min[i].min(v);
                    max[i] = max[i].max(v);
                }
            }
            println!(
                "  raw points AABB    : x[{:.2},{:.2}] y[{:.2},{:.2}] z[{:.2},{:.2}]  ext=({:.2},{:.2},{:.2})",
                min[0],
                max[0],
                min[1],
                max[1],
                min[2],
                max[2],
                max[0] - min[0],
                max[1] - min[1],
                max[2] - min[2],
            );
        }
        for (li, control) in shape.lod_controls.iter().enumerate() {
            for (di, level) in control.distance_levels.iter().enumerate() {
                let mut min = [f64::INFINITY; 3];
                let mut max = [f64::NEG_INFINITY; 3];
                let mut refs = 0usize;
                for so in &level.sub_objects {
                    for prim in &so.primitives {
                        for &vi in &prim.vertex_indices {
                            let Some(vtx) = so.vertices.get(vi as usize) else {
                                continue;
                            };
                            let Some(p) = shape.points.get(vtx.point_idx as usize) else {
                                continue;
                            };
                            refs += 1;
                            for (i, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                                min[i] = min[i].min(v);
                                max[i] = max[i].max(v);
                            }
                        }
                    }
                }
                if refs > 0 {
                    println!(
                        "  LOD[{li}.{di}] sel={:.0}m drawn-AABB z[{:.2},{:.2}] ext=({:.2},{:.2},{:.2})",
                        level.selection_m,
                        min[2],
                        max[2],
                        max[0] - min[0],
                        max[1] - min[1],
                        max[2] - min[2],
                    );
                }
            }
        }
    }
    Ok(())
}

fn run_shape_obj_dump(
    file: &std::path::Path,
    out: &std::path::Path,
    lod_distance_m: Option<f32>,
) -> anyhow::Result<()> {
    openrailsrs_bevy_scenery::shapes::write_shape_wavefront_from_path(file, out, lod_distance_m)
        .map_err(anyhow::Error::msg)?;
    let bytes = std::fs::metadata(out)?.len();
    println!(
        "✓ shape-obj-dump: {} → {} ({bytes} bytes, lod_distance_m={lod_distance_m:?})",
        file.display(),
        out.display(),
    );
    Ok(())
}

fn run_world_dump(file: &std::path::Path, csv: Option<&std::path::Path>) -> anyhow::Result<()> {
    use openrailsrs_formats::WorldFile;
    use std::collections::BTreeMap;

    let world = WorldFile::from_path(file)
        .map_err(|e| anyhow::anyhow!("parse world {}: {e}", file.display()))?;

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for item in &world.items {
        *counts.entry(item.kind()).or_insert(0) += 1;
    }

    println!(
        "=== world-dump: {} (tile {},{}) ===",
        file.display(),
        world.tile_x,
        world.tile_z
    );
    if counts.is_empty() {
        println!("  (no items)");
    } else {
        for (kind, n) in &counts {
            println!("  {kind:<10} = {n}");
        }
    }
    println!("  total = {}", world.items.len());

    if let Some(csv_path) = csv {
        if let Some(parent) = csv_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let mut writer = csv::Writer::from_path(csv_path)
            .map_err(|e| anyhow::anyhow!("open csv {}: {e}", csv_path.display()))?;
        writer.write_record(["kind", "uid", "file_name", "x", "y", "z"])?;
        for item in &world.items {
            let kind = item.kind();
            let uid = item.uid().map(|u| u.to_string()).unwrap_or_default();
            let file_name = item.file_name().unwrap_or("").to_string();
            let pos = item.position().unwrap_or_default();
            writer.write_record([
                kind,
                &uid,
                &file_name,
                &format!("{:.6}", pos.x),
                &format!("{:.6}", pos.y),
                &format!("{:.6}", pos.z),
            ])?;
        }
        writer.flush()?;
        println!("  csv → {}", csv_path.display());
    }
    Ok(())
}

fn run_ace_decode(file: &std::path::Path, out: &std::path::Path) -> anyhow::Result<()> {
    let ace = openrailsrs_ace::read_ace(file)
        .map_err(|e| anyhow::anyhow!("decode ace {}: {e}", file.display()))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    openrailsrs_ace::write_png(&ace, out)
        .map_err(|e| anyhow::anyhow!("write png {}: {e}", out.display()))?;
    println!(
        "=== ace-decode: {} ({}x{}, {}, {} mips) → {} ===",
        file.display(),
        ace.width,
        ace.height,
        ace.format.as_str(),
        ace.mips_count,
        out.display()
    );
    Ok(())
}

fn run_terrain_dump(file: &std::path::Path, json: bool) -> anyhow::Result<()> {
    use openrailsrs_formats::{TerrainFile, build_tile_mesh_data, read_f_raw, read_y_raw};

    let tile = TerrainFile::from_path(file)
        .map_err(|e| anyhow::anyhow!("parse terrain {}: {e}", file.display()))?;
    let raw_path = tile.y_raw_path(file);
    let grid = read_y_raw(&raw_path, &tile.samples)
        .map_err(|e| anyhow::anyhow!("read {}: {e}", raw_path.display()))?;

    let min_h = grid
        .elevations
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let max_h = grid
        .elevations
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let mesh = build_tile_mesh_data(&grid, tile.samples.sample_size);
    let patch_set = tile.primary_patch_set();
    let patch_count = patch_set.map(|s| s.patches.len()).unwrap_or(0);
    let f_raw_path = tile.f_raw_path(file);
    let hidden = if tile.samples.f_buffer_file.trim().is_empty() {
        None
    } else {
        read_f_raw(&f_raw_path, &tile.samples).ok()
    };
    let hidden_vertices = hidden.as_ref().map(|f| f.hidden_count()).unwrap_or(0);
    let textures: Vec<String> = tile
        .shaders
        .iter()
        .flat_map(|s| s.texslots.iter().map(|t| t.filename.clone()))
        .collect();

    if json {
        let payload = serde_json::json!({
            "tile_x": tile.tile_x,
            "tile_z": tile.tile_z,
            "nsamples": tile.samples.nsamples,
            "sample_size_m": tile.samples.sample_size,
            "sample_floor": tile.samples.sample_floor,
            "sample_scale": tile.samples.sample_scale,
            "y_raw": raw_path.display().to_string(),
            "f_raw": if tile.samples.f_buffer_file.is_empty() { None } else { Some(f_raw_path.display().to_string()) },
            "elevation_min_m": min_h,
            "elevation_max_m": max_h,
            "vertices": mesh.positions.len(),
            "triangles": mesh.indices.len() / 3,
            "shader_count": tile.shaders.len(),
            "patch_count": patch_count,
            "hidden_vertices": hidden_vertices,
            "textures": textures,
            "shaders": tile.shaders.iter().map(|shader| serde_json::json!({
                "name": shader.name,
                "textures": shader.texslots.iter().map(|slot| &slot.filename).collect::<Vec<_>>(),
                "uv_calcs": shader.uvcalcs.iter().map(|calc| [calc.a as f64, calc.b as f64, calc.c as f64, calc.d]).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "patches": patch_set.map(|set| set.patches.iter().map(|patch| serde_json::json!({
                "flags": patch.flags,
                "center": [patch.center_x, patch.average_y, patch.center_z],
                "radius_m": patch.radius_m,
                "shader_index": patch.shader_index,
                "uv_transform": [patch.x, patch.y, patch.w, patch.b, patch.c, patch.h],
            })).collect::<Vec<_>>()).unwrap_or_default(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!(
            "=== terrain-dump: {} (tile {},{}; {}×{} samples @ {} m) ===",
            file.display(),
            tile.tile_x,
            tile.tile_z,
            tile.samples.nsamples,
            tile.samples.nsamples,
            tile.samples.sample_size
        );
        println!("  y_raw      : {}", raw_path.display());
        if !tile.samples.f_buffer_file.is_empty() {
            println!("  f_raw      : {}", f_raw_path.display());
        }
        println!("  elevation  : {min_h:.2} .. {max_h:.2} m");
        println!(
            "  mesh       : {} vertices, {} triangles (legacy merged tile)",
            mesh.positions.len(),
            mesh.indices.len() / 3
        );
        println!("  shaders    : {}", tile.shaders.len());
        println!("  patches    : {patch_count}");
        println!("  hidden vtx : {hidden_vertices}");
        if !textures.is_empty() {
            println!("  textures   : {}", textures.join(", "));
        }
    }
    Ok(())
}

fn print_engine_cab_summary(eng_path: &std::path::Path, cab: &openrailsrs_formats::EngineCabView) {
    if cab.cab_view_file.is_none()
        && cab.orts_3d_cab_shape.is_none()
        && cab.orts_3d_cab_head_pos_m.is_none()
    {
        println!("  cab: (none)");
        return;
    }
    println!("  cab:");
    if let Some(ref path) = cab.cab_view_file {
        println!("    CabView: {path}");
    }
    if let Some(ref shape) = cab.orts_3d_cab_shape {
        println!("    ORTS3DCabFile: {shape}");
    }
    if let Some(head) = cab.orts_3d_cab_head_pos_m {
        println!(
            "    ORTS3DCabHeadPos: ({:.3}, {:.3}, {:.3})",
            head[0], head[1], head[2]
        );
    }
    if let Some(dir) = cab.start_direction_deg {
        println!(
            "    StartDirection: ({:.1}, {:.1}, {:.1}) deg",
            dir[0], dir[1], dir[2]
        );
    }
    if let Some(limit) = cab.rotation_limit_deg {
        println!(
            "    RotationLimit: ({:.1}, {:.1}, {:.1}) deg",
            limit[0], limit[1], limit[2]
        );
    }
    if cab.viewpoints.len() > 1 {
        println!("    viewpoints: {}", cab.viewpoints.len());
    }
    if !cab.head_out_m.is_empty() {
        println!("    HeadOut points: {}", cab.head_out_m.len());
    }
    if let Some(trainset_root) = eng_path.parent()
        && let Some(assets) = resolve_cab_assets(trainset_root, cab)
    {
        println!("    resolved shape: {}", assets.shape_path.display());
        println!("    resolved cvf:   {}", assets.cvf_path.display());
    }
}

fn print_cab_control_summary(index: usize, control: &CabControl) {
    match control {
        CabControl::MultiStateDisplay {
            control_type,
            graphic,
            states,
            position,
        } => println!(
            "    [{index}] MultiStateDisplay {} graphic={graphic} states={} @ ({:.0},{:.0})",
            control_type.as_str(),
            states.len(),
            position.x,
            position.y,
        ),
        CabControl::Dial {
            control_type,
            graphic,
            position,
            dial,
        } => println!(
            "    [{index}] Dial {} graphic={graphic} scale={:.0}..{:.0} deg={:.0}..{:.0} @ ({:.0},{:.0})",
            control_type.as_str(),
            dial.scale_min,
            dial.scale_max,
            dial.from_degree,
            dial.to_degree,
            position.x,
            position.y,
        ),
        CabControl::Digital {
            control_type,
            digital,
            position,
        } => println!(
            "    [{index}] Digital {} units={} @ ({:.0},{:.0})",
            control_type.as_str(),
            digital.units.as_deref().unwrap_or("-"),
            position.x,
            position.y,
        ),
        CabControl::Gauge {
            control_type,
            gauge,
            position,
            ..
        } => println!(
            "    [{index}] Gauge {} style={} ori={} @ ({:.0},{:.0})",
            control_type.as_str(),
            gauge.style.as_deref().unwrap_or("-"),
            gauge.orientation,
            position.x,
            position.y,
        ),
        CabControl::Screen {
            control_type,
            graphic,
            position,
            hide_if_disabled,
            ..
        } => println!(
            "    [{index}] Screen {} graphic={graphic} hide_if_disabled={hide_if_disabled} @ ({:.0},{:.0})",
            control_type.as_str(),
            position.x,
            position.y,
        ),
        CabControl::TwoStateDisplay {
            control_type,
            graphic,
            position,
            frames,
            ..
        } => println!(
            "    [{index}] TwoStateDisplay {} graphic={graphic} frames={} @ ({:.0},{:.0})",
            control_type.as_str(),
            frames.frames_count,
            position.x,
            position.y,
        ),
        CabControl::TriStateDisplay {
            control_type,
            graphic,
            position,
            frames,
            ..
        } => println!(
            "    [{index}] TriStateDisplay {} graphic={graphic} frames={} @ ({:.0},{:.0})",
            control_type.as_str(),
            frames.frames_count,
            position.x,
            position.y,
        ),
        CabControl::Lever {
            control_type,
            graphic,
            position,
            frames,
            ..
        } => {
            let pos = position
                .as_ref()
                .map(|p| format!("({:.0},{:.0})", p.x, p.y))
                .unwrap_or_else(|| "(3D)".into());
            println!(
                "    [{index}] Lever {} graphic={graphic} frames={}x{} count={} @ {pos}",
                control_type.as_str(),
                frames.frames_x,
                frames.frames_y,
                frames.frames_count,
            );
        }
        CabControl::Unknown { kind } => {
            println!("    [{index}] Unknown ({kind})");
        }
    }
}
