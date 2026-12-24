import { proxy } from 'valtio';
import { frontendReady, invoke, listen } from '../ipc';
import { setLanguage, t } from '../lib/i18n.js';
import { pollVisible } from '../lib/poll-visible';
import { deepEqual } from '../lib/equality';
import { adoptDelays, applyDelays, createDelayBatchClient, withDelays } from '../lib/delay-batch';
import type { DelayBatchClient, DelayBatchMeta } from '../lib/delay-batch';
import { createChangeSync } from '../lib/change-sync';
import type { ChangeKind, ChangeSync, LoadContext, StatusEffect } from '../lib/change-sync';
import { changeEffect } from '../lib/change-effects';

type Traffic = { up: number; down: number };
type ConnectionTotals = { uploadTotal: number; downloadTotal: number; activeCount: number };
type TrafficOverview = ConnectionTotals & { history: Traffic[]; memory: number; requestCount: number };

export type PageId = 'home' | 'proxies' | 'profiles' | 'connections' | 'rules' | 'logs' | 'whitelist' | 'settings';

const PAGES: PageId[] = ['home', 'proxies', 'profiles', 'connections', 'rules', 'logs', 'whitelist', 'settings'];
// The macOS shell still names pages as its launch arguments always have.
const LEGACY_PAGES: Record<string, PageId> = { dashboard: 'home', activity: 'connections', tools: 'settings' };

export const app = proxy({
  version: '',
  language: 'en',
  page: 'home' as PageId,
  status: null as any,
  connectedAt: null as number | null,
  profiles: [] as any[],
  groups: [] as any[],
  whitelist: { enabled: false, entries: [] as any[] },
  traffic: { up: 0, down: 0 },
  history: [] as Traffic[],
  memory: 0,
  totals: null as ConnectionTotals | null,
  requestCount: 0,
  lan: null as any,
  exitIp: null as any,
  exitIpLoading: false,
  busy: {} as Record<string, boolean>,
  delayPendingRevision: 0,
  notices: [] as { id: number; kind: 'error' | 'info' | 'success'; title: string; detail: string }[],
});

/** `t()` reads a module-level table, so a language change re-keys the tree (see main.tsx) to redraw every string. */
export function applyLanguage(code: string) {
  setLanguage(code);
  app.language = code;
}

let noticeId = 0;

export function notify(title: unknown, detail = '', kind: 'error' | 'info' | 'success' = 'error') {
  app.notices.push({ id: ++noticeId, kind, title: String(title), detail });
}

function notifyShellError(payload: unknown) {
  const message = payload as { type?: unknown; count?: unknown } | null;
  if (message?.type === 'shellErrorsDropped' && typeof message.count === 'number') {
    notify(t('shell.errorsDropped', { count: message.count }));
    return;
  }
  notify(payload);
}

export const dismissNotice = (id: number) => {
  app.notices = app.notices.filter((notice) => notice.id !== id);
};

export async function act<T = any>(key: string, command: string, args?: Record<string, unknown>): Promise<T | undefined> {
  app.busy[key] = true;
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    notify(e);
    return undefined;
  } finally {
    delete app.busy[key];
  }
}

export const isRunning = (status: any) => status?.engine.state === 'running';

// The groups the core reports after a test come back without delays, so the last results are kept here.
const delays = new Map<string, number>();
let delayEpoch = 0;

/** A group listed as a node has no delay of its own, so it shows the delay of the node it currently routes to. */
export function resolvedDelay(node: { name: string; delay?: number | null }, groups: readonly any[] = app.groups) {
  let { name, delay } = node;
  const seen = new Set<string>();
  while (delay == null && !seen.has(name)) {
    seen.add(name);
    const group = groups.find((g) => g.name === name);
    if (!group?.now) break;
    name = group.now;
    delay = group.nodes.find((n: any) => n.name === name)?.delay;
  }
  return delay ?? null;
}

export const rankDelay = (delay: number | null) => (delay ? delay : delay === 0 ? 1e9 : 1e8);

let batchBasis: string | null | undefined;
let delayClient: DelayBatchClient;

function delayBasis() {
  const s = app.status;
  return [s?.profileId ?? '', s?.sessionGeneration ?? '', s?.configGeneration ?? ''].join('|');
}

const delayHooks = {
  onStart(meta: DelayBatchMeta) {
    batchBasis = (meta.context as string | null | undefined) ?? null;
    for (const owner of meta.owners) app.busy[`delay:${owner}`] = true;
  },
  onPendingChange() {
    app.delayPendingRevision++;
  },
  onProgress(results: { name: string; delay: number }[]) {
    if (delayBasis() !== batchBasis || !isRunning(app.status)) {
      delayClient.invalidate();
      return;
    }
    for (const result of results) delays.set(result.name, result.delay);
    if (results.length) {
      const next = applyDelays(app.groups, delays);
      if (next !== app.groups) app.groups = next;
    }
  },
  onEnd(_state: string, meta: DelayBatchMeta) {
    for (const owner of meta.owners) {
      if (app.busy[`delay:${owner}`]) delete app.busy[`delay:${owner}`];
    }
    batchBasis = undefined;
  },
  onError(error: unknown) {
    notify(error);
  },
};

delayClient = createDelayBatchClient({ invoke, hooks: delayHooks });

export function isTestingNode(name: string, busy: Record<string, boolean> = app.busy) {
  return !!busy[`node:${name}`] || delayClient.isPending(name);
}

async function startDelayBatch(nodes: string[], owners: string[]) {
  const basis = delayBasis();
  try {
    await delayClient.start(nodes, owners, basis);
  } catch (error) {
    notify(error);
  }
}

export async function testDelay(name: string) {
  const group = app.groups.find((g) => g.name === name);
  const targets = (group?.nodes ?? [])
    .map((node: any) => node.name as string)
    .filter((nodeName: string) => !app.busy[`node:${nodeName}`]);
  if (app.busy[`delay:${name}`] || targets.length === 0) return;
  await startDelayBatch(targets, [name]);
}

export async function testAllDelays() {
  const owners: string[] = [];
  const nodes: string[] = [];
  const seen = new Set<string>();
  for (const group of app.groups) {
    const targets = group.nodes
      .map((node: any) => node.name as string)
      .filter((nodeName: string) => !app.busy[`node:${nodeName}`]);
    if (!targets.length) continue;
    owners.push(group.name);
    for (const nodeName of targets) {
      if (seen.has(nodeName)) continue;
      seen.add(nodeName);
      nodes.push(nodeName);
    }
  }
  if (!nodes.length) return;
  await startDelayBatch(nodes, owners);
}

export async function testNode(name: string) {
  if (isTestingNode(name)) return;
  const basis = delayBasis();
  const epoch = delayEpoch;
  const delay = await act<number>(`node:${name}`, 'test_node_delay', { node: name });
  if (delay === undefined) return;
  if (epoch !== delayEpoch || delayBasis() !== basis || !isRunning(app.status)) return;
  delays.set(name, delay);
  const next = applyDelays(app.groups, delays);
  if (next !== app.groups) app.groups = next;
}

export async function cancelDelay() {
  await delayClient.cancel();
}

export function invalidateDelayCache() {
  delayEpoch++;
  delays.clear();
  delayClient.invalidate();
}

let exitIpTimer: any = null;
let exitIpAttempt = 0;
let exitIpRetryPending: number | null = null;

function prepareExitIp(attempt: number) {
  if (exitIpTimer != null) {
    clearTimeout(exitIpTimer);
    exitIpTimer = null;
  }
  exitIpRetryPending = null;
  exitIpAttempt = attempt;
  if (!app.exitIpLoading) app.exitIpLoading = true;
  if (app.exitIp !== null) app.exitIp = null;
}

function clearExitIp() {
  if (exitIpTimer != null) {
    clearTimeout(exitIpTimer);
    exitIpTimer = null;
  }
  exitIpRetryPending = null;
  exitIpAttempt = 0;
  if (app.exitIpLoading) app.exitIpLoading = false;
  if (app.exitIp !== null) app.exitIp = null;
}

const idle = { traffic: { up: 0, down: 0 }, history: [], memory: 0, totals: null, requestCount: 0 };

let routeKey = '';
let routeRevision = 0;

async function loadStatus(ctx: LoadContext): Promise<StatusEffect | void> {
  const status = await invoke('status');
  if (ctx.stale()) return;
  const previous = app.status;
  const previousSession = previous?.sessionGeneration;
  const previousConfig = previous?.configGeneration;
  const previousNetwork = previous?.networkGeneration;
  if (!deepEqual(app.status, status)) app.status = status;
  const s = app.status;
  if (!s) return;
  const engine = s.engine.state;
  const sessionChanged = previous != null && previousSession !== s.sessionGeneration;
  const configChanged = previous != null && previousConfig !== s.configGeneration;
  const networkChanged = previous != null && previousNetwork !== s.networkGeneration;
  if (engine !== 'running') {
    if (app.connectedAt !== null) app.connectedAt = null;
    if (app.history.length || app.totals) Object.assign(app, idle);
  } else if (app.connectedAt == null) {
    app.connectedAt = Date.now();
  } else if (sessionChanged) {
    app.connectedAt = Date.now();
  }
  if (sessionChanged && engine === 'running' && (app.history.length || app.totals)) {
    Object.assign(app, idle);
  }
  if (engine !== 'running' || (delayClient.isActive() && batchBasis !== delayBasis()) || sessionChanged || configChanged) {
    invalidateDelayCache();
  }
  const key = [engine, s.currentNode, s.mode, s.profileId, s.routeMode, s.sessionGeneration].join('|');
  const routeChanged = key !== routeKey || configChanged;
  if (routeChanged) {
    routeKey = key;
    routeRevision++;
    const exitIp = engine === 'running' || engine === 'stopped';
    if (exitIp) prepareExitIp(0);
    else clearExitIp();
    return { routeChanged: true, exitIp };
  }
  if (networkChanged) {
    routeRevision++;
    const exitIp = engine === 'running' || engine === 'stopped';
    if (exitIp) prepareExitIp(0);
    else clearExitIp();
    return { invalidateExitIp: true, exitIp };
  }
}

async function loadGroups(ctx: LoadContext) {
  if (app.status?.engine.state !== 'running') invalidateDelayCache();
  const groups = await invoke<any[]>('groups');
  if (ctx.stale()) return;
  adoptDelays(groups, delays);
  const next = withDelays(groups, delays);
  if (!deepEqual(app.groups, next)) app.groups = next;
}

async function loadProfiles(ctx: LoadContext) {
  const profiles = await invoke<any[]>('profiles');
  if (ctx.stale()) return;
  if (!deepEqual(app.profiles, profiles)) app.profiles = profiles;
}

async function loadWhitelist(ctx: LoadContext) {
  const whitelist = await invoke('whitelist');
  if (ctx.stale()) return;
  if (!deepEqual(app.whitelist, whitelist)) app.whitelist = whitelist;
}

async function loadExitIp(ctx: LoadContext) {
  const revision = routeRevision;
  let result = null;
  try {
    result = await invoke('exit_ip');
  } catch {
    result = null;
  }
  if (ctx.stale() || revision !== routeRevision) return;
  if (!deepEqual(app.exitIp, result)) app.exitIp = result;
  if (app.exitIpLoading) app.exitIpLoading = false;
  if (!result && exitIpAttempt < 3 && app.status?.engine.state === 'running') {
    const next = exitIpAttempt + 1;
    if (document.hidden) {
      exitIpRetryPending = next;
    } else {
      exitIpTimer = setTimeout(() => {
        exitIpTimer = null;
        if (document.hidden) {
          exitIpRetryPending = next;
          return;
        }
        void refreshExitIp(next);
      }, 3000);
    }
  }
}

let sync: ChangeSync;
sync = createChangeSync({
  load: {
    status: loadStatus,
    groups: loadGroups,
    profiles: loadProfiles,
    whitelist: loadWhitelist,
    exitIp: loadExitIp,
  },
  isHidden: () => document.hidden,
  onError: (_resource, error) => notify(error),
});

// Right after a start the engine may still be loading its nodes, so a failed lookup is retried a few times.
export async function refreshExitIp(attempt = 0) {
  prepareExitIp(attempt);
  await sync.refresh('exitIp');
}

export function refresh(kind: ChangeKind) {
  return sync.refresh(kind);
}

async function refreshStatus() {
  await sync.refresh('status');
}

async function pollTraffic() {
  if (!isRunning(app.status)) return;
  const revision = routeRevision;
  const { history, memory, requestCount, ...totals } = await invoke<TrafficOverview>('traffic_overview');
  if (document.hidden || revision !== routeRevision || !isRunning(app.status)) return;
  const last = app.history;
  if (history.length !== last.length || history.some(({ up, down }, i) => up !== last[i].up || down !== last[i].down)) {
    app.history = history;
    app.traffic = history.at(-1) ?? idle.traffic;
  }
  if (app.memory !== memory) app.memory = memory;
  if (app.requestCount !== requestCount) app.requestCount = requestCount;
  if (totals.uploadTotal !== app.totals?.uploadTotal || totals.downloadTotal !== app.totals?.downloadTotal ||
      totals.activeCount !== app.totals?.activeCount) {
    app.totals = totals;
  }
}

async function pollLan() {
  const lan = await invoke('intranet_ip').catch(() => null);
  if (!document.hidden && !deepEqual(app.lan, lan)) app.lan = lan;
}

function explainLaunch(notice: any) {
  if (!notice) return;
  if (notice.cleared && notice.profileName) {
    const profile = app.profiles.find((p) => p.name === notice.profileName);
    const name = profile?.kind === 'links' ? t('profiles.links') : notice.profileName;
    notify(t('launch.crashed'), t('launch.cleared', { name }), 'info');
  } else {
    notify(t('launch.unfinished'), t('launch.skipped'), 'info');
  }
}

export async function toggleEngine() {
  const state = app.status?.engine.state;
  if (state === 'starting') return;
  await act('engine', state === 'running' ? 'stop' : 'start');
}

export const setMode = (mode: string) => act('mode', 'set_mode', { mode });
export const setRouteMode = (routeMode: string) => act('route', 'set_route_mode', { routeMode });

export async function toggleRoute(routeMode: string, enabled: boolean) {
  if (app.busy.route || app.busy.engine) return;
  app.busy.route = true;
  try {
    if (!enabled) {
      if (isRunning(app.status) && app.status.routeMode === routeMode) await toggleEngine();
      return;
    }
    await invoke('set_route_mode', { routeMode });
    await refreshStatus();
    if (app.status?.routeMode === routeMode && !isRunning(app.status)) await toggleEngine();
  } catch (error) {
    notify(error);
  } finally {
    delete app.busy.route;
  }
}

function handleChange(payload: unknown) {
  const effect = changeEffect(payload);
  if (!effect) return;
  if (effect.clearDelays) invalidateDelayCache();
  if (effect.kinds.length) sync.notify(effect.kinds);
  if (effect.pollDelay && !document.hidden) delayClient.onEvent();
}

export async function init() {
  await listen('core-change', ({ payload }) => handleChange(payload));
  await listen('shell-error', ({ payload }) => notifyShellError(payload));
  await listen('navigate', ({ payload }) => {
    const page = LEGACY_PAGES[payload] ?? payload;
    if (PAGES.includes(page)) app.page = page;
  });
  document.addEventListener('visibilitychange', () => {
    const hidden = document.hidden;
    sync.setHidden(hidden);
    if (!hidden) {
      if (delayClient.isActive()) delayClient.onEvent();
      const retry = exitIpRetryPending;
      if (retry != null) {
        void refreshStatus().then(() => {
          if (document.hidden || exitIpRetryPending !== retry) return;
          exitIpRetryPending = null;
          void refreshExitIp(retry);
        });
      }
    }
  });
  sync.setHidden(document.hidden);
  await frontendReady();
  await Promise.all([refreshStatus(), refresh('profiles'), refresh('whitelist')]);
  explainLaunch(await invoke('launch_notice'));
  pollVisible(pollTraffic);
  pollVisible(pollLan, 10_000);
}
