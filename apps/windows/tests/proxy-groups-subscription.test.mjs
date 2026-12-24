import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createProxy, isChanged } from 'proxy-compare';
import { proxy, snapshot } from 'valtio';

const source = readFileSync(new URL('../src/pages/proxies/ProxyGroups.tsx', import.meta.url), 'utf8');

test('ProxyGroups subscribes to delayPendingRevision for pending-only snapshot changes', () => {
  const snapshotCall = source.match(/const\s*\{([^}]+)\}\s*=\s*useSnapshot\(app\)/);
  assert.ok(snapshotCall, 'ProxyGroups must read the app snapshot');
  const fields = snapshotCall[1].split(',').map((field) => field.trim().split(':')[0].trim());
  assert.ok(fields.includes('delayPendingRevision'), 'ProxyGroups must read delayPendingRevision from useSnapshot(app)');
  assert.match(source, /const nodeTesting = useCallback\(\(name: string\) => isTestingNode\(name, busy\), \[busy, delayPendingRevision\]\);/);
  assert.match(source, /nodeTesting\(node\.name\)/);

  const state = proxy({ groups: [], busy: {}, status: null, delayPendingRevision: 0, page: 'home' });
  const previous = snapshot(state);
  const affected = new WeakMap();
  const tracked = createProxy(previous, affected, new WeakMap(), new WeakMap());
  for (const field of fields) void tracked[field];
  state.page = 'other';
  assert.equal(isChanged(previous, snapshot(state), affected), false);
  state.delayPendingRevision += 1;
  assert.equal(isChanged(previous, snapshot(state), affected), true);
});
