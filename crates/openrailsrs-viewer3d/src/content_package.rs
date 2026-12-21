//! Author-package requirements use only their own files and explicitly linked
//! original installations. Dependency URLs never trigger automatic downloads.
use std::path::{Component, Path, PathBuf};

fn relative(value: &str, root: bool) -> bool {
    (root && value == ".")
        || (!value.is_empty()
            && !value.contains(['\\', ':'])
            && value.split('/').all(|part| !part.is_empty() && part != ".")
            && !value.chars().any(char::is_control)
            && !Path::new(value).is_absolute()
            && Path::new(value)
                .components()
                .all(|c| matches!(c, Component::Normal(_))))
}

pub(crate) fn check_dependencies(source: &Path) -> Result<(), String> {
    check_with(source, &openrailsrs_formats::resource_links::configured())
}

fn check_with(source: &Path, shared: &[PathBuf]) -> Result<(), String> {
    for parent in source.ancestors().skip(1).take(16) {
        let path = parent.join("openrailsrs-content.json");
        let Ok(info) = path.symlink_metadata() else {
            continue;
        };
        if info.file_type().is_symlink() || !info.is_file() || info.len() > 8 * 1024 * 1024 {
            return Err("Metadatos de paquete inválidos".into());
        }
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|_| "Metadatos de paquete inválidos")?;
        let Some(manifest) = value.get("package_manifest") else {
            return Ok(());
        };
        if manifest["format"] != "openrailsrs-package" || manifest["format_version"] != 1 {
            return Err("Formato de paquete no admitido".into());
        }
        let root = value["package_root"].as_str().ok_or("Paquete sin raíz")?;
        if !relative(root, true) {
            return Err("Raíz de paquete inválida".into());
        }
        let directory = parent.canonicalize().map_err(|e| e.to_string())?;
        let root = directory
            .join(root)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !root.starts_with(&directory) {
            return Err("Raíz de paquete fuera de su instalación".into());
        }
        let Some(dependencies) = manifest.get("dependencies") else {
            return Ok(());
        };
        let dependencies = dependencies
            .as_array()
            .filter(|d| d.len() <= 16)
            .ok_or("Dependencias de paquete inválidas")?;
        for dependency in dependencies {
            let name = dependency["name"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 1024)
                .ok_or("Dependencia sin nombre")?;
            let instructions = dependency["instructions"]
                .as_str()
                .filter(|s| s.len() <= 4096)
                .ok_or("Dependencia sin instrucciones")?;
            let files = dependency["files"]
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= 64)
                .ok_or("Dependencia sin archivos")?;
            for file in files {
                let file = file
                    .as_str()
                    .filter(|s| s.len() <= 2048 && relative(s, false))
                    .ok_or("Archivo de dependencia inválido")?;
                if !matches!(file.split('/').next(), Some("TRAINS" | "ROUTES" | "GLOBAL")) {
                    return Err("Archivo de dependencia fuera del contenido nativo".into());
                }
                let requested = Path::new("/package").join(file);
                let found = openrailsrs_formats::resource_links::resolve_with(
                    &requested,
                    std::slice::from_ref(&root),
                )
                .or_else(|| openrailsrs_formats::resource_links::resolve_with(&requested, shared));
                if found.is_none() {
                    return Err(format!(
                        "Falta dependencia «{name}»: {file}. {instructions}"
                    ));
                }
            }
        }
        return Ok(());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependencies_use_only_explicit_roots_and_never_copy_original_resources() {
        let tmp = tempfile::tempdir().unwrap();
        let package = tmp.path().join("package");
        let source = package.join("Author/TRAINS/CONSISTS/train.con");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, "original consist").unwrap();
        let file = "TRAINS/TRAINSET/SERIES2000/CABVIEW/original.cvf";
        let metadata = serde_json::json!({"package_root":"Author", "package_manifest":{
            "format":"openrailsrs-package", "format_version":1, "dependencies":[{
                "name":"Cabina original", "instructions":"Vinculá tu instalación original desde Biblioteca.", "files":[file]}]}});
        std::fs::write(
            package.join("openrailsrs-content.json"),
            metadata.to_string(),
        )
        .unwrap();
        let error = check_with(&source, &[]).unwrap_err();
        assert!(error.contains("SERIES2000") && error.contains("Vinculá"));
        let original = tmp.path().join("my-original");
        let asset = original.join(file);
        std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
        std::fs::write(&asset, "private original cab").unwrap();
        assert!(
            check_with(&source, &[]).is_err(),
            "No search of unrelated sibling folders"
        );
        check_with(&source, std::slice::from_ref(&original)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&asset).unwrap(),
            "private original cab"
        );
        assert!(!package.join("Author").join(file).exists());
        #[cfg(unix)]
        {
            std::fs::remove_file(&asset).unwrap();
            let outside = tmp.path().join("outside.cvf");
            std::fs::write(&outside, "outside").unwrap();
            std::os::unix::fs::symlink(outside, &asset).unwrap();
            assert!(check_with(&source, &[original]).is_err());
        }
    }
}
