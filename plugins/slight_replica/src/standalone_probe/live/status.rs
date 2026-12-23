//! Read-only receipt shared by the socket worker, game driver and editor.
//! Generation zero means no submission / no installed Live layer.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    pub revision: u64,
    pub requested: u64,
    pub active: u64,
    pub prepared: Option<u64>,
    pub rejection: Option<String>,
    pub restoring: bool,
}

impl Status {
    pub fn valid(&self, sent: u64) -> bool {
        self.requested <= sent
            && self.active <= self.requested
            && (!self.restoring || self.active == 0)
            && self
                .prepared
                .is_none_or(|n| n > self.active && n <= self.requested)
            && if self.rejection.is_some() {
                self.requested > self.active && self.prepared != Some(self.requested)
            } else {
                self.requested == self.active || self.prepared == Some(self.requested)
            }
    }
}
