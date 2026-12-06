import { describe, expect, it } from 'vitest';
import type { Session } from 'shared/types';
import { executorConfigFor, latestSession } from './runQueue';

function session(id: string, updatedAt: string, executor: string | null) {
  return {
    id,
    workspace_id: 'w',
    name: null,
    executor,
    agent_working_dir: null,
    created_at: updatedAt,
    updated_at: updatedAt,
  } satisfies Session;
}

describe('latestSession', () => {
  it('picks the most recently used session', () => {
    const a = session('a', '2026-12-01T00:00:00Z', null);
    const b = session('b', '2026-12-03T00:00:00Z', null);
    const c = session('c', '2026-12-02T00:00:00Z', null);
    expect(latestSession([a, b, c])?.id).toBe('b');
    expect(latestSession([])).toBeUndefined();
  });
});

describe('executorConfigFor', () => {
  const fallback = { executor: 'CLAUDE_CODE', variant: 'PLAN' } as const;

  it("uses the session's agent, with your variant only for your default", () => {
    expect(
      executorConfigFor(session('s', 'x', 'CLAUDE_CODE'), fallback)
    ).toEqual({ executor: 'CLAUDE_CODE', variant: 'PLAN' });
    expect(executorConfigFor(session('s', 'x', 'AMP'), fallback)).toEqual({
      executor: 'AMP',
      variant: null,
    });
  });

  it('falls back to your default agent', () => {
    expect(executorConfigFor(undefined, fallback)).toEqual(fallback);
    expect(executorConfigFor(session('s', 'x', null), null)).toBeNull();
  });
});
