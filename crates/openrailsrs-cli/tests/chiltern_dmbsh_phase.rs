//! OR-P13: Chiltern phase 40–65 s (second motor / acceleration window).

mod fixtures;

use openrailsrs_validate::{OrColumnMap, compare_or_dump_phases, phase_report_passes};

#[test]
fn chiltern_phase_40_65s_within_or_threshold() {
    let (_fixture, chiltern) = fixtures::chiltern();
    if !chiltern.join("track.toml").exists() {
        return;
    }
    let baseline = chiltern.join("../baselines/chiltern_birmingham/or_evaluation_speed.csv");
    let run_csv = chiltern.join("run.csv");
    let mut driver =
        openrailsrs_sim::ScriptedDriver::from_csv(chiltern.join("driver_or.csv")).expect("driver");
    openrailsrs_sim::run_from_scenario_file_with_driver(
        &chiltern.join("scenario.toml"),
        &mut driver,
    )
    .expect("full Chiltern trace");

    let phases = compare_or_dump_phases(
        &baseline,
        &run_csv,
        &OrColumnMap::default(),
        &[0.0, 40.0, 65.0, 136.0],
        0.1,
    )
    .expect("compare phases");

    let phase = phases
        .iter()
        .find(|p| p.label.contains("40") && p.label.contains("65"))
        .expect("40-65 s phase");
    let config = openrailsrs_validate::ValidationConfig {
        max_velocity_rms: Some(0.35),
        ..Default::default()
    };
    assert!(
        phase_report_passes(phase, &config),
        "OR-P13 phase 40-65 s failed: vel_rms={:.3} max={:.3}",
        phase.velocity.rms_diff,
        phase.velocity.max_abs_diff
    );
}
