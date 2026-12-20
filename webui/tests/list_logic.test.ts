import assert from 'node:assert/strict';
import test from 'node:test';
import {
  clampFocusIndex,
  computeNextScrollTop,
  parseCooldown,
  prunePageCache,
  shouldIgnoreListShortcut,
} from '../src/lib/list_logic.ts';

test('parseCooldown handles string, number, null, and whitespace', () => {
  assert.equal(parseCooldown('0.5'), 0.5);
  assert.equal(parseCooldown(' 1.2 '), 1.2);
  assert.equal(parseCooldown(0.8), 0.8);
  assert.ok(Number.isNaN(parseCooldown(null)));
  assert.ok(Number.isNaN(parseCooldown('   ')));
  assert.ok(Number.isNaN(parseCooldown(undefined)));
});

test('computeNextScrollTop resets on scope change and clamps on revision change', () => {
  assert.equal(computeNextScrollTop(1200, 500, 50, 400, true), 0);
  assert.equal(computeNextScrollTop(1200, 0, 50, 400, false), 0);
  assert.equal(computeNextScrollTop(1200, 500, 50, 400, false), 1200);
  assert.equal(computeNextScrollTop(5000, 50, 50, 400, false), 2100);
});

test('clampFocusIndex clears on scope change and clamps on shrink', () => {
  assert.equal(clampFocusIndex(5, 10, true), null);
  assert.equal(clampFocusIndex(null, 10, false), null);
  assert.equal(clampFocusIndex(5, 0, false), null);
  assert.equal(clampFocusIndex(5, 10, false), 5);
  assert.equal(clampFocusIndex(15, 10, false), 9);
});

test('prunePageCache keeps entries nearest to viewport center', () => {
  const cache = new Map<number, string>();
  for (let i = 0; i < 10; i++) cache.set(i, `m${i}`);
  const pruned = prunePageCache(cache, 5, 4);
  assert.equal(pruned.size, 4);
  assert.ok(pruned.has(5));
  assert.ok(pruned.has(4));
  assert.ok(pruned.has(6));
  assert.ok(!pruned.has(0));
  assert.ok(!pruned.has(9));
});

test('shouldIgnoreListShortcut blocks modals and interactive controls', () => {
  assert.equal(shouldIgnoreListShortcut({ tagName: 'DIV' }, true), true);
  assert.equal(shouldIgnoreListShortcut({ tagName: 'INPUT' }, false), true);
  assert.equal(shouldIgnoreListShortcut({ tagName: 'SELECT' }, false), true);
  assert.equal(shouldIgnoreListShortcut({ tagName: 'TEXTAREA' }, false), true);
  assert.equal(shouldIgnoreListShortcut({ tagName: 'BUTTON' }, false), true);
  assert.equal(shouldIgnoreListShortcut({ tagName: 'DIV', isContentEditable: true }, false), true);
  assert.equal(shouldIgnoreListShortcut({ tagName: 'DIV' }, false), false);
});
