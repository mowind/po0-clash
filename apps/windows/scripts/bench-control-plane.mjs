import { performance } from 'node:perf_hooks';
import { proxy, subscribe } from 'valtio';
import { applyDelays, createDelayBatchClient } from '../src/lib/delay-batch.ts';
import { createChangeSync } from '../src/lib/change-sync.ts';
import { deepEqual } from '../src/lib/equality.ts';

const GROUP_COUNT = 20;
const CONCURRENCY = 6;
const SIZES = [100, 500, 1000, 2000, 4000];
const RUNS = 5;

function makeGroups(n) {
  const groups = [];
  const per = Math.ceil(n / GROUP_COUNT);
  let id = 0;
  for (let g = 0; g < GROUP_COUNT && id < n; g++) {
    const nodes = [];
    for (let i = 0; i < per && id < n; i++, id++) nodes.push({ name: `n${id}`, kind: 'Shadowsocks', delay: null });
    groups.push({ name: `G${g}`, kind: 'Selector', selectable: true, now: nodes[0]?.name ?? null, nodes, icon: null });
  }
  return groups;
}

function median(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0 ? (sorted[middle - 1] + sorted[middle]) / 2 : sorted[middle];
}

function summarize(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const count = sorted.length;
  const mean = sorted.reduce((sum, value) => sum + value, 0) / count;
  const variance = count > 1 ? sorted.reduce((sum, value) => sum + (value - mean) ** 2, 0) / (count - 1) : 0;
  return { count, mean, std: Math.sqrt(variance), p50: median(samples), p95: sorted[Math.min(count - 1, Math.ceil(count * 0.95) - 1)] };
}

function timeRuns(fn, runs) {
  fn();
  const samples = [];
  let out;
  for (let i = 0; i < runs; i++) {
    const start = performance.now();
    out = fn();
    samples.push(performance.now() - start);
  }
  const stats = summarize(samples);
  return { ms: stats.p50, stats, samples, out };
}

function runLegacy(n) {
  let groups = makeGroups(n);
  const delays = new Map();
  let assignments = 0;
  const start = performance.now();
  for (let i = 0; i < n; i++) {
    delays.set(`n${i}`, (i % 300) + 1);
    groups = groups.map((group) => ({
      ...group,
      nodes: group.nodes.map((node) => ({ ...node, delay: delays.get(node.name) ?? node.delay ?? null })),
    }));
    assignments += 1;
  }
  const ms = performance.now() - start;
  return { ms, assignments, groups };
}

function runApply(n, batchSize) {
  let groups = makeGroups(n);
  const delays = new Map();
  let assignments = 0;
  const commits = Math.ceil(n / batchSize);
  let index = 0;
  const start = performance.now();
  for (let commit = 0; commit < commits; commit++) {
    const end = Math.min(n, index + batchSize);
    for (; index < end; index++) delays.set(`n${index}`, (index % 300) + 1);
    const next = applyDelays(groups, delays);
    if (next !== groups) {
      groups = next;
      assignments += 1;
    }
  }
  const ms = performance.now() - start;
  return { ms, assignments, groups };
}

function runSingleApply(n) {
  const groups = makeGroups(n);
  const delays = new Map();
  for (let i = 0; i < n; i++) delays.set(`n${i}`, (i % 300) + 1);
  const start = performance.now();
  const next = applyDelays(groups, delays);
  return { ms: performance.now() - start, same: next === groups };
}

function verifyValtioNotifications() {
  const state = proxy({ groups: makeGroups(10) });
  let notifications = 0;
  const unsubscribe = subscribe(state, () => { notifications += 1; }, true);
  const delays = new Map();
  let assignments = 0;
  for (let i = 0; i < 10; i++) {
    delays.set(`n${i}`, i + 1);
    const next = applyDelays(state.groups, delays);
    if (next !== state.groups) {
      state.groups = next;
      assignments += 1;
    }
  }
  unsubscribe();
  return { assignments, notifications };
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

async function runBatchClientMock(n) {
  const state = proxy({ groups: makeGroups(n) });
  let notifications = 0;
  const unsubscribe = subscribe(state, () => { notifications += 1; }, true);
  const delays = new Map();
  let assignments = 0;
  const commits = [];
  let index = 0;
  while (index < n) {
    const results = [];
    for (let k = 0; k < CONCURRENCY && index < n; k++, index++) {
      results.push({ name: `n${index}`, delay: (index % 300) + 1 });
    }
    commits.push(results);
  }
  const calls = { start: 0, status: 0 };
  let commitIndex = 0;
  let finished = false;
  const invoke = async (command) => {
    if (command === 'start_delay_test') {
      calls.start += 1;
      return { id: 1, total: n };
    }
    if (command === 'delay_test_status') {
      calls.status += 1;
      const results = commits[commitIndex] ?? [];
      const terminal = commitIndex === commits.length - 1;
      const snapshot = {
        id: 1,
        state: terminal ? 'completed' : 'running',
        total: n,
        done: Math.min(n, (commitIndex + 1) * CONCURRENCY),
        results,
        nextCursor: commitIndex + 1,
      };
      commitIndex += 1;
      return snapshot;
    }
    throw new Error(`unexpected ${command}`);
  };
  const client = createDelayBatchClient({
    invoke,
    hooks: {
      onProgress(results) {
        for (const result of results) delays.set(result.name, result.delay);
        if (results.length) {
          const next = applyDelays(state.groups, delays);
          if (next !== state.groups) {
            state.groups = next;
            assignments += 1;
          }
        }
      },
      onEnd() { finished = true; },
    },
  });
  const start = performance.now();
  const result = client.start(Array.from({ length: n }, (_, i) => `n${i}`), ['G0']);
  await settle();
  while (!finished) {
    client.onEvent();
    await settle();
  }
  const stateResult = await result;
  const ms = performance.now() - start;
  unsubscribe();
  return { calls, assignments, notifications, commits: commits.length, stateResult, ms };
}

async function runLegacyBatchMock(n) {
  const state = proxy({ groups: makeGroups(n) });
  let notifications = 0;
  const unsubscribe = subscribe(state, () => { notifications += 1; }, true);
  const delays = new Map();
  const calls = { test_node_delay: 0, status: 0, groups: 0, exit_ip: 0 };
  const status = { engine: { state: 'running' }, currentNode: 'n0', mode: 'rule', profileId: 'p1', routeMode: 'systemProxy' };
  const invoke = async (command) => {
    await new Promise((resolve) => setImmediate(resolve));
    calls[command] += 1;
    if (command === 'test_node_delay') return 50;
    if (command === 'status') return status;
    if (command === 'groups') return [];
    return null;
  };
  const onCoreChange = createLegacyCoreChangeSim(invoke, status);
  const queue = Array.from({ length: n }, (_, i) => `n${i}`);
  const worker = async () => {
    while (queue.length) {
      const name = queue.shift();
      const delay = await invoke('test_node_delay');
      delays.set(name, delay);
      state.groups = state.groups.map((group) => ({
        ...group,
        nodes: group.nodes.map((node) => ({ ...node, delay: delays.get(node.name) ?? node.delay ?? null })),
      }));
      void onCoreChange('status');
    }
  };
  await Promise.all(Array.from({ length: CONCURRENCY }, worker));
  await settle();
  unsubscribe();
  return { calls, notifications };
}

async function runLegacySelectBurst() {
  const calls = { status: 0, groups: 0, exit_ip: 0 };
  const status = { engine: { state: 'running' }, currentNode: 'n1', mode: 'rule', profileId: 'p1', routeMode: 'systemProxy' };
  const invoke = async (command) => {
    calls[command] += 1;
    if (command === 'status') return status;
    if (command === 'groups') return [];
    return null;
  };
  const onCoreChange = createLegacyCoreChangeSim(invoke, status);
  onCoreChange('status');
  onCoreChange('groups');
  await new Promise((resolve) => setTimeout(resolve, 10));
  return calls;
}

function createLegacyCoreChangeSim(invoke, status) {
  let routeKey = '';
  async function refreshStatus() {
    await invoke('status');
    const key = [status.engine.state, status.currentNode, status.mode, status.profileId, status.routeMode].join('|');
    if (key === routeKey) return;
    routeKey = key;
    await invoke('groups');
    await invoke('exit_ip');
  }
  return (payload) => {
    if (payload === 'status') return refreshStatus();
    const pending = invoke(payload);
    if (payload === 'groups') refreshStatus();
    return pending;
  };
}

async function runNewSelectBurst() {
  const calls = { status: 0, groups: 0, exitIp: 0 };
  const sync = createChangeSync({
    load: {
      async status() { calls.status += 1; return { routeChanged: true, exitIp: true }; },
      async groups() { calls.groups += 1; },
      async profiles() {},
      async whitelist() {},
      async exitIp() { calls.exitIp += 1; },
    },
    isHidden: () => false,
    onError: () => {},
    delayMs: 0,
  });
  sync.notify(['status', 'groups']);
  for (let i = 0; i < 200 && sync.pending(); i++) await new Promise((resolve) => setTimeout(resolve, 2));
  return calls;
}

function runWhitelistNotifications(events, identical) {
  const state = proxy({ whitelist: { enabled: true, entries: [{ id: 1, host: 'example.com', kind: 'Po0' }] } });
  let notifications = 0;
  const unsubscribe = subscribe(state, () => { notifications += 1; }, true);
  for (let i = 0; i < events; i++) {
    const next = identical ? { enabled: true, entries: [{ id: 1, host: 'example.com', kind: 'Po0' }] } : { enabled: true, entries: [{ id: i + 1, host: `h${i}.example`, kind: 'Po0' }] };
    if (!deepEqual(state.whitelist, next)) state.whitelist = next;
  }
  unsubscribe();
  return notifications;
}

const results = [];
runLegacy(100);
for (const n of SIZES) {
  const legacy = timeRuns(() => runLegacy(n), RUNS);
  const perWave = timeRuns(() => runApply(n, CONCURRENCY), RUNS);
  const perResult = timeRuns(() => runApply(n, 1), RUNS);
  const single = timeRuns(() => runSingleApply(n), RUNS);
  const mock = await runBatchClientMock(n);
  results.push({ n, legacy, perWave, perResult, single, mock });
}

const valtioCheck = verifyValtioNotifications();
const legacyMock = await runLegacyBatchMock(100);
const oldBurst = await runLegacySelectBurst();
const newBurst = await runNewSelectBurst();
const whitelistSame = runWhitelistNotifications(5, true);
const whitelistChanged = runWhitelistNotifications(3, false);

const row = (cells) => `| ${cells.join(' | ')} |`;
console.log('### P1 delay state update (plain state; assignments = synchronous Valtio notifications; local microbenchmark, Node ' + process.version + ')');
console.log(row(['nodes', 'legacy p50 ms', 'legacy updates', 'new 6/commit p50 ms', 'new 6/commit updates', 'new 1/commit p50 ms', 'new 1/commit updates', 'single apply p50 ms']));
console.log(row(['---', '---', '---', '---', '---', '---', '---', '---']));
for (const r of results) {
  console.log(row([
    r.n,
    r.legacy.ms.toFixed(2),
    r.legacy.out.assignments,
    r.perWave.ms.toFixed(2),
    r.perWave.out.assignments,
    r.perResult.ms.toFixed(2),
    r.perResult.out.assignments,
    r.single.ms.toFixed(3),
  ]));
}
console.log('');
console.log('### P1 timing spread (ms; one warm-up + ' + RUNS + ' measured runs; std = sample standard deviation, p95 = nearest-rank)');
console.log(row(['nodes', 'metric', 'count', 'p50', 'mean', 'std', 'p95', 'samples']));
console.log(row(['---', '---', '---', '---', '---', '---', '---', '---']));
for (const r of results) {
  for (const [metric, result] of [['legacy', r.legacy], ['new 6/commit', r.perWave], ['new 1/commit', r.perResult], ['single apply', r.single]]) {
    console.log(row([
      r.n,
      metric,
      result.stats.count,
      result.stats.p50.toFixed(3),
      result.stats.mean.toFixed(3),
      result.stats.std.toFixed(3),
      result.stats.p95.toFixed(3),
      JSON.stringify(result.samples.map((value) => Number(value.toFixed(3)))),
    ]));
  }
}
console.log(`Valtio subscribe check: assignments=${valtioCheck.assignments}, notifications=${valtioCheck.notifications}`);
console.log('');
console.log('### P1 batch client mock (6 concurrent results per commit; mock IPC, Node ' + process.version + ')');
console.log(row(['nodes', 'start calls', 'status poll calls', 'groups commits', 'notifications', 'result', 'client ms']));
console.log(row(['---', '---', '---', '---', '---', '---', '---']));
for (const r of results) {
  console.log(row([r.n, r.mock.calls.start, r.mock.calls.status, r.mock.commits, r.mock.notifications, r.mock.stateResult, r.mock.ms.toFixed(2)]));
}
console.log('legacy N=100 mock: ' + JSON.stringify(legacyMock));
console.log('');
console.log('### P3-A select-node burst (core emits [Status, Groups])');
console.log('legacy calls: ' + JSON.stringify(oldBurst));
console.log('new calls:    ' + JSON.stringify(newBurst));
console.log('');
console.log('### P4-A whitelist unchanged notifications');
console.log(`identical events (5): new=${whitelistSame}; changed events (3): new=${whitelistChanged}`);
