mod artifacts;
mod client;
mod config;
mod executor;
mod host;
#[cfg(test)]
mod host_tests;
mod log;
mod process;

use client::RunnerClient;
use config::{Executor, RunnerConfig};
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let config = RunnerConfig::from_env();
    let client = RunnerClient::new(config.server_url.clone(), config.token.clone());
    tracing::info!(executor = config.executor.as_str(), tags = ?config.tags, poll_interval_secs = config.poll_interval_secs, "ferrisgit-runner starting");

    if !config.server_url.starts_with("https://") {
        tracing::warn!(
            "FERRISGIT_SERVER_URL is not an https:// address: the runner's token, the code and the CI variables travel in the clear"
        );
    }

    let (stop, mut stopping) = watch::channel(false);
    // A container goes on without its runner; the processes of a job on the machine have to be stopped by it.
    if config.executor == Executor::Host {
        tracing::warn!(
            "jobs run directly on this machine, with every right of the user that runs this runner"
        );
        tokio::spawn(async move {
            asked_to_stop().await;
            tracing::info!("asked to stop");
            stop.send_replace(true);
        });
    }

    while !*stopping.borrow() {
        match client.claim_job(&config.tags, config.executor).await {
            Ok(Some(job)) => {
                tracing::info!(job_id = %job.id, stage = %job.stage, name = %job.name, "claimed job");
                let status = executor::run_job(&client, &job, &config, stopping.clone()).await;
                tracing::info!(job_id = %job.id, status = ?status, "job finished");
                if let Err(err) = client.report_result(job.id, status).await {
                    tracing::error!(error = %err, job_id = %job.id, "failed to report job result");
                }
            }
            Ok(None) => {}
            Err(err) => tracing::error!(error = %err, "failed to claim job"),
        }
        let pause = std::time::Duration::from_secs(config.poll_interval_secs);
        let _ = tokio::time::timeout(pause, wait_for_stop(&mut stopping)).await;
    }
}

async fn wait_for_stop(stopping: &mut watch::Receiver<bool>) {
    if stopping.wait_for(|stop| *stop).await.is_err() {
        // Nothing will ever ask for it.
        std::future::pending::<()>().await;
    }
}

/// Ctrl+C, or what the system sends a service to stop it.
#[cfg(unix)]
async fn asked_to_stop() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate()).expect("can listen to SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}

#[cfg(windows)]
async fn asked_to_stop() {
    use tokio::signal::windows::{ctrl_close, ctrl_shutdown};
    let mut close = ctrl_close().expect("can listen to the closing of the window");
    let mut shutdown = ctrl_shutdown().expect("can listen to the shutdown");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = close.recv() => {}
        _ = shutdown.recv() => {}
    }
}
