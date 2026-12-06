"use client";

import { useTranslation } from "react-i18next";
import { PlusIcon, XIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { CollapsibleSectionHeader } from "./CollapsibleSectionHeader";

export type QueueRunAction = "implement" | "security_check" | "code_review";
export type QueueRunStatus = "queued" | "running" | "done" | "failed";

export const QUEUE_RUN_ACTIONS: readonly QueueRunAction[] = [
  "implement",
  "security_check",
  "code_review",
];

export interface QueueRunItem {
  id: string;
  action: QueueRunAction;
  status: QueueRunStatus;
  /** Who queued it; it runs on their machine. */
  requesterName: string;
  ownerOffline: boolean;
  resultSummary: string | null;
  /** Only the requester can take a queued run out. */
  canRemove: boolean;
}

export interface IssueRunQueueSectionProps {
  items: QueueRunItem[];
  isLoading?: boolean;
  isQueueing?: boolean;
  onQueue: (action: QueueRunAction) => void;
  onRemove: (id: string) => void;
}

/**
 * The ticket's action queue. Each action runs in order on the machine of the
 * person who queued it; everyone sees the queue.
 */
export function IssueRunQueueSection({
  items,
  isLoading,
  isQueueing,
  onQueue,
  onRemove,
}: IssueRunQueueSectionProps) {
  const { t } = useTranslation("common");

  return (
    <CollapsibleSectionHeader
      title={t("runs.queue.title")}
      persistKey="kanban-issue-run-queue"
      defaultExpanded={true}
    >
      <div className="p-base flex flex-col gap-half border-t">
        {isLoading ? (
          <p className="text-low py-half">{t("states.loading")}</p>
        ) : items.length === 0 ? (
          <p className="text-low py-half">{t("runs.queue.empty")}</p>
        ) : (
          <ol className="flex flex-col gap-half">
            {items.map((item, index) => (
              <li
                key={item.id}
                className="flex items-start justify-between gap-half group text-sm"
              >
                <div className="flex flex-col min-w-0">
                  <div className="flex items-center flex-wrap gap-half min-w-0">
                    <span className="text-low tabular-nums">{index + 1}.</span>
                    <span className="text-normal">
                      {t(`runs.action.${item.action}`)}
                    </span>
                    <span className="text-low/50">·</span>
                    <span className="text-low truncate">
                      {item.requesterName}
                    </span>
                    <span className="text-low/50">·</span>
                    <span
                      className={cn(
                        "text-low",
                        item.status === "running" && "text-brand",
                        item.status === "done" && "text-success",
                        item.status === "failed" && "text-error",
                      )}
                    >
                      {t(`runs.status.${item.status}`)}
                    </span>
                    {item.ownerOffline &&
                      (item.status === "queued" ||
                        item.status === "running") && (
                        <>
                          <span className="text-low/50">·</span>
                          <span className="text-warning whitespace-nowrap">
                            {t("runs.ownerOffline")}
                          </span>
                        </>
                      )}
                  </div>
                  {item.resultSummary && (
                    <p
                      className="text-xs text-low line-clamp-2 break-words"
                      title={item.resultSummary}
                    >
                      {item.resultSummary}
                    </p>
                  )}
                </div>
                {item.canRemove && (
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onRemove(item.id);
                    }}
                    className="p-half rounded-sm text-low hover:text-error hover:bg-error/10 transition-colors shrink-0"
                    aria-label={t("runs.queue.remove")}
                    title={t("runs.queue.remove")}
                  >
                    <XIcon className="size-icon-2xs" weight="bold" />
                  </button>
                )}
              </li>
            ))}
          </ol>
        )}
        <div className="flex flex-wrap gap-half pt-half">
          {QUEUE_RUN_ACTIONS.map((action) => (
            <button
              key={action}
              type="button"
              disabled={isQueueing}
              onClick={() => onQueue(action)}
              className="flex items-center gap-half px-base py-half rounded-sm border text-sm text-normal hover:bg-secondary disabled:opacity-50 disabled:cursor-not-allowed"
            >
              <PlusIcon className="size-icon-2xs" weight="bold" />
              {t(`runs.action.${action}`)}
            </button>
          ))}
        </div>
        <p className="text-xs text-low">{t("runs.queue.hint")}</p>
      </div>
    </CollapsibleSectionHeader>
  );
}
