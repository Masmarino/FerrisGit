/**
 * Every authenticated request records a heartbeat (a runner polls every 5 s by default), so two minutes of silence means
 * stopped or unreachable, with room for a slow network or a longer poll interval. The API has no explicit status.
 */
export const ONLINE_THRESHOLD_MS = 2 * 60 * 1000;

export type RunnerConnectivity = 'online' | 'offline' | 'never';

/** Online below the threshold, which includes a heartbeat slightly in the future (clock skew). */
export function runnerConnectivity(lastHeartbeatAt: string | null, now: Date = new Date()): RunnerConnectivity {
  if (!lastHeartbeatAt) {
    return 'never';
  }
  return now.getTime() - new Date(lastHeartbeatAt).getTime() < ONLINE_THRESHOLD_MS ? 'online' : 'offline';
}
