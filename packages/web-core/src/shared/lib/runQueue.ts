import type { BaseCodingAgent, ExecutorConfig, Session } from 'shared/types';

/** Extra instructions for a queued Security check (a review run). */
export const SECURITY_CHECK_PROMPT = [
  'Focus this review on security.',
  'Look for injection, broken authentication or authorization,',
  'exposed secrets, unsafe handling of user input, insecure defaults',
  'and vulnerable dependencies. For each problem give the file, the risk',
  'and a fix. Say plainly if you find nothing.',
].join(' ');

/** How often the runner checks for queued runs whose turn has come. */
export const RUN_QUEUE_POLL_MS = 10_000;

/** Failed attempts to start a run before it is marked failed. */
export const MAX_RUN_START_ATTEMPTS = 3;

/** The session a queued run continues: the most recently used one. */
export function latestSession(sessions: Session[]): Session | undefined {
  let latest: Session | undefined;
  for (const session of sessions) {
    if (!latest || session.updated_at > latest.updated_at) latest = session;
  }
  return latest;
}

/**
 * The agent for a queued run: the session's own agent if it has one (with
 * your saved variant when it's your default agent), else your default agent.
 */
export function executorConfigFor(
  session: Session | undefined,
  defaultProfile: ExecutorConfig | null | undefined
): ExecutorConfig | null {
  const sessionExecutor = session?.executor as BaseCodingAgent | null;
  if (sessionExecutor) {
    const variant =
      defaultProfile?.executor === sessionExecutor
        ? (defaultProfile.variant ?? null)
        : null;
    return { executor: sessionExecutor, variant };
  }
  return defaultProfile
    ? { executor: defaultProfile.executor, variant: defaultProfile.variant }
    : null;
}
