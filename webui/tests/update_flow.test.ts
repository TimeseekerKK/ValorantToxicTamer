import assert from 'node:assert/strict';
import test from 'node:test';
import type { UpdateState } from '../src/lib/types.ts';
import { createUpdateFlow, type UpdateFlowSnapshot } from '../src/lib/update_flow.ts';

function makeState(overrides: Partial<UpdateState> = {}): UpdateState {
  return {
    current: '3.2.0',
    feed: 'https://timeseekerkk.github.io/ValorantToxicTamer/updates.json',
    channel: 'stable',
    invalid_prefs: false,
    busy: false,
    phase: 'idle',
    message: '点击「检查更新」后才会联网。',
    received: 0,
    expected: 0,
    available: null,
    verified: null,
    ...overrides,
  };
}

function createHarness(
  handler: (method: string, params?: Record<string, unknown>) => Promise<unknown>,
) {
  const calls: Array<{ method: string; params?: Record<string, unknown> }> = [];
  let latest: UpdateFlowSnapshot = {
    state: null,
    loading: false,
    submitting: false,
    error: '',
    confirmInstall: false,
  };
  let nextTimerId = 1;
  const timers = new Map<number, () => void>();

  const flow = createUpdateFlow({
    rpc: <T>(method: string, params?: Record<string, unknown>) => {
      calls.push({ method, params });
      return handler(method, params) as Promise<T>;
    },
    onChange(snap) {
      latest = snap;
    },
    scheduleTimeout(fn) {
      const id = nextTimerId++;
      timers.set(id, fn);
      return id;
    },
    clearScheduledTimeout(handle) {
      timers.delete(handle as number);
    },
  });

  async function flushMicrotasks() {
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
    }
  }

  async function runNextTimer() {
    const first = timers.entries().next();
    if (first.done) return false;
    const [id, fn] = first.value;
    timers.delete(id);
    fn();
    await flushMicrotasks();
    return true;
  }

  return {
    flow,
    calls,
    timers,
    getSnapshot: () => latest,
    flushMicrotasks,
    runNextTimer,
  };
}

test('open fetches update_state once and does not cancel', async () => {
  const h = createHarness(async (method) => {
    if (method === 'update_state') return makeState();
    throw new Error(`unexpected ${method}`);
  });

  h.flow.open();
  await h.flushMicrotasks();

  assert.deepEqual(
    h.calls.map((c) => c.method),
    ['update_state'],
  );
  assert.equal(h.getSnapshot().state?.phase, 'idle');
  assert.equal(h.timers.size, 0);
});

test('startCheck polls until settled without sending update_cancel', async () => {
  let pollCount = 0;
  const h = createHarness(async (method) => {
    if (method === 'update_state') {
      pollCount += 1;
      if (pollCount === 1) return makeState();
      if (pollCount === 2) return makeState({ busy: true, phase: 'checking' });
      return makeState({
        busy: false,
        phase: 'available',
        available: {
          version: 'v3.2.1',
          url: 'https://example.test/setup.exe',
          size: 100,
          digest: 'sha256:abc',
          downgrade_warning: false,
        },
      });
    }
    if (method === 'update_check') {
      return makeState({ busy: true, phase: 'checking' });
    }
    throw new Error(`unexpected ${method}`);
  });

  h.flow.open();
  await h.flushMicrotasks();

  await h.flow.startCheck();
  assert.equal(h.getSnapshot().state?.phase, 'checking');
  assert.equal(h.timers.size, 1);

  assert.equal(await h.runNextTimer(), true);
  assert.equal(h.getSnapshot().state?.phase, 'checking');
  assert.equal(h.timers.size, 1);

  assert.equal(await h.runNextTimer(), true);
  assert.equal(h.getSnapshot().state?.phase, 'available');
  assert.equal(h.timers.size, 0);
  assert.equal(
    h.calls.some((c) => c.method === 'update_cancel'),
    false,
  );
});

test('startDownload polls progress and stops on verified', async () => {
  let stateCalls = 0;
  const h = createHarness(async (method) => {
    if (method === 'update_state') {
      stateCalls += 1;
      if (stateCalls === 1) {
        return makeState({
          phase: 'available',
          available: {
            version: 'v3.2.1',
            url: 'https://example.test/setup.exe',
            size: 100,
            digest: 'sha256:abc',
            downgrade_warning: false,
          },
        });
      }
      return makeState({
        busy: false,
        phase: 'verified',
        received: 100,
        expected: 100,
        verified: { version: 'v3.2.1', downgrade_warning: false },
      });
    }
    if (method === 'update_download') {
      return makeState({ busy: true, phase: 'downloading', received: 40, expected: 100 });
    }
    throw new Error(`unexpected ${method}`);
  });

  h.flow.open();
  await h.flushMicrotasks();

  await h.flow.startDownload();
  assert.equal(h.getSnapshot().state?.phase, 'downloading');
  assert.equal(h.timers.size, 1);

  assert.equal(await h.runNextTimer(), true);
  assert.equal(h.getSnapshot().state?.phase, 'verified');
  assert.equal(h.timers.size, 0);
});

test('stale update_state response does not overwrite checking state', async () => {
  let resolveStale: ((value: UpdateState) => void) | null = null;
  const h = createHarness(async (method) => {
    if (method === 'update_state') {
      if (!resolveStale) return makeState();
      return await new Promise<UpdateState>((resolve) => {
        resolveStale = resolve;
      });
    }
    if (method === 'update_check') {
      return makeState({ busy: true, phase: 'checking' });
    }
    throw new Error(`unexpected ${method}`);
  });

  h.flow.open();
  await h.flushMicrotasks();

  // Trigger an in-flight update_state that resolves after startCheck
  resolveStale = () => {};
  const stalePromise = h.flow.fetchState();
  await h.flow.startCheck();
  resolveStale(makeState({ busy: false, phase: 'idle' }));
  await stalePromise;

  assert.equal(h.getSnapshot().state?.phase, 'checking');
  assert.equal(h.timers.size, 1);
});

test('close cancels once only when busy and clears pending timer', async () => {
  const h = createHarness(async (method) => {
    if (method === 'update_state') return makeState();
    if (method === 'update_check') return makeState({ busy: true, phase: 'checking' });
    if (method === 'update_cancel') return { cancelled: true };
    throw new Error(`unexpected ${method}`);
  });

  h.flow.open();
  await h.flushMicrotasks();
  h.flow.close();
  assert.equal(
    h.calls.filter((c) => c.method === 'update_cancel').length,
    0,
  );

  h.flow.open();
  await h.flushMicrotasks();
  await h.flow.startCheck();
  assert.equal(h.timers.size, 1);

  h.flow.close();
  h.flow.close();
  await h.flushMicrotasks();
  assert.equal(
    h.calls.filter((c) => c.method === 'update_cancel').length,
    1,
  );
  assert.equal(h.timers.size, 0);
  assert.equal(h.getSnapshot().state, null);
});

test('retry after initial update_state error clears error on success', async () => {
  let attempt = 0;
  const h = createHarness(async (method) => {
    if (method === 'update_state') {
      attempt += 1;
      if (attempt === 1) throw new Error('network error');
      return makeState();
    }
    throw new Error(`unexpected ${method}`);
  });

  h.flow.open();
  await h.flushMicrotasks();
  assert.equal(h.getSnapshot().error, 'network error');

  h.flow.retry();
  await h.flushMicrotasks();
  assert.equal(h.getSnapshot().error, '');
  assert.equal(h.getSnapshot().state?.phase, 'idle');
});
