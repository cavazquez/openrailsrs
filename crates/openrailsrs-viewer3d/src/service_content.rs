//! Cached launcher labels and scenery presence checks. Presence is not a
//! whole-route rendering or compatibility certificate.
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Clone, Debug, Default)]
pub struct ServiceContent {
    pub laboratory: bool,
    pub world: bool,
    pub terrain: bool,
    pub metadata_error: bool,
}

#[derive(Deserialize)]
struct Metadata {
    version: u32,
    kind: String,
    #[serde(default)]
    laboratory_scenarios: Vec<String>,
}

impl ServiceContent {
    pub fn inspect(source: &Path, graph: &Path, native: Option<&Path>, activity: bool) -> Self {
        let root = native.unwrap_or(graph);
        let mut result = Self {
            world: has_files(&root.join("WORLD"), &["w"]),
            terrain: has_files(&root.join("TILES"), &["t"])
                || has_files(&root.join("TERRAIN"), &["y", "t"]),
            ..Self::default()
        };
        if activity {
            return result;
        }
        for parent in source.ancestors().skip(1).take(12) {
            let path = parent.join("player-content.json");
            let Ok(info) = std::fs::metadata(&path) else {
                continue;
            };
            let metadata = (info.len() <= 65536)
                .then(|| std::fs::read(&path).ok())
                .flatten()
                .and_then(|bytes| serde_json::from_slice::<Metadata>(&bytes).ok());
            match metadata
                .filter(|m| m.version == 1 && matches!(m.kind.as_str(), "route" | "laboratory"))
            {
                Some(m) => {
                    result.laboratory = m.kind == "laboratory"
                        || source.file_name().is_some_and(|file| {
                            m.laboratory_scenarios
                                .iter()
                                .any(|name| file == name.as_str())
                        });
                }
                None => result.metadata_error = true,
            }
            break;
        }
        result
    }

    pub fn label(&self) -> &'static str {
        if self.metadata_error {
            "Escenario · información de contenido inválida"
        } else if self.laboratory {
            if self.world && self.terrain {
                "Laboratorio · escenario técnico de prueba"
            } else {
                "Laboratorio · ejercicio sin paisaje"
            }
        } else if self.world && self.terrain {
            "Ruta · archivos de paisaje encontrados"
        } else {
            "Ruta incompleta · falta paisaje"
        }
    }

    pub fn blocking_reason(&self) -> Option<String> {
        if self.metadata_error {
            return Some(
                "La información de contenido del escenario es inválida; revisá su instalación."
                    .into(),
            );
        }
        if self.laboratory || (self.world && self.terrain) {
            return None;
        }
        let missing = match (self.world, self.terrain) {
            (false, false) => "el terreno y los objetos del paisaje",
            (false, true) => "los objetos del paisaje",
            (true, false) => "el terreno del paisaje",
            (true, true) => unreachable!(),
        };
        Some(format!(
            "No se puede iniciar esta ruta: faltan {missing}. Completá el contenido original desde Biblioteca."
        ))
    }
}

fn has_files(directory: &Path, extensions: &[&str]) -> bool {
    let directory: PathBuf = openrailsrs_formats::resolve_path_case_insensitive(directory)
        .unwrap_or_else(|| directory.to_path_buf());
    std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_file())
                && entry.path().extension().is_some_and(|ext| {
                    extensions
                        .iter()
                        .any(|wanted| ext.eq_ignore_ascii_case(wanted))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_real_scenery_cannot_become_a_route_by_selecting_a_valid_train() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("scenario.toml");
        let empty = ServiceContent::inspect(&source, temp.path(), None, false);
        assert!(
            empty
                .blocking_reason()
                .unwrap()
                .contains("terreno y los objetos")
        );
        std::fs::create_dir(temp.path().join("WORLD")).unwrap();
        std::fs::write(temp.path().join("WORLD/w000.w"), "").unwrap();
        assert!(!ServiceContent::inspect(&source, temp.path(), None, false).terrain);
        std::fs::create_dir(temp.path().join("TILES")).unwrap();
        std::fs::write(temp.path().join("TILES/native.t"), "").unwrap();
        assert!(
            ServiceContent::inspect(&source, temp.path(), None, false)
                .blocking_reason()
                .is_none()
        );
    }

    #[test]
    fn laboratory_is_explicit_and_never_overrides_an_original_activity() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("scenario.toml");
        std::fs::write(
            temp.path().join("player-content.json"),
            r#"{"version":1,"kind":"laboratory"}"#,
        )
        .unwrap();
        let lab = ServiceContent::inspect(&source, temp.path(), None, false);
        assert!(lab.laboratory && lab.blocking_reason().is_none());
        assert!(lab.label().contains("sin paisaje"));
        assert!(
            ServiceContent::inspect(&source, temp.path(), None, true)
                .blocking_reason()
                .is_some()
        );
        std::fs::write(
            temp.path().join("player-content.json"),
            r#"{"version":1,"kind":"route","laboratory_scenarios":["reference.toml"]}"#,
        )
        .unwrap();
        assert!(!ServiceContent::inspect(&source, temp.path(), None, false).laboratory);
        assert!(
            ServiceContent::inspect(
                &temp.path().join("reference.toml"),
                temp.path(),
                None,
                false
            )
            .laboratory
        );
    }
}
