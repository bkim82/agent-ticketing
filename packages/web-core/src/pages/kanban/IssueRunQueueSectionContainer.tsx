import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IssueRun, RunAction } from 'shared/remote-types';
import { useAuth } from '@/shared/hooks/auth/useAuth';
import { useOrgContext } from '@/shared/hooks/useOrgContext';
import { useProjectContext } from '@/shared/hooks/useProjectContext';
import { queueIssueRun, removeQueuedRun } from '@/shared/lib/remoteApi';
import { isOwnerOffline } from '@/shared/lib/runPresence';
import { ConfirmDialog } from '@vibe/ui/components/ConfirmDialog';
import {
  IssueRunQueueSection,
  type QueueRunItem,
} from '@vibe/ui/components/IssueRunQueueSection';
import { buildLabel } from '@vibe/ui/components/UserAvatar';

interface IssueRunQueueSectionContainerProps {
  issueId: string;
}

/**
 * The ticket's action queue: Implement, Security check and Code review run in
 * order, each on the machine of the person who queued it.
 */
export function IssueRunQueueSectionContainer({
  issueId,
}: IssueRunQueueSectionContainerProps) {
  const { t } = useTranslation('common');
  const { userId } = useAuth();
  const { getRunsForIssue, isLoading } = useProjectContext();
  const { membersWithProfilesById } = useOrgContext();

  // Show your own changes before the next poll brings them back.
  const [added, setAdded] = useState<IssueRun[]>([]);
  const [removedIds, setRemovedIds] = useState<Set<string>>(() => new Set());
  const [isQueueing, setIsQueueing] = useState(false);

  // Re-check "owner offline" even when no new data arrives.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 15_000);
    return () => clearInterval(timer);
  }, []);

  const runs = useMemo(() => {
    const fromServer = getRunsForIssue(issueId);
    const known = new Set(fromServer.map((run) => run.id));
    return [
      ...fromServer,
      ...added.filter((run) => run.issue_id === issueId && !known.has(run.id)),
    ]
      .filter((run) => !removedIds.has(run.id))
      .sort((a, b) => a.position - b.position);
  }, [getRunsForIssue, issueId, added, removedIds]);

  const items: QueueRunItem[] = useMemo(
    () =>
      runs.map((run) => {
        const requester = membersWithProfilesById.get(run.requested_by_user_id);
        return {
          id: run.id,
          action: run.action,
          status: run.status,
          requesterName: requester
            ? buildLabel(requester)
            : t('runs.lock.anotherMember'),
          ownerOffline: isOwnerOffline(run.owner_last_seen_at, now),
          resultSummary: run.result_summary,
          canRemove:
            run.status === 'queued' && run.requested_by_user_id === userId,
        };
      }),
    [runs, membersWithProfilesById, userId, now, t]
  );

  const showError = useCallback(
    (error: unknown, fallback: string) => {
      ConfirmDialog.show({
        title: t('common:error'),
        message: error instanceof Error ? error.message : fallback,
        confirmText: t('common:ok'),
        showCancelButton: false,
      });
    },
    [t]
  );

  const handleQueue = useCallback(
    async (action: RunAction) => {
      setIsQueueing(true);
      try {
        const run = await queueIssueRun(issueId, action);
        setAdded((prev) => [...prev, run]);
      } catch (error) {
        showError(error, t('runs.queue.queueError'));
      } finally {
        setIsQueueing(false);
      }
    },
    [issueId, showError, t]
  );

  const handleRemove = useCallback(
    async (runId: string) => {
      try {
        await removeQueuedRun(runId);
        setRemovedIds((prev) => new Set(prev).add(runId));
      } catch (error) {
        showError(error, t('runs.queue.removeError'));
      }
    },
    [showError, t]
  );

  return (
    <IssueRunQueueSection
      items={items}
      isLoading={isLoading}
      isQueueing={isQueueing}
      onQueue={handleQueue}
      onRemove={handleRemove}
    />
  );
}
