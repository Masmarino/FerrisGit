use std::time::Duration;

use ferrisgit_infrastructure::git_backend::LEFTOVER_AGE;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::state::AppState;

/// How often expired artifacts are deleted, and what stopped git commands left in the repositories.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

/// Sweeps at once, then every `every`, until `shutdown` turns true. A failed sweep is logged and tried again on the
/// next tick; an archive it could not delete is left on disk, its row gone.
pub fn spawn(
    state: AppState,
    every: Duration,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let artifacts = state.job_artifacts_use_case();
        let mut interval = tokio::time::interval(every);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = shutdown.wait_for(|stopped| *stopped) => return,
            }
            tokio::select! {
                result = artifacts.sweep(chrono::Utc::now()) => match result {
                    Ok(0) => {}
                    Ok(swept) => tracing::info!(swept, "deleted expired job artifacts"),
                    Err(e) => tracing::warn!("failed to delete expired job artifacts: {e}"),
                },
                _ = shutdown.wait_for(|stopped| *stopped) => return,
            }
            let git_backend = state.git_backend.clone();
            let leftovers =
                tokio::task::spawn_blocking(move || git_backend.remove_leftovers(LEFTOVER_AGE));
            tokio::select! {
                result = leftovers => match result {
                    Ok(Ok(0)) => {}
                    Ok(Ok(removed)) => tracing::info!(removed, "removed what stopped git commands left behind"),
                    Ok(Err(e)) => tracing::warn!("failed to look for what stopped git commands left behind: {e}"),
                    Err(e) => tracing::warn!("failed to look for what stopped git commands left behind: {e}"),
                },
                _ = shutdown.wait_for(|stopped| *stopped) => return,
            }
        }
    })
}
