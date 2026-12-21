//! One immutable imported graph per worker, identified by its actual bytes.
//! Large native activities reuse this graph for every AI and static formation.
use crate::MstsError;
use openrailsrs_route::LoadedRoute;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
};

struct CachedRoute {
    path: PathBuf,
    digest: [u8; 32],
    route: Arc<LoadedRoute>,
}
thread_local! {
    static CACHE: RefCell<Option<CachedRoute>> = const { RefCell::new(None) };
}

pub(crate) fn load_route_from_dir(dir: impl AsRef<Path>) -> Result<Arc<LoadedRoute>, MstsError> {
    let dir = dir.as_ref();
    let path = dir.join("track.toml");
    if std::fs::metadata(&path)?.len() > 256 * 1024 * 1024 {
        return Err(MstsError::msg("Imported track exceeds 256 MiB"));
    }
    let bytes = std::fs::read(&path)?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    if let Some(route) = CACHE.with_borrow(|cached| {
        cached
            .as_ref()
            .filter(|c| c.path == path && c.digest == digest)
            .map(|c| Arc::clone(&c.route))
    }) {
        return Ok(route);
    }
    let route = Arc::new(
        openrailsrs_route::load_route_from_dir(dir).map_err(|e| MstsError::msg(e.to_string()))?,
    );
    // Never tag a graph parsed during an edit with the earlier file's identity.
    if std::fs::read(&path)? == bytes {
        CACHE.with_borrow_mut(|cached| {
            *cached = Some(CachedRoute {
                path,
                digest,
                route: Arc::clone(&route),
            })
        });
    }
    Ok(route)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_graph_reuse_is_immutable_and_invalidates_on_same_size_edits() {
        let temp = tempfile::tempdir().unwrap();
        let source = "[route]\nid='own'\n[[nodes]]\nid='a'\nkind='plain'\n[[nodes]]\nid='b'\nkind='plain'\n[[edges]]\nid='ab'\nfrom='a'\nto='b'\nlength_m=10.0\n";
        let path = temp.path().join("track.toml");
        std::fs::write(&path, source).unwrap();
        let first = load_route_from_dir(temp.path()).unwrap();
        assert!(Arc::ptr_eq(
            &first,
            &load_route_from_dir(temp.path()).unwrap()
        ));
        std::fs::write(path, source.replace("10.0", "20.0")).unwrap();
        let changed = load_route_from_dir(temp.path()).unwrap();
        assert!(!Arc::ptr_eq(&first, &changed));
        assert_eq!(first.graph.edge("ab").unwrap().length_m, 10.);
        assert_eq!(changed.graph.edge("ab").unwrap().length_m, 20.);
    }
}
