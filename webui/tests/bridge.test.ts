import assert from 'node:assert/strict';
import test from 'node:test';
import { createRpcClient } from '../src/lib/bridge_core.ts';

test('createRpcClient resolves ok responses and rejects error responses', async () => {
  const sent: Array<{ id: number; method: string }> = [];
  const client = createRpcClient<{ event: string }>((raw) => {
    sent.push(JSON.parse(raw));
  });

  const p1 = client.rpc<number>('ping');
  client.handleMessage({ id: sent[0]!.id, ok: true, result: 42 });
  assert.equal(await p1, 42);

  const p2 = client.rpc('fail');
  client.handleMessage({ id: sent[1]!.id, ok: false, error: 'boom' });
  await assert.rejects(p2, /boom/);
  assert.equal(client.pendingCount(), 0);
});

test('createRpcClient times out hanging requests and clears pending map', async () => {
  const client = createRpcClient<{ event: string }>(() => {}, { timeoutMs: 25 });
  await assert.rejects(client.rpc('stuck'), /请求超时：stuck/);
  assert.equal(client.pendingCount(), 0);
});

test('createRpcClient cleans up when postMessage throws synchronously', async () => {
  const client = createRpcClient<{ event: string }>(() => {
    throw new Error('pipe closed');
  });
  await assert.rejects(client.rpc('ping'), /pipe closed/);
  assert.equal(client.pendingCount(), 0);
});

test('createRpcClient isolates event listener failures', () => {
  const client = createRpcClient<{ event: string }>(() => {});
  const seen: string[] = [];
  client.onEvent(() => {
    throw new Error('listener error');
  });
  client.onEvent((ev) => seen.push(ev.event));
  client.emitEvent({ event: 'state_changed' });
  assert.deepEqual(seen, ['state_changed']);
});
