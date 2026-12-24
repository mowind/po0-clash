import assert from 'node:assert/strict';
import test from 'node:test';
import { createChangeSync } from '../src/lib/change-sync.ts';
import { changeEffect } from '../src/lib/change-effects.ts';

const deferred = () => {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
};

const settle = () => new Promise((resolve) => setImmediate(resolve));

function manualScheduler() {
  let nextId = 1;
  const timers = new Map();
  const schedule = (fn, ms) => {
    const id = nextId++;
    timers.set(id, { fn, ms });
    return id;
  };
  const cancel = (id) => { timers.delete(id); };
  const flush = () => {
    const entries = [...timers.entries()];
    timers.clear();
    for (const [, timer] of entries) timer.fn();
  };
  return { schedule, cancel, flush, timers };
}

function harness(loadOverrides = {}, hidden = false) {
  const calls = [];
  const errors = [];
  const scheduler = manualScheduler();
  const state = { hidden };
  const load = {
    status: async () => { calls.push('status'); return { routeChanged: false, exitIp: false }; },
    groups: async () => { calls.push('groups'); },
    profiles: async () => { calls.push('profiles'); },
    whitelist: async () => { calls.push('whitelist'); },
    exitIp: async () => { calls.push('exitIp'); },
    ...loadOverrides,
  };
  const sync = createChangeSync({
    load,
    isHidden: () => state.hidden,
    onError: (resource, error) => errors.push({ resource, error }),
    schedule: scheduler.schedule,
    cancel: scheduler.cancel,
    delayMs: 20,
  });
  return { sync, calls, errors, scheduler, state };
}

test('select-node burst loads status once, then one groups and one exit IP query', async () => {
  const { sync, calls, scheduler } = harness({
    status: async () => { calls.push('status'); return { routeChanged: true, exitIp: true }; },
  });
  sync.notify(['groups', 'status']);
  sync.notify('groups');
  sync.notify('status');
  assert.equal(scheduler.timers.size, 1);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp']);
  assert.equal(scheduler.timers.size, 0);
});

test('status-only route change reuses the same epoch for groups and exit IP', async () => {
  const { sync, calls, scheduler } = harness({
    status: async () => { calls.push('status'); return { routeChanged: true, exitIp: true }; },
  });
  sync.notify('status');
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp']);
});

test('duplicate event during an in-flight load triggers one trailing refresh', async () => {
  const gates = [];
  let applied = 0;
  const staleAtResolve = [];
  const { sync, scheduler } = harness({
    status: async (ctx) => {
      const gate = deferred();
      gates.push({ gate, ctx });
      const effect = await gate.promise;
      staleAtResolve.push(ctx.stale());
      if (!ctx.stale()) applied += 1;
      return effect;
    },
  });
  sync.notify('status');
  scheduler.flush();
  await settle();
  assert.equal(gates.length, 1);
  sync.notify('status');
  gates[0].gate.resolve({ routeChanged: false, exitIp: false });
  await settle();
  assert.equal(gates.length, 2);
  assert.equal(staleAtResolve[0], true);
  gates[1].gate.resolve({ routeChanged: false, exitIp: false });
  await settle();
  assert.equal(gates.length, 2);
  assert.equal(applied, 1);
  assert.equal(staleAtResolve[1], false);
  assert.equal(sync.pending(), false);
});

test('hidden window defers event refreshes and resumes with one coalesced sync', async () => {
  const { sync, calls, scheduler, state } = harness({}, true);
  sync.notify(['groups', 'status', 'whitelist']);
  assert.equal(scheduler.timers.size, 0);
  await settle();
  assert.deepEqual(calls, []);
  state.hidden = false;
  sync.setHidden(false);
  assert.equal(scheduler.timers.size, 1);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'whitelist']);
  assert.equal(scheduler.timers.size, 0);
});

test('explicit refresh runs while hidden and resolves even if a newer event arrives in flight', async () => {
  const gates = [];
  const { sync, calls, scheduler, state } = harness({
    status: async () => {
      calls.push('status');
      const gate = deferred();
      gates.push(gate);
      return gate.promise;
    },
  }, true);
  let resolved = false;
  const pending = sync.refresh('status').then(() => { resolved = true; });
  scheduler.flush();
  await settle();
  assert.equal(gates.length, 1);
  sync.notify('status');
  gates[0].resolve({ routeChanged: false, exitIp: false });
  await settle();
  assert.equal(resolved, false);
  assert.equal(gates.length, 2);
  gates[1].resolve({ routeChanged: false, exitIp: false });
  await pending;
  assert.equal(resolved, true);
  assert.equal(state.hidden, true);
});

test('explicit refresh while hidden executes exit IP lookup', async () => {
  const { sync, calls, scheduler } = harness({}, true);
  const pending = sync.refresh('exitIp');
  scheduler.flush();
  await pending;
  assert.deepEqual(calls, ['exitIp']);
});

test('identical concurrent explicit refreshes share one loader call', async () => {
  const { sync, calls, scheduler } = harness();
  const first = sync.refresh('exitIp');
  const second = sync.refresh('exitIp');
  scheduler.flush();
  await Promise.all([first, second]);
  assert.deepEqual(calls, ['exitIp']);
});

test('whitelist-only change does not refresh status or groups', async () => {
  const { sync, calls, scheduler } = harness();
  sync.notify('whitelist');
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['whitelist']);
});

test('providers and groups events in one burst refresh status and groups once', async () => {
  const { sync, calls, scheduler } = harness();
  sync.notify(changeEffect('providers').kinds);
  sync.notify(changeEffect('groups').kinds);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups']);
});

test('loader failure reports once, resolves waiters, and does not spin', async () => {
  const { sync, errors, scheduler } = harness({
    status: async () => { throw new Error('offline'); },
  });
  const pending = sync.refresh('status');
  scheduler.flush();
  await pending;
  await settle();
  assert.equal(errors.length, 1);
  assert.equal(errors[0].resource, 'status');
  assert.equal(scheduler.timers.size, 0);
  assert.equal(sync.pending(), false);
});

test('exit IP in flight does not block status and groups after switching nodes', async () => {
  const gates = [deferred(), deferred()];
  let exitCalls = 0;
  const published = [];
  const { sync, calls, scheduler } = harness({
    status: async () => { calls.push('status'); return { routeChanged: true, exitIp: true }; },
    exitIp: async (ctx) => {
      calls.push('exitIp');
      const index = exitCalls++;
      await gates[index].promise;
      if (!ctx.stale()) published.push(index);
    },
  });
  sync.notify(['groups', 'status']);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp']);
  sync.notify(['status', 'groups']);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp', 'status', 'groups', 'exitIp']);
  assert.equal(published.length, 0);
  gates[0].resolve();
  await settle();
  assert.deepEqual(published, []);
  gates[1].resolve();
  await settle();
  assert.deepEqual(published, [1]);
  assert.equal(sync.pending(), false);
});

test('stopping the proxy invalidates an in-flight exit IP result without waiting for it', async () => {
  const gate = deferred();
  let stopped = false;
  let exitCalls = 0;
  let published = 0;
  const { sync, calls, errors, scheduler } = harness({
    status: async () => {
      calls.push('status');
      return stopped ? { routeChanged: true, exitIp: false } : { routeChanged: true, exitIp: true };
    },
    exitIp: async (ctx) => {
      calls.push('exitIp');
      exitCalls += 1;
      await gate.promise;
      if (!ctx.stale()) published += 1;
    },
  });
  sync.notify(['groups', 'status']);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp']);
  stopped = true;
  sync.notify(['status', 'groups']);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp', 'status', 'groups']);
  assert.equal(sync.pending(), false);
  gate.reject(new Error('timeout'));
  await settle();
  assert.equal(exitCalls, 1);
  assert.equal(published, 0);
  assert.deepEqual(errors, []);
});

test('manual refresh forces a new exit IP query after an earlier result', async () => {
  const { sync, calls, scheduler } = harness();
  const first = sync.refresh('exitIp');
  await first;
  assert.deepEqual(calls, ['exitIp']);
  const second = sync.refresh('exitIp');
  await second;
  assert.deepEqual(calls, ['exitIp', 'exitIp']);
  assert.equal(scheduler.timers.size, 0);
});

test('manual refresh during an event exit retires the old result and runs one forced query', async () => {
  const gates = [deferred(), deferred()];
  let exitCalls = 0;
  const published = [];
  const { sync, calls, scheduler } = harness({
    status: async () => { calls.push('status'); return { routeChanged: true, exitIp: true }; },
    exitIp: async (ctx) => {
      calls.push('exitIp');
      const index = exitCalls++;
      await gates[index].promise;
      if (!ctx.stale()) published.push(index);
    },
  });
  sync.notify('status');
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp']);
  let resolved = false;
  const pending = sync.refresh('exitIp').then(() => { resolved = true; });
  assert.equal(exitCalls, 1);
  gates[0].resolve();
  await settle();
  assert.equal(exitCalls, 2);
  assert.equal(resolved, false);
  assert.deepEqual(published, []);
  gates[1].resolve();
  await pending;
  assert.equal(resolved, true);
  assert.deepEqual(published, [1]);
  assert.equal(sync.pending(), false);
});

test('a network generation status change invalidates an in-flight exit IP without a groups refresh', async () => {
  const gates = [deferred(), deferred()];
  let exitCalls = 0;
  let second = false;
  const published = [];
  const { sync, calls, scheduler } = harness({
    status: async () => {
      calls.push('status');
      return second ? { invalidateExitIp: true, exitIp: true } : { routeChanged: true, exitIp: true };
    },
    exitIp: async (ctx) => {
      calls.push('exitIp');
      const index = exitCalls++;
      await gates[index].promise;
      if (!ctx.stale()) published.push(index);
    },
  });
  sync.notify('status');
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp']);
  second = true;
  sync.notify('status');
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'exitIp', 'status', 'exitIp']);
  assert.equal(published.length, 0);
  gates[0].resolve();
  await settle();
  assert.deepEqual(published, []);
  gates[1].resolve();
  await settle();
  assert.deepEqual(published, [1]);
  assert.equal(sync.pending(), false);
});

test('a configGeneration bump from the F7 Status + Groups burst refreshes groups and exit IP once', async () => {
  let generation = 0;
  const { sync, calls, scheduler } = harness({
    status: async () => {
      calls.push('status');
      return generation ? { routeChanged: true, exitIp: true } : { routeChanged: false, exitIp: false };
    },
  });
  sync.notify(changeEffect('status').kinds);
  sync.notify(changeEffect('groups').kinds);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups']);
  generation = 1;
  sync.notify(changeEffect('status').kinds);
  sync.notify(changeEffect('groups').kinds);
  scheduler.flush();
  await settle();
  assert.deepEqual(calls, ['status', 'groups', 'status', 'groups', 'exitIp']);
});
