import type { IssueRun } from 'shared/remote-types';

/** The owner's app sends a heartbeat every 30s; three missed means offline. */
export const OWNER_OFFLINE_AFTER_MS = 90_000;

export function isOwnerOffline(
  ownerLastSeenAt: string | null,
  now: number = Date.now()
): boolean {
  if (!ownerLastSeenAt) return true;
  const lastSeen = Date.parse(ownerLastSeenAt);
  if (Number.isNaN(lastSeen)) return true;
  return now - lastSeen > OWNER_OFFLINE_AFTER_MS;
}

/** The run to show for a workspace: its most recently created one. */
export function latestRunForWorkspace(
  runs: IssueRun[],
  workspaceId: string
): IssueRun | undefined {
  let latest: IssueRun | undefined;
  for (const run of runs) {
    if (run.workspace_id !== workspaceId) continue;
    if (!latest || run.created_at > latest.created_at) latest = run;
  }
  return latest;
}
