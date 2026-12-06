import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { NextRun } from 'shared/remote-types';
import type { ExecutorProfileId } from 'shared/types';
import { useAuth } from '@/shared/hooks/auth/useAuth';
import { useUserSystem } from '@/shared/hooks/useUserSystem';
import { repoApi, sessionsApi, workspacesApi } from '@/shared/lib/api';
import { failQueuedRun, fetchNextRuns } from '@/shared/lib/remoteApi';
import {
  MAX_RUN_START_ATTEMPTS,
  RUN_QUEUE_POLL_MS,
  SECURITY_CHECK_PROMPT,
  executorConfigFor,
  latestSession,
} from '@/shared/lib/runQueue';
import { getWorkspaceDefaults } from '@/shared/lib/workspaceDefaults';
import { buildWorkspaceCreatePrompt } from '@/shared/lib/workspaceCreateState';

/** A start that can't succeed by retrying; the run is marked failed at once. */
class CannotStartError extends Error {}

/**
 * Starts your queued runs on this machine when their turn comes: Implement,
 * Security check and Code review, in each ticket's order. The board flips a
 * run to running when this app reports the agent started.
 */
export function RunQueueRunner() {
  const { t } = useTranslation('common');
  const { isSignedIn } = useAuth();
  const { config } = useUserSystem();
  const defaultProfile = config?.executor_profile ?? null;

  // Latest values for the polling loop without restarting it.
  const profileRef = useRef<ExecutorProfileId | null>(defaultProfile);
  profileRef.current = defaultProfile;
  const tRef = useRef(t);
  tRef.current = t;

  useEffect(() => {
    if (!isSignedIn) return;

    // Runs already started here; the board marks them running shortly.
    const started = new Set<string>();
    const attempts = new Map<string, number>();
    let stopped = false;

    async function startInWorkspace(next: NextRun, localWorkspaceId: string) {
      const sessions = await sessionsApi.getByWorkspace(localWorkspaceId);
      let session = latestSession(sessions);
      const executorConfig = executorConfigFor(session, profileRef.current);
      if (!executorConfig) {
        throw new CannotStartError(tRef.current('runs.queue.noAgent'));
      }
      if (!session) {
        session = await sessionsApi.create({
          workspace_id: localWorkspaceId,
          executor: executorConfig.executor,
        });
      }

      if (next.run.action === 'implement') {
        const prompt = buildWorkspaceCreatePrompt(
          next.issue_title,
          next.issue_description
        );
        await sessionsApi.followUp(session.id, {
          prompt: prompt ?? next.issue_title,
          executor_config: executorConfig,
          retry_process_id: null,
          force_when_dirty: null,
          perform_git_reset: null,
        });
      } else {
        await sessionsApi.startReview(session.id, {
          executor_config: executorConfig,
          additional_prompt:
            next.run.action === 'security_check' ? SECURITY_CHECK_PROMPT : null,
          use_all_workspace_commits: true,
        });
      }
    }

    async function createAndStart(next: NextRun) {
      const { run } = next;
      const executorConfig = profileRef.current;
      if (!executorConfig) {
        throw new CannotStartError(tRef.current('runs.queue.noAgent'));
      }
      const defaults = await getWorkspaceDefaults(
        [],
        new Set(),
        run.project_id
      );
      if (!defaults || defaults.preferredRepos.length === 0) {
        throw new CannotStartError(tRef.current('runs.queue.noRepo'));
      }
      const repos = await Promise.all(
        defaults.preferredRepos.map(async (repo) => {
          let targetBranch = repo.target_branch;
          if (!targetBranch) {
            const branches = await repoApi.getBranches(repo.repo_id);
            targetBranch =
              branches.find((b) => b.is_current && !b.is_remote)?.name ?? null;
          }
          if (!targetBranch) {
            throw new CannotStartError(tRef.current('runs.queue.noRepo'));
          }
          return { repo_id: repo.repo_id, target_branch: targetBranch };
        })
      );
      const prompt =
        buildWorkspaceCreatePrompt(next.issue_title, next.issue_description) ??
        next.issue_title;
      const { workspace } = await workspacesApi.createAndStart({
        name: next.issue_title,
        repos,
        linked_issue: {
          remote_project_id: run.project_id,
          issue_id: run.issue_id,
        },
        executor_config: executorConfig,
        prompt,
        attachment_ids: null,
      });
      // Linking reports the agent's start to the board.
      await workspacesApi.linkToIssue(
        workspace.id,
        run.project_id,
        run.issue_id
      );
    }

    async function localWorkspaceExists(id: string): Promise<boolean> {
      try {
        await workspacesApi.get(id);
        return true;
      } catch {
        return false;
      }
    }

    async function start(next: NextRun) {
      const localId = next.local_workspace_id;
      if (localId && (await localWorkspaceExists(localId))) {
        await startInWorkspace(next, localId);
      } else if (next.run.action === 'implement') {
        await createAndStart(next);
      } else {
        throw new CannotStartError(tRef.current('runs.queue.noWorkspace'));
      }
    }

    async function tick() {
      let nextRuns: NextRun[];
      try {
        nextRuns = await fetchNextRuns();
      } catch {
        return; // Offline or signed out; try again next tick.
      }
      for (const next of nextRuns) {
        if (stopped) return;
        const id = next.run.id;
        if (started.has(id)) continue;
        try {
          await start(next);
          started.add(id);
        } catch (error) {
          const tries = (attempts.get(id) ?? 0) + 1;
          attempts.set(id, tries);
          const giveUp =
            error instanceof CannotStartError ||
            tries >= MAX_RUN_START_ATTEMPTS;
          console.warn('Could not start queued run', id, error);
          if (giveUp) {
            started.add(id);
            const message =
              error instanceof Error && error.message
                ? error.message
                : tRef.current('runs.queue.startError');
            await failQueuedRun(id, message).catch(() => started.delete(id));
          }
        }
      }
    }

    async function poll() {
      while (!stopped) {
        await tick();
        await new Promise((resolve) => setTimeout(resolve, RUN_QUEUE_POLL_MS));
      }
    }

    async function loop() {
      // Only one tab runs the queue, so a run never starts twice. Other tabs
      // wait here and take over when that tab closes.
      if (navigator.locks) {
        await navigator.locks.request('vibe-kanban-run-queue', poll);
      } else {
        await poll();
      }
    }

    void loop();
    return () => {
      stopped = true;
    };
  }, [isSignedIn]);

  return null;
}
