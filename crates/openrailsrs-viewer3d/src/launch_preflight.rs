//! A cancellable background check for the complete selected activity.
//! It shares launch preparation and live traffic initialization; it never
//! writes launch.toml or advances a disposable traffic simulation.
use crate::player_launch::{LaunchSelection, SelectionKey};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, Sender, TryRecvError},
};

struct Request {
    generation: u64,
    selection: LaunchSelection,
    data_dir: PathBuf,
}

#[derive(Debug)]
pub(crate) struct LaunchPreflight {
    requests: Sender<Request>,
    replies: Mutex<Receiver<(u64, Result<(), String>)>>,
    generation: Arc<AtomicU64>,
    epoch: u64,
    key: Option<SelectionKey>,
    result: Option<Result<(), String>>,
}

impl LaunchPreflight {
    pub fn new() -> Self {
        Self::with_validator(|selection, data_dir| selection.validate(data_dir))
    }

    pub(crate) fn with_validator(
        mut validate: impl FnMut(&LaunchSelection, &std::path::Path) -> Result<(), String>
        + Send
        + 'static,
    ) -> Self {
        let (requests, incoming) = mpsc::channel::<Request>();
        let (outgoing, replies) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let latest = generation.clone();
        let spawned = std::thread::Builder::new()
            .name("menu-activity-check".into())
            .spawn(move || {
                while let Ok(mut request) = incoming.recv() {
                    while let Ok(newer) = incoming.try_recv() {
                        request = newer;
                    }
                    let _scope = openrailsrs_formats::cancellation::Scope::new(
                        latest.clone(),
                        request.generation,
                    );
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        validate(&request.selection, &request.data_dir)
                    }))
                    .unwrap_or_else(|_| Err("No se pudo comprobar la actividad".into()));
                    if latest.load(Ordering::Relaxed) != request.generation {
                        continue;
                    }
                    if outgoing.send((request.generation, result)).is_err() {
                        return;
                    }
                }
            });
        Self {
            requests,
            replies: Mutex::new(replies),
            generation,
            epoch: 0,
            key: None,
            result: spawned
                .err()
                .map(|error| Err(format!("No se pudo iniciar la comprobación: {error}"))),
        }
    }

    pub fn needs_request(&self, key: &SelectionKey) -> bool {
        self.key.as_ref() != Some(key)
    }

    pub fn request(&mut self, key: SelectionKey, selection: LaunchSelection, data_dir: PathBuf) {
        self.epoch = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.key = Some(key);
        self.result = None;
        if self
            .requests
            .send(Request {
                generation: self.epoch,
                selection,
                data_dir,
            })
            .is_err()
        {
            self.result = Some(Err(
                "La comprobación se interrumpió; intentá reauditar".into()
            ));
        }
    }

    pub fn invalidate(&mut self) {
        self.epoch = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.key = None;
        self.result = None;
    }

    pub fn reason(&self, key: &SelectionKey) -> Option<&str> {
        if self.key.as_ref() != Some(key) {
            return Some("Comprobando actividad y tráfico…");
        }
        match &self.result {
            None => Some("Comprobando actividad y tráfico…"),
            Some(Ok(())) => None,
            Some(Err(error)) => Some(error),
        }
    }

    pub fn poll(&mut self) -> bool {
        let Ok(replies) = self.replies.try_lock() else {
            return false;
        };
        let mut changed = false;
        loop {
            match replies.try_recv() {
                Ok((epoch, result)) if epoch == self.epoch => {
                    self.result = Some(result);
                    changed = true;
                }
                Ok(_) => (),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.key.is_some() && self.result.is_none() {
                        self.result = Some(Err(
                            "La comprobación se interrumpió; intentá reauditar".into(),
                        ));
                        changed = true;
                    }
                    break;
                }
            }
        }
        changed
    }
}

impl Drop for LaunchPreflight {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}
