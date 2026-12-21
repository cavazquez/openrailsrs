"""Exercise the actual packaged inventory with an empty profile in CI."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CASE = "player_launch::playable_catalogue::tests::a_pristine_installed_bundle_offers_only_launchable_services"


def check(report):
    services = report["playable_services"]
    selected = report["initial_selection"]
    if (report["pending"] or report["services_checked"] != report["services_total"]
            or not services or not report["visible_routes"]
            or any(not entry["train"] for entry in services)
            or selected["selected_service"] not in {entry["source"] for entry in services}):
        raise ValueError("El catálogo debe terminar con un tren jugable por servicio y un inicio válido")
    return len(services), report["services_total"]


def main():
    with tempfile.TemporaryDirectory(prefix="catalogue-") as tmp:
        base = Path(tmp)
        # Use the same resource selection as both release formats. Do not copy
        # executables or the user's profile to run an inventory-only test.
        import package_linux
        shared = base / "share/openrailsrs"
        package_linux.copy_resources(shared)
        report = base / "catalogue.json"
        env = {k: v for k, v in os.environ.items() if not k.startswith("OPENRAILSRS_")}
        env.update(OPENRAILSRS_TEST_BUNDLE=str(shared), OPENRAILSRS_PLAYER_DIR=str(base/"profile"),
                   OPENRAILSRS_TEST_CATALOGUE_REPORT=str(report), OPENRAILSRS_DISABLE_AUDIO="1")
        subprocess.run(["cargo", "test", "--locked", "--workspace", "--all-features",
                        "--lib", CASE, "--", "--ignored", "--exact", "--test-threads=1"],
                       cwd=ROOT, env=env, check=True)
        # Also fail if the test name changed and cargo silently ran zero tests.
        playable, total = check(json.loads(report.read_text()))
        print(f"{playable}/{total} servicios jugables con un perfil vacío")


if __name__ == "__main__":
    main()
