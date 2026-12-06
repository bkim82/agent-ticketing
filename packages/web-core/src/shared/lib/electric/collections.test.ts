import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from 'vitest';
import type { MutationDefinition, ShapeDefinition } from 'shared/remote-types';

type Row = { id: string; project_id: string; title: string };

// Minimal browser globals the collection layer touches.
const visibilityListeners = new Set<() => void>();
const fakeDocument = {
  visibilityState: 'visible' as 'visible' | 'hidden',
  addEventListener: (_: string, fn: () => void) => visibilityListeners.add(fn),
  removeEventListener: (_: string, fn: () => void) =>
    visibilityListeners.delete(fn),
};

let serverRows: Row[] = [];
const requests: Array<{ method: string; url: string }> = [];
let shapes: { pause: () => void; resume: () => void }[] = [];

const shape = {
  table: 'issues',
  params: ['project_id'],
  url: '/v1/shape/issues',
  fallbackUrl: '/v1/fallback/issues',
} as unknown as ShapeDefinition<Row>;

const mutation = {
  name: 'Issue',
  url: '/v1/issues',
} as unknown as MutationDefinition<unknown, unknown, unknown>;

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

function countFor(projectId: string): number {
  return requests.filter((r) => r.url.includes(`project_id=${projectId}`))
    .length;
}

async function flush(times = 5) {
  for (let i = 0; i < times; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

let createShapeCollection: typeof import('./collections').createShapeCollection;

beforeAll(async () => {
  vi.stubGlobal('document', fakeDocument);
  vi.stubGlobal('__APP_VERSION__', 'test');

  const { configureAuthRuntime } = await import('@/shared/lib/auth/runtime');
  configureAuthRuntime({
    getToken: async () => 'token',
    triggerRefresh: async () => 'token',
    registerShape: (s) => {
      shapes.push(s);
      return () => {
        shapes = shapes.filter((x) => x !== s);
      };
    },
    getCurrentUser: async () => ({ user_id: 'u1' }),
  });

  const { setRemoteApiBase } = await import('@/shared/lib/remoteApi');
  setRemoteApiBase('https://api.test');

  ({ createShapeCollection } = await import('./collections'));
});

beforeEach(() => {
  serverRows = [{ id: 'a', project_id: 'p1', title: 'First' }];
  requests.length = 0;

  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      requests.push({ method, url });

      if (method === 'GET' && url.includes('/v1/fallback/issues')) {
        return jsonResponse({ issues: serverRows });
      }
      if (method === 'POST' && url.endsWith('/v1/issues')) {
        const body = JSON.parse(String(init?.body)) as Row;
        serverRows = [...serverRows, { ...body, title: `${body.title}!` }];
        return jsonResponse({ data: body, txid: 1 });
      }
      return jsonResponse({ message: 'not found' }, 404);
    })
  );
});

afterEach(() => {
  vi.useRealTimers();
});

describe('createShapeCollection (polling)', () => {
  it('loads rows from the snapshot route with the scope params', async () => {
    const collection = createShapeCollection(shape, { project_id: 'p1' });
    await collection.preload();
    await flush();

    expect(collection.toArray.map((r) => (r as Row).id)).toEqual(['a']);
    expect(requests[0]).toEqual({
      method: 'GET',
      url: 'https://api.test/v1/fallback/issues?project_id=p1',
    });
  });

  it('shows the saved row after an insert, without waiting for a poll', async () => {
    const collection = createShapeCollection(
      shape,
      { project_id: 'p2' },
      undefined,
      mutation
    );
    await collection.preload();
    await flush();

    const tx = collection.insert({ id: 'b', project_id: 'p2', title: 'New' });
    await tx.isPersisted.promise;
    await flush();

    const methods = requests.map((r) => r.method);
    expect(methods.lastIndexOf('GET')).toBeGreaterThan(methods.indexOf('POST'));
    const saved = collection.toArray.find((r) => (r as Row).id === 'b') as
      Row | undefined;
    // The server's version (with its change to the title) is shown.
    expect(saved?.title).toBe('New!');
  });

  it('polls only while visible, and refreshes when the page returns', async () => {
    vi.useFakeTimers();
    const collection = createShapeCollection(shape, { project_id: 'p3' });
    await collection.preload();
    await vi.advanceTimersByTimeAsync(0);
    const initial = countFor('p3');

    await vi.advanceTimersByTimeAsync(5_000);
    expect(countFor('p3')).toBe(initial + 1);

    fakeDocument.visibilityState = 'hidden';
    await vi.advanceTimersByTimeAsync(15_000);
    expect(countFor('p3')).toBe(initial + 1);

    fakeDocument.visibilityState = 'visible';
    for (const listener of visibilityListeners) listener();
    await vi.advanceTimersByTimeAsync(0);
    expect(countFor('p3')).toBe(initial + 2);
  });

  it('stops polling while the session is paused', async () => {
    vi.useFakeTimers();
    const collection = createShapeCollection(shape, { project_id: 'p4' });
    await collection.preload();
    await vi.advanceTimersByTimeAsync(0);
    const initial = countFor('p4');

    for (const s of shapes) s.pause();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(countFor('p4')).toBe(initial);

    for (const s of shapes) s.resume();
    await vi.advanceTimersByTimeAsync(0);
    expect(countFor('p4')).toBe(initial + 1);
  });

  it("applies another person's edits and deletes on the next poll", async () => {
    vi.useFakeTimers();
    serverRows = [
      { id: 'x', project_id: 'p5', title: 'Keep' },
      { id: 'y', project_id: 'p5', title: 'Remove' },
    ];
    const collection = createShapeCollection(shape, { project_id: 'p5' });
    await collection.preload();
    await vi.advanceTimersByTimeAsync(0);
    expect(collection.toArray.map((r) => (r as Row).id).sort()).toEqual([
      'x',
      'y',
    ]);

    serverRows = [{ id: 'x', project_id: 'p5', title: 'Edited' }];
    await vi.advanceTimersByTimeAsync(5_000);

    expect(
      collection.toArray.map((r) => [(r as Row).id, (r as Row).title])
    ).toEqual([['x', 'Edited']]);
  });
});
