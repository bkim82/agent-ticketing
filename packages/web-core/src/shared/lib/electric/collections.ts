/**
 * Shared-board collections, kept in sync by polling the server's REST
 * snapshot route for each shape (`shape.fallbackUrl`).
 *
 * This fork does not use ElectricSQL: two people sharing one board don't need
 * a replication stream, and plain HTTP runs on any serverless host. Each
 * collection re-fetches its rows every few seconds while the page is visible,
 * right away when the page becomes visible again, and after every mutation.
 * Polling pauses while the session is refreshing or signed out.
 *
 * (The folder keeps its `electric` name to avoid churning every import.)
 */
import { createCollection } from '@tanstack/react-db';

import { getAuthRuntime } from '@/shared/lib/auth/runtime';
import { makeRequest } from '@/shared/lib/remoteApi';
import type { MutationDefinition, ShapeDefinition } from 'shared/remote-types';
import type { CollectionConfig, SyncError } from '@/shared/lib/electric/types';

type Row = Record<string, unknown> & { [key: string]: unknown };

type MutationFnParams = {
  transaction: {
    mutations: Array<{
      modified?: unknown;
      original?: unknown;
      key?: string;
      changes?: unknown;
    }>;
  };
};

type SyncParams = {
  collection: {
    isReady: () => boolean;
  };
  begin: () => void;
  write: (message: {
    type: 'insert' | 'update' | 'delete';
    value: Row;
    metadata?: Record<string, unknown>;
  }) => void;
  commit: () => void;
  markReady: () => void;
  truncate: () => void;
};

const DEFAULT_GC_TIME_MS = 5 * 60 * 1000;
const POLL_INTERVAL_MS = 5 * 1000;

const collectionCache = new Map<string, ReturnType<typeof createCollection>>();
/** Last rows fetched per source, so a re-created collection renders at once. */
const snapshotCache = new Map<string, Row[]>();
/**
 * Refresh functions of the live collections reading each source. `fresh`
 * means the fetch must start now, not reuse one already in flight.
 */
type Refresher = (fresh?: boolean) => Promise<void>;
const sourceRefreshers = new Map<string, Set<Refresher>>();

class ErrorHandler {
  private lastErrorTime = 0;
  private lastErrorMessage = '';
  private consecutiveErrors = 0;
  private readonly baseDebounceMs = 1000;
  private readonly maxDebounceMs = 30000;

  shouldReport(message: string): boolean {
    const now = Date.now();
    const debounceMs = Math.min(
      this.baseDebounceMs * Math.pow(2, this.consecutiveErrors),
      this.maxDebounceMs
    );

    if (
      message === this.lastErrorMessage &&
      now - this.lastErrorTime < debounceMs
    ) {
      return false;
    }

    this.lastErrorTime = now;
    if (message === this.lastErrorMessage) {
      this.consecutiveErrors += 1;
    } else {
      this.consecutiveErrors = 0;
      this.lastErrorMessage = message;
    }

    return true;
  }
}

function buildUrl(baseUrl: string, params: Record<string, string>): string {
  let url = baseUrl;
  for (const [key, value] of Object.entries(params)) {
    url = url.replace(`{${key}}`, encodeURIComponent(value));
  }
  return url;
}

function buildSnapshotRequestPath(
  snapshotUrl: string,
  params: Record<string, string>
): string {
  const path = buildUrl(snapshotUrl, params);
  const query = new URLSearchParams();

  for (const [key, value] of Object.entries(params)) {
    if (!value) continue;
    query.set(key, value);
  }

  const queryString = query.toString();
  return queryString ? `${path}?${queryString}` : path;
}

function buildCollectionId(
  table: string,
  params: Record<string, string>,
  hasMutations: boolean
): string {
  const sortedParams = Object.keys(params)
    .sort()
    .map((key) => params[key])
    .join('-');

  const base = sortedParams ? `${table}-${sortedParams}` : table;
  return hasMutations ? `${base}-mut` : base;
}

function buildSourceKey(table: string, params: Record<string, string>): string {
  const sortedEntries = Object.entries(params).sort(([a], [b]) =>
    a.localeCompare(b)
  );
  if (sortedEntries.length === 0) {
    return table;
  }

  const values = sortedEntries
    .map(([key, value]) => `${key}=${value}`)
    .join('&');
  return `${table}?${values}`;
}

function getRowKey(item: Record<string, unknown>): string {
  if ('id' in item && item.id) {
    return String(item.id);
  }

  return Object.entries(item)
    .filter(([key]) => key.endsWith('_id'))
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([, value]) => String(value))
    .join('-');
}

function registerRefresher(
  sourceKey: string,
  refresher: Refresher
): () => void {
  let refreshers = sourceRefreshers.get(sourceKey);
  if (!refreshers) {
    refreshers = new Set();
    sourceRefreshers.set(sourceKey, refreshers);
  }
  refreshers.add(refresher);
  return () => {
    refreshers.delete(refresher);
  };
}

/** Re-fetch a source now, in every collection that reads it. */
async function refreshSource(sourceKey: string): Promise<void> {
  snapshotCache.delete(sourceKey);
  const refreshers = Array.from(sourceRefreshers.get(sourceKey) ?? []);
  await Promise.all(refreshers.map((refresh) => refresh(true)));
}

function isAbortError(error: unknown): boolean {
  return error instanceof DOMException && error.name === 'AbortError';
}

function isPageVisible(): boolean {
  return document.visibilityState === 'visible';
}

function createErrorReporter(
  config?: CollectionConfig
): (error: SyncError) => void {
  const handler = new ErrorHandler();

  return (error: SyncError) => {
    if (!handler.shouldReport(error.message)) return;

    if (isPageVisible()) {
      console.error('Shape sync error:', error);
    }
    config?.onError?.(error);
  };
}

/**
 * Write a snapshot as the difference from the rows applied last time.
 *
 * This avoids `truncate()`: TanStack DB keeps optimistic rows across a
 * truncate, so a row inserted locally would stay on its optimistic copy
 * instead of the server's after every poll.
 */
function applySnapshot(
  syncParams: SyncParams,
  rows: Row[],
  applied: Map<string, { row: Row; json: string }>
): void {
  const next = new Map<string, { row: Row; json: string }>();
  for (const row of rows) {
    next.set(getRowKey(row), { row, json: JSON.stringify(row) });
  }

  syncParams.begin();

  for (const [key, previous] of applied) {
    if (!next.has(key)) {
      syncParams.write({ type: 'delete', value: previous.row, metadata: {} });
    }
  }

  for (const [key, current] of next) {
    const previous = applied.get(key);
    if (!previous) {
      syncParams.write({ type: 'insert', value: current.row, metadata: {} });
    } else if (previous.json !== current.json) {
      syncParams.write({ type: 'update', value: current.row, metadata: {} });
    }
  }

  syncParams.commit();
  syncParams.markReady();

  applied.clear();
  for (const [key, value] of next) {
    applied.set(key, value);
  }
}

function extractRows(payload: unknown, table: string): Array<Row> {
  if (!payload || typeof payload !== 'object') {
    throw new Error(`Response for "${table}" is not an object`);
  }

  const rows = (payload as Record<string, unknown>)[table];
  if (!Array.isArray(rows)) {
    throw new Error(`Response missing "${table}" array`);
  }

  return rows as Array<Row>;
}

async function parseResponseError(
  response: Response,
  fallbackMessage: string
): Promise<string> {
  try {
    const body = (await response.json()) as {
      message?: string;
      error?: string;
    };
    return body.message || body.error || fallbackMessage;
  } catch {
    return fallbackMessage;
  }
}

function createPollingSync(args: {
  sourceKey: string;
  shape: ShapeDefinition<unknown>;
  params: Record<string, string>;
  reportError: (error: SyncError) => void;
}) {
  return (syncParams: SyncParams) => {
    let isCleanedUp = false;
    let isPaused = false;
    let inFlight: Promise<void> | null = null;
    /** Rows this collection's synced state holds, by key. */
    const applied = new Map<string, { row: Row; json: string }>();

    const fetchOnce = async () => {
      try {
        const response = await makeRequest(
          buildSnapshotRequestPath(args.shape.fallbackUrl, args.params),
          { method: 'GET', cache: 'no-store' }
        );

        if (!response.ok) {
          const message = await parseResponseError(
            response,
            `Failed to fetch ${args.shape.table}`
          );
          throw new Error(message);
        }

        const payload = (await response.json()) as unknown;
        const rows = extractRows(payload, args.shape.table);
        snapshotCache.set(args.sourceKey, rows);

        if (!isCleanedUp) {
          applySnapshot(syncParams, rows, applied);
        }
      } catch (error) {
        if (isAbortError(error)) return;

        const message = error instanceof Error ? error.message : 'Fetch failed';
        args.reportError({ message });

        if (!isCleanedUp && !syncParams.collection.isReady()) {
          syncParams.markReady();
        }
      }
    };

    const refreshNow: Refresher = async (fresh = false) => {
      if (isPaused) {
        return;
      }
      if (inFlight) {
        if (!fresh) {
          return inFlight;
        }
        // Results of a fetch that began before a write may be stale.
        await inFlight;
        if (inFlight) {
          // Started after the one we waited on, so after the write too.
          return inFlight;
        }
      }

      inFlight = fetchOnce().finally(() => {
        inFlight = null;
      });
      return inFlight;
    };

    const unregisterRefresher = registerRefresher(args.sourceKey, refreshNow);
    const unregisterPausable = getAuthRuntime().registerShape({
      pause: () => {
        isPaused = true;
      },
      resume: () => {
        isPaused = false;
        void refreshNow();
      },
    });

    const cachedRows = snapshotCache.get(args.sourceKey);
    if (cachedRows) {
      applySnapshot(syncParams, cachedRows, applied);
    }

    void refreshNow();

    const intervalId = globalThis.setInterval(() => {
      if (isPageVisible()) {
        void refreshNow();
      }
    }, POLL_INTERVAL_MS);

    const onVisibilityChange = () => {
      if (isPageVisible()) {
        void refreshNow();
      }
    };
    document.addEventListener('visibilitychange', onVisibilityChange);

    return {
      cleanup: () => {
        isCleanedUp = true;
        globalThis.clearInterval(intervalId);
        document.removeEventListener('visibilitychange', onVisibilityChange);
        unregisterRefresher();
        unregisterPausable();
      },
      loadSubset: () => true as const,
    };
  };
}

async function sendMutation(
  url: string,
  init: RequestInit,
  failureMessage: string
): Promise<void> {
  const response = await makeRequest(url, init);
  if (!response.ok) {
    throw new Error(await parseResponseError(response, failureMessage));
  }
}

/**
 * Each handler sends the change, then waits for a fresh snapshot, so the
 * optimistic row is replaced by the saved one without a flicker.
 */
function buildMutationHandlers(
  mutation: MutationDefinition<unknown, unknown, unknown>,
  sourceKey: string
) {
  return {
    onInsert: async ({ transaction }: MutationFnParams): Promise<void> => {
      await Promise.all(
        transaction.mutations.map((mutationItem) =>
          sendMutation(
            mutation.url,
            {
              method: 'POST',
              body: JSON.stringify(mutationItem.modified),
            },
            `Failed to create ${mutation.name}`
          )
        )
      );
      await refreshSource(sourceKey);
    },

    onUpdate: async ({ transaction }: MutationFnParams): Promise<void> => {
      if (transaction.mutations.length > 1) {
        const updates = transaction.mutations.map((mutationItem) => {
          if (!mutationItem.key) {
            throw new Error(`Failed to update ${mutation.name}: missing key`);
          }

          return {
            id: String(mutationItem.key),
            ...(mutationItem.changes as Record<string, unknown>),
          };
        });

        await sendMutation(
          `${mutation.url}/bulk`,
          { method: 'POST', body: JSON.stringify({ updates }) },
          `Failed to bulk update ${mutation.name}`
        );
      } else {
        const mutationItem = transaction.mutations[0];
        if (!mutationItem?.key) {
          throw new Error(`Failed to update ${mutation.name}: missing key`);
        }

        await sendMutation(
          `${mutation.url}/${mutationItem.key}`,
          { method: 'PATCH', body: JSON.stringify(mutationItem.changes) },
          `Failed to update ${mutation.name}`
        );
      }

      await refreshSource(sourceKey);
    },

    onDelete: async ({ transaction }: MutationFnParams): Promise<void> => {
      await Promise.all(
        transaction.mutations.map((mutationItem) =>
          sendMutation(
            `${mutation.url}/${mutationItem.key}`,
            { method: 'DELETE' },
            `Failed to delete ${mutation.name}`
          )
        )
      );
      await refreshSource(sourceKey);
    },
  };
}

export function createShapeCollection<TRow extends Row>(
  shape: ShapeDefinition<TRow>,
  params: Record<string, string>,
  config?: CollectionConfig,
  mutation?: MutationDefinition<unknown, unknown, unknown>
) {
  const hasMutations = Boolean(mutation);
  const collectionId = buildCollectionId(shape.table, params, hasMutations);
  const sourceKey = buildSourceKey(shape.table, params);

  const cached = collectionCache.get(collectionId);
  if (cached) {
    return cached as typeof cached & { __rowType?: TRow };
  }

  const reportError = createErrorReporter(config);

  const mutationHandlers = mutation
    ? buildMutationHandlers(mutation, sourceKey)
    : {};

  const collection = createCollection({
    id: collectionId,
    getKey: (item: Row) => getRowKey(item),
    gcTime: DEFAULT_GC_TIME_MS,
    sync: {
      sync: createPollingSync({
        sourceKey,
        shape,
        params,
        reportError,
      }),
    },
    ...mutationHandlers,
  } as never) as unknown as ReturnType<typeof createCollection> & {
    __rowType?: TRow;
  };

  collectionCache.set(collectionId, collection);
  return collection;
}
