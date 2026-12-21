//! Give each invocation its own outputs, including tests in the same binary.
//! Only copy the inputs, so stale run files can never satisfy an assertion.
use std::{
    fs,
    path::{Path, PathBuf},
};

fn copy_inputs(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("run") || name.to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            copy_inputs(&entry.path(), &dst.join(name));
        } else if kind.is_file() {
            fs::copy(entry.path(), dst.join(name)).unwrap();
        }
    }
}

pub fn chiltern() -> (tempfile::TempDir, PathBuf) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let dir = tempfile::tempdir().unwrap();
    let scenario = dir.path().join("chiltern");
    copy_inputs(&src.join("chiltern"), &scenario);
    for name in [
        "chiltern_birmingham",
        "chiltern_brake_coast",
        "chiltern_fullthrottle",
        "chiltern_throttle50",
        "chiltern_throttle75",
    ] {
        let baseline = format!("baselines/{name}");
        if src.join(&baseline).is_dir() {
            copy_inputs(&src.join(&baseline), &dir.path().join(&baseline));
        }
    }
    (dir, scenario)
}
