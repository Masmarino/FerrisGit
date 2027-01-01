use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::state::AppState;

/// How often the findings past their time are deleted.
pub const SWEEP_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Sweeps at once, then every `every`, until `shutdown` turns true. A failed sweep is logged and tried again on the
/// next tick.
pub fn spawn(
    state: AppState,
    every: Duration,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(every);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = shutdown.wait_for(|stopped| *stopped) => return,
            }
            tokio::select! {
                result = state.findings.sweep(chrono::Utc::now()) => match result {
                    Ok(0) => {}
                    Ok(swept) => tracing::info!(swept, "deleted old findings and scans"),
                    Err(e) => tracing::warn!("failed to delete old findings: {e}"),
                },
                _ = shutdown.wait_for(|stopped| *stopped) => return,
            }
        }
    })
}
