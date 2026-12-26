/// Both features share one native entry point, including when either is disabled.
pub(super) struct OnFlag {
    pub edits: bool,
    pub landing: bool,
}

impl OnFlag {
    pub fn enabled(&self) -> bool {
        self.edits || self.landing
    }

    #[inline]
    pub fn apply(
        &self,
        requested: i32,
        edit: impl FnOnce(i32) -> Option<i32>,
        native: impl FnOnce(i32),
        after: impl FnOnce(i32),
    ) {
        let actual = if self.edits {
            let Some(flag) = edit(requested) else { return };
            flag
        } else {
            requested
        };
        native(actual);
        if self.landing {
            after(actual);
        }
    }
}
