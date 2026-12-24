import assert from 'node:assert/strict';
import test from 'node:test';
import { adoptDelays, applyDelays, createDelayBatchClient, withDelays } from '../src/lib/delay-batch.ts';

const deferred = () => {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
};

const settle = () => new Promise((resolve) => setImmediate(resolve));

const sampleGroups = () => [
  { name: 'G1', now: 'a', nodes: [{ name: 'a', delay: null }, { name: 'b', delay: 10 }] },
  { name: 'G2', now: 'c', nodes: [{ name: 'c', delay: 5 }] },
];

test('applyDelays keeps untouched groups, nodes, and the array reference stable', () => {
  const groups = sampleGroups();
  const delays = new Map([['a', 42]]);
  const next = applyDelays(groups, delays);
  assert.notEqual(next, groups);
  assert.equal(next[1], groups[1]);
  assert.equal(next[0].nodes[1], groups[0].nodes[1]);
  assert.equal(next[0].nodes[0].delay, 42);
  assert.equal(groups[0].nodes[0].delay, null);
  assert.equal(applyDelays(next, delays), next);
  const zero = applyDelays(next, new Map([['b', 0]]));
  assert.equal(zero[0].nodes[1].delay, 0);
  assert.deepEqual(withDelays(groups, delays), next);
});

test('adoptDelays lets returned node delays replace stale cached delays', () => {
  const groups = [{ name: 'G', now: 'a', nodes: [{ name: 'a', delay: 30 }, { name: 'b', delay: null }] }];
  const delays = new Map([['a', 100], ['b', 55]]);
  adoptDelays(groups, delays);
  assert.equal(delays.get('a'), 30);
  assert.equal(delays.get('b'), 55);
  assert.deepEqual(withDelays(groups, delays)[0].nodes.map((node) => node.delay), [30, 55]);
});

test('batch client polls once after start, applies progressive deltas, and finishes', async () => {
  const calls = [];
  const polls = [];
  const invoke = async (command, args) => {
    calls.push({ command, args });
    if (command === 'start_delay_test') return { id: 1, total: 3 };
    if (command === 'delay_test_status') {
      const d = deferred();
      polls.push({ args, d });
      return d.promise;
    }
    throw new Error(`unexpected ${command}`);
  };
  const events = { starts: [], progress: [], ends: [], errors: [] };
  const client = createDelayBatchClient({
    invoke,
    hooks: {
      onStart: (meta) => events.starts.push(meta),
      onProgress: (results, progress, meta, terminal) => events.progress.push({ results, progress, meta, terminal }),
      onEnd: (state, meta) => events.ends.push({ state, meta }),
      onError: (error) => events.errors.push(error),
    },
  });
  const result = client.start(['a', 'b', 'a', 'c'], ['G1'], 'p1');
  await settle();
  assert.deepEqual(calls[0], { command: 'start_delay_test', args: { nodes: ['a', 'b', 'c'] } });
  assert.equal(polls.length, 1);
  assert.deepEqual(polls[0].args, { id: 1, cursor: 0 });
  assert.equal(events.starts[0].total, 3);
  assert.equal(events.starts[0].context, 'p1');
  assert.equal(client.isActive(), true);
  assert.equal(client.isPending('a'), true);
  client.onEvent();
  client.onEvent();
  assert.equal(polls.length, 1);
  polls[0].d.resolve({ id: 1, state: 'Running', total: 3, done: 1, results: [{ name: 'a', delay: 100 }], next_cursor: 1 });
  await settle();
  assert.equal(polls.length, 2);
  assert.deepEqual(polls[1].args, { id: 1, cursor: 1 });
  assert.equal(client.isPending('a'), false);
  assert.equal(client.isPending('b'), true);
  polls[1].d.resolve({ id: 1, state: 'Completed', total: 3, done: 3, results: [{ name: 'b', delay: 0 }, { name: 'c', delay: 50 }], nextCursor: 3 });
  assert.equal(await result, 'completed');
  assert.equal(client.isActive(), false);
  assert.equal(client.progress(), null);
  assert.equal(events.ends.length, 1);
  assert.equal(events.ends[0].state, 'completed');
  assert.deepEqual(events.progress.map((e) => e.progress), [{ done: 1, total: 3 }, { done: 3, total: 3 }]);
  assert.equal(events.progress[1].terminal, true);
  assert.equal(events.errors.length, 0);
});

test('pending change notifications fire when a result keeps the same delay', async () => {
  const polls = [];
  const invoke = async (command) => {
    if (command === 'start_delay_test') return { id: 4, total: 2 };
    if (command === 'delay_test_status') {
      const d = deferred();
      polls.push(d);
      return d.promise;
    }
    throw new Error(`unexpected ${command}`);
  };
  const pending = [];
  const progress = [];
  const client = createDelayBatchClient({
    invoke,
    hooks: {
      onPendingChange: (names) => pending.push([...names]),
      onProgress: (results) => progress.push(results.length),
    },
  });
  const groups = [{ name: 'G', now: 'a', nodes: [{ name: 'a', delay: 30 }, { name: 'b', delay: 30 }] }];
  assert.equal(applyDelays(groups, new Map([['a', 30]])), groups);

  const result = client.start(['a', 'b'], ['G']);
  await settle();
  assert.deepEqual(pending, [['a', 'b']]);
  client.onEvent();
  polls[0].resolve({ id: 4, state: 'running', total: 2, done: 1, results: [{ name: 'a', delay: 30 }], nextCursor: 1 });
  await settle();
  assert.deepEqual(pending, [['a', 'b'], ['b']]);
  polls[1].resolve({ id: 4, state: 'completed', total: 2, done: 2, results: [{ name: 'b', delay: 30 }], nextCursor: 2 });
  assert.equal(await result, 'completed');
  assert.deepEqual(pending, [['a', 'b'], ['b'], []]);
  assert.deepEqual(progress, [1, 1]);
});

test('batch client cancel flushes committed results and ends cancelled', async () => {
  const calls = [];
  const polls = [];
  const invoke = async (command, args) => {
    calls.push({ command, args });
    if (command === 'start_delay_test') return { id: 7, total: 2 };
    if (command === 'delay_test_status') {
      const d = deferred();
      polls.push(d);
      return d.promise;
    }
    if (command === 'cancel_delay_test') return null;
    throw new Error(`unexpected ${command}`);
  };
  const ends = [];
  const progress = [];
  const client = createDelayBatchClient({
    invoke,
    hooks: {
      onProgress: (results, p) => progress.push({ results, p }),
      onEnd: (state) => ends.push(state),
    },
  });
  const result = client.start(['a', 'b'], ['G']);
  await settle();
  polls[0].resolve({ id: 7, state: 'running', total: 2, done: 1, results: [{ name: 'a', delay: 20 }], nextCursor: 1 });
  await settle();
  client.onEvent();
  await settle();
  assert.equal(polls.length, 2);
  const cancelling = client.cancel();
  await settle();
  assert.deepEqual(calls.at(-1), { command: 'cancel_delay_test', args: { id: 7 } });
  polls[1].resolve({ id: 7, state: 'cancelled', total: 2, done: 1, results: [], nextCursor: 1 });
  await cancelling;
  assert.equal(await result, 'cancelled');
  assert.deepEqual(ends, ['cancelled']);
  assert.equal(progress.length, 2);
  assert.equal(progress[1].p.done, 1);
});

test('batch client invalidate drops late results and reports superseded', async () => {
  const calls = [];
  const polls = [];
  let progress = 0;
  const invoke = async (command, args) => {
    calls.push({ command, args });
    if (command === 'start_delay_test') return { id: 2, total: 2 };
    if (command === 'cancel_delay_test') return null;
    const d = deferred();
    polls.push(d);
    return d.promise;
  };
  const ends = [];
  const client = createDelayBatchClient({
    invoke,
    hooks: {
      onProgress: () => { progress += 1; },
      onEnd: (state) => ends.push(state),
    },
  });
  const result = client.start(['a', 'b'], ['G']);
  await settle();
  client.invalidate();
  assert.deepEqual(calls.at(-1), { command: 'cancel_delay_test', args: { id: 2 } });
  assert.equal(await result, 'superseded');
  assert.deepEqual(ends, ['superseded']);
  polls[0].resolve({ id: 2, state: 'completed', total: 2, done: 2, results: [{ name: 'a', delay: 1 }], nextCursor: 1 });
  await settle();
  assert.equal(progress, 0);
  assert.equal(client.isActive(), false);
});

test('new batch supersedes an active batch and serializes start invocations', async () => {
  const starts = [];
  const polls = [];
  const cancelled = [];
  const invoke = async (command, args) => {
    if (command === 'start_delay_test') {
      const d = deferred();
      starts.push({ args, d });
      return d.promise;
    }
    if (command === 'delay_test_status') {
      const d = deferred();
      polls.push({ args, d });
      return d.promise;
    }
    if (command === 'cancel_delay_test') {
      cancelled.push(args);
      return null;
    }
    throw new Error(`unexpected ${command}`);
  };
  const ends = [];
  const startsSeen = [];
  const client = createDelayBatchClient({
    invoke,
    hooks: { onStart: (meta) => startsSeen.push(meta.id), onEnd: (state) => ends.push(state) },
  });
  const first = client.start(['a'], ['G1']);
  await settle();
  const second = client.start(['b'], ['G2']);
  await settle();
  assert.equal(starts.length, 1);
  assert.equal(startsSeen.length, 0);
  starts[0].d.resolve({ id: 11, total: 1 });
  assert.equal(await first, 'superseded');
  await settle();
  assert.deepEqual(cancelled, [{ id: 11 }]);
  assert.equal(starts.length, 2);
  assert.deepEqual(starts[1].args, { nodes: ['b'] });
  starts[1].d.resolve({ id: 12, total: 1 });
  await settle();
  assert.deepEqual(startsSeen, [12]);
  assert.equal(polls.length, 1);
  assert.deepEqual(polls[0].args, { id: 12, cursor: 0 });
  polls[0].d.resolve({ id: 12, state: 'completed', total: 1, done: 1, results: [{ name: 'b', delay: 9 }], nextCursor: 1 });
  assert.equal(await second, 'completed');
  assert.deepEqual(ends, ['completed']);
  assert.equal(client.isActive(), false);
});

test('batch client surfaces poll errors and ignores events when idle', async () => {
  const calls = [];
  const errors = [];
  const ends = [];
  const invoke = async (command) => {
    calls.push(command);
    if (command === 'start_delay_test') return { id: 3, total: 1 };
    throw new Error('bridge down');
  };
  const client = createDelayBatchClient({
    invoke,
    hooks: { onError: (error) => errors.push(String(error.message)), onEnd: (state) => ends.push(state) },
  });
  client.onEvent();
  assert.deepEqual(calls, []);
  assert.equal(await client.start([], ['G']), 'completed');
  assert.deepEqual(calls, []);
  assert.equal(await client.start(['a'], ['G']), 'superseded');
  assert.deepEqual(errors, ['bridge down']);
  assert.deepEqual(ends, ['superseded']);
});

test('invalidate cancels the core batch and late results cannot pollute a new batch', async () => {
  const calls = [];
  const polls = [];
  let nextId = 0;
  const invoke = async (command, args) => {
    calls.push({ command, args });
    if (command === 'start_delay_test') return { id: ++nextId, total: 1 };
    if (command === 'cancel_delay_test') return null;
    if (command === 'delay_test_status') {
      const d = deferred();
      polls.push({ args, d });
      return d.promise;
    }
    throw new Error(`unexpected ${command}`);
  };
  const progress = [];
  const ends = [];
  const client = createDelayBatchClient({
    invoke,
    hooks: {
      onProgress: (results) => progress.push(results.map((result) => result.name)),
      onEnd: (state) => ends.push(state),
    },
  });
  const first = client.start(['a'], ['G1']);
  await settle();
  assert.equal(polls.length, 1);
  client.invalidate();
  assert.equal(await first, 'superseded');
  assert.deepEqual(ends, ['superseded']);
  assert.deepEqual(calls.at(-1), { command: 'cancel_delay_test', args: { id: 1 } });
  const second = client.start(['a'], ['G2']);
  await settle();
  assert.equal(polls.length, 2);
  assert.deepEqual(polls[1].args, { id: 2, cursor: 0 });
  polls[0].d.resolve({ id: 1, state: 'completed', total: 1, done: 1, results: [{ name: 'a', delay: 99 }], nextCursor: 1 });
  await settle();
  assert.deepEqual(progress, []);
  assert.deepEqual(ends, ['superseded']);
  assert.equal(client.isPending('a'), true);
  client.onEvent();
  assert.equal(polls.length, 2);
  polls[1].d.resolve({ id: 2, state: 'running', total: 1, done: 0, results: [], nextCursor: 0 });
  await settle();
  assert.equal(polls.length, 3);
  polls[2].d.resolve({ id: 2, state: 'completed', total: 1, done: 1, results: [{ name: 'a', delay: 7 }], nextCursor: 1 });
  assert.equal(await second, 'completed');
  assert.deepEqual(progress, [['a']]);
  assert.deepEqual(ends, ['superseded', 'completed']);
  assert.equal(client.isActive(), false);
});

test('invalidate while a start invocation is pending cancels the late core batch', async () => {
  const calls = [];
  const gate = deferred();
  let polls = 0;
  const invoke = async (command, args) => {
    calls.push({ command, args });
    if (command === 'start_delay_test') return gate.promise;
    if (command === 'cancel_delay_test') return null;
    if (command === 'delay_test_status') {
      polls += 1;
      return { id: 9, state: 'completed', total: 1, done: 1, results: [], nextCursor: 0 };
    }
    throw new Error(`unexpected ${command}`);
  };
  const starts = [];
  const ends = [];
  const client = createDelayBatchClient({
    invoke,
    hooks: { onStart: (meta) => starts.push(meta.id), onEnd: (state) => ends.push(state) },
  });
  const first = client.start(['a'], ['G']);
  await settle();
  client.invalidate();
  gate.resolve({ id: 9, total: 1 });
  assert.equal(await first, 'superseded');
  await settle();
  assert.deepEqual(calls.map((call) => call.command), ['start_delay_test', 'cancel_delay_test']);
  assert.deepEqual(calls[1].args, { id: 9 });
  assert.equal(starts.length, 0);
  assert.equal(polls, 0);
  assert.deepEqual(ends, []);
  assert.equal(client.isActive(), false);
});
