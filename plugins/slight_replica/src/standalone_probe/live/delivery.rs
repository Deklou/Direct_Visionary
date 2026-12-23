//! Serialize preparation, installation and receipt snapshots. The socket
//! may wait for the driver. The driver never waits for the socket.
use super::status::Status;
use serde_json::Value;
use std::sync::Arc;

#[derive(Default)]
pub struct Details {
    pub overrides: Vec<String>,
    pub conflicts: Vec<Value>,
}

pub struct Delivery<T> {
    client: u64,
    owner: u64,
    status: Status,
    pending: Option<(T, Arc<Details>)>,
    installed: Arc<Details>,
}

impl<T> Default for Delivery<T> {
    fn default() -> Self {
        Self {
            client: 0,
            owner: 0,
            status: Status::default(),
            pending: None,
            installed: Arc::default(),
        }
    }
}

impl<T> Delivery<T> {
    // Switching sockets invalidates pending work, but restoring an old
    // installation still requires a successful game tick.
    pub fn connect(&mut self, client: u64) {
        if self.client == client {
            return;
        }
        self.client = client;
        self.pending = None;
        self.status = Status {
            restoring: self.owner != 0,
            ..Default::default()
        };
        self.installed = Arc::default();
    }

    pub fn receipt(&self) -> (Status, Arc<Details>) {
        (self.status.clone(), self.installed.clone())
    }

    pub fn submit(&mut self, generation: u64, next: Result<(T, Details), String>) {
        self.status.revision += 1;
        self.status.requested = generation;
        match next {
            Ok((update, details)) => {
                self.status.rejection = None;
                self.status.prepared = Some(generation);
                self.pending = Some((update, Arc::new(details)));
            }
            // A previous valid generation may already be awaiting a tick.
            Err(reason) => self.status.rejection = Some(reason),
        }
    }

    pub fn pending(&self) -> Option<&T> {
        self.pending.as_ref().map(|(value, _)| value)
    }

    pub fn restoring(&self) -> bool {
        self.status.restoring
    }

    pub fn restored(&mut self) {
        self.owner = 0;
        self.status.restoring = false;
        self.status.revision += 1;
    }

    pub fn publish(
        &mut self,
        install: impl FnOnce(T) -> Result<(), &'static str>,
    ) -> Option<(u64, Option<String>)> {
        if self.client == 0 || self.status.restoring {
            return None;
        }
        let (update, details) = self.pending.take()?;
        let generation = self.status.prepared.take()?;
        self.status.revision += 1;
        match install(update) {
            Ok(()) => {
                self.owner = self.client;
                self.status.active = generation;
                self.installed = details;
                Some((generation, None))
            }
            Err(reason) => {
                if self.status.requested == generation {
                    self.status.rejection = Some(reason.into());
                }
                Some((generation, Some(reason.into())))
            }
        }
    }
}
