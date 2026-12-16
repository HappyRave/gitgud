use std::time::{SystemTime, UNIX_EPOCH};

/// `time` in seconds since the Unix epoch; `None` before it.
pub(crate) fn unix_secs(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

pub(crate) fn now_secs() -> i64 {
    unix_secs(SystemTime::now()).unwrap_or(0)
}
