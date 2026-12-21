#!/usr/bin/env bash
# Verificación local y en CI: formato, lints, tests y build del workspace.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

# Historical CLI integration suites publish their traces into examples. Preserve
# the player's existing results even when a test, build or oracle fails.
mkdir -p "$ROOT/tmp"
CHECK_TRACE_PARENT="$(mktemp -d "$ROOT/tmp/check-traces.XXXXXX")"
CHECK_TRACE_SNAPSHOT="$CHECK_TRACE_PARENT/snapshot"
python3 scripts/preserve_example_outputs.py snapshot "$CHECK_TRACE_SNAPSHOT"
restore_check_traces() {
    local check_status=$?
    if ! python3 scripts/preserve_example_outputs.py restore "$CHECK_TRACE_SNAPSHOT"; then
        echo "No se pudieron restaurar las trazas; copia conservada en $CHECK_TRACE_SNAPSHOT" >&2
        exit 1
    fi
    rm -rf -- "$CHECK_TRACE_PARENT"
    exit "$check_status"
}
trap restore_check_traces EXIT

# Match the playable launcher and share one compact Bevy build across checks.
export CARGO_PROFILE_DEV_OPT_LEVEL="${CARGO_PROFILE_DEV_OPT_LEVEL:-1}"
export CARGO_PROFILE_TEST_OPT_LEVEL="${CARGO_PROFILE_TEST_OPT_LEVEL:-1}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
export CARGO_PROFILE_DEV_STRIP="${CARGO_PROFILE_DEV_STRIP:-symbols}"
export CARGO_PROFILE_TEST_STRIP="${CARGO_PROFILE_TEST_STRIP:-symbols}"
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
export OPENRAILSRS_DISABLE_AUDIO=1
# Clear session/visual overrides that leak into unit tests (view radius, camera, screenshots).
unset OPENRAILSRS_FOLLOW OPENRAILSRS_CAM_YAW OPENRAILSRS_CAM_PITCH OPENRAILSRS_CAM_DIST
unset OPENRAILSRS_VIEW_RADIUS_M OPENRAILSRS_VISIBLE_RADIUS_M
unset OPENRAILSRS_SCREENSHOT OPENRAILSRS_SCREENSHOT_DELAY_S OPENRAILSRS_SCREENSHOT_READY_FRAMES
unset OPENRAILSRS_SCREENSHOT_AFTER_READY OPENRAILSRS_WINDOW_WIDTH OPENRAILSRS_WINDOW_HEIGHT
unset OPENRAILSRS_SCREENSHOT_MENU
unset OPENRAILSRS_SCREENSHOT_MENU_PAGE
unset OPENRAILSRS_SCREENSHOT_MENU_CONSIST
unset OPENRAILSRS_SCREENSHOT_MIN_ODOMETER_M OPENRAILSRS_SCREENSHOT_PAUSE_AT_TARGET
unset OPENRAILSRS_SCREENSHOT_DURING_LIGHTNING
unset OPENRAILSRS_SCREENSHOT_AFTER_SERVICE
unset OPENRAILSRS_FOG_VISIBILITY_M
unset OPENRAILSRS_WEATHER
unset OPENRAILSRS_TEXTURE_UPLOAD
unset OPENRAILSRS_TEXTURE_CACHE OPENRAILSRS_RESOURCES
unset OPENRAILSRS_REAL_TIME OPENRAILSRS_REAL_WEATHER
unset OPENRAILSRS_WEATHER_EXECUTION OPENRAILSRS_WEATHER_PARTICLE_BUDGET OPENRAILSRS_RENDERER
unset OPENRAILSRS_TRAIN_EFFECT_EXECUTION
unset OPENRAILSRS_FOG_QUALITY OPENRAILSRS_TRAIN_MOTION OPENRAILSRS_CAPTURE_HEADLIGHTS
unset OPENRAILSRS_WEATHER_PROFILE OPENRAILSRS_WEATHER_SEED OPENRAILSRS_WEATHER_PHASE_S OPENRAILSRS_WEATHER_QUALITY
unset OPENRAILSRS_WEATHER_PACE
unset OPENRAILSRS_DEV_TOOLS OPENRAILSRS_DEV_INSPECTOR OPENRAILSRS_FRAMEPACE OPENRAILSRS_DIAGNOSTICS_OUT
unset OPENRAILSRS_SCENERY_PROFILE OPENRAILSRS_CAMERA_JOURNEY OPENRAILSRS_TRAIN_EFFECTS_ENABLED
unset OPENRAILSRS_SCENERY_QUALITY OPENRAILSRS_DEV_INSPECTOR_SELECT OPENRAILSRS_CAPTURE_WIPER
unset OPENRAILSRS_TCS_SCRIPT OPENRAILSRS_TCS_HOST_DLL OPENRAILSRS_TCS_TYPE OPENRAILSRS_VISUAL_FAULT
unset OPENRAILSRS_CAPTURE_OR_FOCUS OPENRAILSRS_LOOK_YAW OPENRAILSRS_LOOK_PITCH
unset OPENRAILSRS_CAPTURE_SOLAR_DIRECTION
unset OPENRAILSRS_CAPTURE_SANDER
unset OPENRAILSRS_CAPTURE_EQUIPMENT OPENRAILSRS_CAPTURE_BUG_REPORT
unset OPENRAILSRS_CAPTURE_ACTIONS OPENRAILSRS_SHADER_DIAGNOSTICS
unset OPENRAILSRS_CAPTURE_START_PAUSED
unset OPENRAILSRS_SOAK_SECONDS OPENRAILSRS_SOAK_OUT OPENRAILSRS_SOAK_ROUTES
unset OPENRAILSRS_NETWORK_HOST OPENRAILSRS_NETWORK_JOIN OPENRAILSRS_NETWORK_IDENTITY
unset OPENRAILSRS_NETWORK_ROLE OPENRAILSRS_NETWORK_TRAIN OPENRAILSRS_NETWORK_KEY_FILE OPENRAILSRS_NETWORK_RESTORE
unset OPENRAILSRS_WORLD_GPU_CULLING OPENRAILSRS_WORLD_OCCLUSION OPENRAILSRS_PROGRESSIVE_MIPS

echo "==> rustfmt (cargo fmt --check)"
cargo fmt --all -- --check

echo "==> clippy (-D warnings)"
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings

echo "==> tests"
# Serial: several suites share process-global counters and environment variables.
# Project regressions share one Bevy feature set.
cargo test --locked --workspace --all-features --no-fail-fast -- --test-threads=1

echo "==> playable services and default train in an empty packaged profile"
python3 scripts/public_media.py
python3 scripts/check_playable_bundle.py

echo "==> bounded external-input mutations (owned seeds; no network/GPU)"
mkdir -p tmp
fuzz_check_output="$(mktemp -d tmp/fuzz-check.XXXXXX)"
cargo run --locked -p openrailsrs-fuzz -- --runs 64 --seed 1612026 --out "$fuzz_check_output/rust"
python3 scripts/fuzz_content.py --runs 64 --seed 1612026 --out "$fuzz_check_output/installer"

# Excluded vendor crates retain their own features; select only CPU regression modules.
echo "==> pinned Bevy lifecycle regressions (no GPU)"
cargo test --locked --manifest-path vendor/bevy_render/Cargo.toml --target-dir target --lib regressions -- --test-threads=1
cargo test --locked -p bevy_core_pipeline --lib regressions -- --test-threads=1

echo "==> native service capture integrity and replay regressions"
python3 -m unittest discover -s scripts -p test_service_capture.py
python3 -m unittest discover -s scripts -p test_brake_supply_reference.py
python3 -m unittest discover -s scripts -p test_rolling_stock_oracles.py
python3 -m unittest discover -s scripts -p test_coupling_reference.py
python3 -m unittest discover -s scripts -p test_signal_reference.py
python3 -m unittest discover -s scripts -p test_operational_oracles.py
python3 scripts/test_track_sound_drive_evidence.py
python3 -m unittest discover -s scripts -p test_cab_reference.py
python3 -m unittest discover -s scripts -p test_parser_reference.py
python3 -m unittest discover -s scripts -p test_activity_parameters.py
python3 -m unittest discover -s scripts -p test_scenery_oracle.py
python3 -m unittest discover -s scripts -p test_weather_execution.py
python3 -m unittest discover -s scripts -p test_viewer_benchmark.py
python3 -m unittest discover -s scripts -p test_viewer_soak.py
python3 -m unittest discover -s scripts -p test_check_perf_contract.py
python3 -m unittest discover -s scripts -p test_player_menu.py
python3 -m unittest discover -s scripts -p test_weather_journey.py
python3 -m unittest discover -s scripts -p test_train_effects.py
python3 -m unittest discover -s scripts -p test_train_atmosphere.py
python3 -m unittest discover -s scripts -p test_native_pilot.py
python3 -m unittest discover -s scripts -p test_mitre_service.py
python3 -m unittest discover -s scripts -p test_official_content.py
python3 -m unittest discover -s scripts -p test_content_url.py
python3 -m unittest discover -s scripts -p test_content_package.py
python3 -m unittest discover -s scripts -p test_fuzz_content.py
python3 -m unittest discover -s scripts -p test_website.py
python3 -m unittest discover -s scripts -p test_packaging.py
python3 -m unittest discover -s scripts -p test_formation_physics.py
python3 -m unittest discover -s scripts -p test_visual_goldens.py
python3 -m unittest discover -s scripts -p test_station_cameras.py
python3 -m unittest discover -s scripts -p test_batch_comparisons.py
python3 -m unittest discover -s scripts -p test_streaming_cab.py
python3 scripts/build_website.py --check

if [[ -n "${OPENRAILSRS_NATIVE_ROUTE:-}" ]]; then
    echo "==> native platform geometry and continuous train motion"
    cargo test --locked --workspace --all-features native_service_ -- --ignored --nocapture --test-threads=1
fi

echo "==> build"
cargo build --locked --workspace --all-features
if [[ -n "${OPENRAILSRS_NATIVE_ROUTE:-}" ]]; then
    python3 scripts/run_scenery_oracle.py --route-root "$OPENRAILSRS_NATIVE_ROUTE"
fi

echo "==> pinned Open Rails acceptance oracles"
python3 scripts/run_oracles.py
python3 scripts/run_oracles.py --suite service --out-dir tmp/service-parity-check
python3 scripts/run_oracles.py --suite class47 --out-dir tmp/class47-parity-check

echo "==> complete station service"
target/debug/openrailsrs play-service examples/chiltern_local/scenario.toml --out-dir tmp/service-check

echo "OK: check.sh completó sin errores."
