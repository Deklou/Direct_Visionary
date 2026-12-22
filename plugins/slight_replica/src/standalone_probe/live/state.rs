use std::sync::Mutex;

// Compare exact serialized families so changing a hit never resets unrelated latches.
pub(super) type Families = [Vec<u8>; 8];

// The installed rules belong to the game, even if the next frame runs on another thread.
static INSTALLED: Mutex<Option<Families>> = Mutex::new(None);

pub(super) fn install(
    base: &Families,
    next: Option<Families>,
    apply: impl FnOnce([bool; 8]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let mut installed = INSTALLED.try_lock().map_err(|_| "Live state unavailable")?;
    let old = installed.as_ref().unwrap_or(base);
    let new = next.as_ref().unwrap_or(base);
    apply(std::array::from_fn(|i| old[i] != new[i]))?;
    *installed = next;
    Ok(())
}
