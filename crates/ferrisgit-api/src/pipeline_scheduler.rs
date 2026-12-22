use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::state::AppState;

/// How often the scheduler looks for schedules whose time has come. Cron is to the minute, so a pipeline starts at most
/// this long after its time.
pub const TICK_EVERY: Duration = Duration::from_secs(20);

/// Starts the pipelines of due schedules every `every`, one pass at a time, until `shutdown` turns true. Several servers
/// can run it: each due schedule is taken by one of them. A failed pass is logged and tried again on the next tick.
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
            let schedules = state.pipeline_schedules_use_case();
            // A pass is left to finish: stopping halfway would take schedules without starting their pipelines.
            match schedules.run_due(chrono::Utc::now()).await {
                Ok(0) => {}
                Ok(started) => tracing::info!(started, "started scheduled pipelines"),
                Err(e) => tracing::warn!("failed to run the pipeline schedules: {e}"),
            }
        }
    })
}
