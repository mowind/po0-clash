import assert from 'node:assert/strict';
import test from 'node:test';
import { createOptionsPatchQueue } from '../src/lib/options-patch.ts';

const deferred = () => {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
};

function harness(initial = {}) {
  const store = { options: { ...initial }, persisted: { ...initial } };
  const writes = [];
  const errors = [];
  const saved = [];
  const loads = [];
  let writeImpl = async (options) => { store.persisted = options; store.options = options; };
  let loadImpl = async () => { loads.push(store.persisted); return { ...store.persisted }; };
  const patch = createOptionsPatchQueue({
    current: () => store.options,
    replace: (options) => { store.options = options; },
    load: () => loadImpl(),
    write: (options) => { writes.push(options); return writeImpl(options); },
    onError: (error) => errors.push(error),
    onSaved: (patch, previous, next) => saved.push({ patch, previous, next }),
  });
  return { patch, store, writes, errors, saved, loads, setWrite: (impl) => { writeImpl = impl; }, setLoad: (impl) => { loadImpl = impl; } };
}

test('failed options patch reloads the persisted options', async () => {
  const h = harness({ allowLan: false, testUrl: 'old' });
  let wrote;
  h.setWrite(async (options) => { wrote = options; throw new Error('rejected'); });
  const result = await h.patch({ allowLan: true });
  assert.equal(result, false);
  assert.equal(wrote.allowLan, true);
  assert.deepEqual(h.store.options, { allowLan: false, testUrl: 'old' });
  assert.equal(h.errors.length, 1);
  assert.match(String(h.errors[0]), /rejected/);
  assert.equal(h.saved.length, 0);
});

test('a failed patch does not overwrite a later queued user patch', async () => {
  const h = harness({ allowLan: false, ipv6: false });
  const gate = deferred();
  h.setWrite(async (options) => {
    if (h.writes.length === 2) {
      h.store.persisted = options;
      h.store.options = options;
      return;
    }
    await gate.promise;
    throw new Error('first failed');
  });
  const first = h.patch({ allowLan: true });
  const second = h.patch({ ipv6: true });
  await Promise.resolve();
  assert.equal(h.writes.length, 1);
  gate.reject(new Error('first failed'));
  assert.equal(await first, false);
  assert.equal(await second, true);
  assert.deepEqual(h.writes, [
    { allowLan: true, ipv6: false },
    { allowLan: false, ipv6: true },
  ]);
  assert.deepEqual(h.store.options, { allowLan: false, ipv6: true });
  assert.equal(h.errors.length, 1);
});

test('option patches run in invocation order and report saved options', async () => {
  const h = harness({ port: 1 });
  h.setWrite(async (options) => { await Promise.resolve(); h.store.persisted = options; h.store.options = options; });
  const first = h.patch({ port: 2 });
  const second = h.patch({ logLevel: 'debug' });
  assert.equal(await first, true);
  assert.equal(await second, true);
  assert.deepEqual(h.store.options, { port: 2, logLevel: 'debug' });
  assert.equal(h.saved.length, 2);
  assert.deepEqual(h.saved[1].previous, { port: 2 });
  assert.deepEqual(h.saved[1].next, { port: 2, logLevel: 'debug' });
});

test('failed options patch reports reload errors and restores the last known options', async () => {
  const h = harness({ testUrl: 'old' });
  let n = 0;
  const patch = createOptionsPatchQueue({
    current: () => h.store.options,
    replace: (options) => { h.store.options = options; },
    load: async () => { n += 1; throw new Error('read failed'); },
    write: () => Promise.reject(new Error('write failed')),
    onError: (error) => h.errors.push(error),
  });
  assert.equal(await patch({ testUrl: 'new' }), false);
  assert.deepEqual(h.store.options, { testUrl: 'old' });
  assert.equal(n, 1);
  assert.equal(h.errors.length, 2);
});

test('a stale options load cannot overwrite a newer successful patch', async () => {
  const h = harness({ allowLan: false, testUrl: 'old' });
  const gate = deferred();
  h.setLoad(async () => {
    await gate.promise;
    return { allowLan: false, testUrl: 'old' };
  });
  const loading = h.patch.load();
  await Promise.resolve();
  const patching = h.patch({ allowLan: true });
  assert.equal(h.writes.length, 0);
  gate.resolve();
  await loading;
  assert.equal(await patching, true);
  assert.deepEqual(h.store.options, { allowLan: true, testUrl: 'old' });
  assert.deepEqual(h.store.persisted, { allowLan: true, testUrl: 'old' });
});
