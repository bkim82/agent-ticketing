import { describe, expect, it } from 'vitest';
import type { IssueRun } from 'shared/remote-types';
import {
  OWNER_OFFLINE_AFTER_MS,
  isOwnerOffline,
  latestRunForWorkspace,
} from './runPresence';

describe('isOwnerOffline', () => {
  const now = Date.parse('2026-12-06T12:00:00Z');

  it('is online within the window and offline after it', () => {
    const recent = new Date(now - 30_000).toISOString();
    const stale = new Date(now - OWNER_OFFLINE_AFTER_MS - 1).toISOString();
    expect(isOwnerOffline(recent, now)).toBe(false);
    expect(isOwnerOffline(stale, now)).toBe(true);
  });

  it('treats a missing or unreadable heartbeat as offline', () => {
    expect(isOwnerOffline(null, now)).toBe(true);
    expect(isOwnerOffline('not a date', now)).toBe(true);
  });
});

describe('latestRunForWorkspace', () => {
  const run = (id: string, workspace_id: string | null, created_at: string) =>
    ({ id, workspace_id, created_at }) as IssueRun;

  it("picks the workspace's newest run", () => {
    const runs = [
      run('a', 'w1', '2026-12-06T10:00:00Z'),
      run('b', 'w1', '2026-12-06T11:00:00Z'),
      run('c', 'w2', '2026-12-06T12:00:00Z'),
    ];
    expect(latestRunForWorkspace(runs, 'w1')?.id).toBe('b');
    expect(latestRunForWorkspace(runs, 'w3')).toBeUndefined();
  });
});
