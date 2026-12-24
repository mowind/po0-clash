export type ChangeKind = 'status' | 'groups' | 'profiles' | 'whitelist';
export type SyncResource = ChangeKind | 'exitIp';

export interface LoadContext {
  seq: number;
  stale: () => boolean;
}

export interface StatusEffect {
  routeChanged?: boolean;
  exitIp?: boolean;
  invalidateExitIp?: boolean;
}

export interface ChangeSyncOptions {
  load: {
    status: (ctx: LoadContext) => Promise<StatusEffect | void>;
    groups: (ctx: LoadContext) => Promise<void>;
    profiles: (ctx: LoadContext) => Promise<void>;
    whitelist: (ctx: LoadContext) => Promise<void>;
    exitIp: (ctx: LoadContext) => Promise<void>;
  };
  isHidden: () => boolean;
  onError: (resource: SyncResource, error: unknown) => void;
  schedule?: (fn: () => void, ms: number) => any;
  cancel?: (handle: any) => void;
  delayMs?: number;
}

export interface ChangeSync {
  notify(kinds: ChangeKind | ChangeKind[]): void;
  refresh(resource: SyncResource): Promise<void>;
  setHidden(hidden: boolean): void;
  pending(): boolean;
}

const RESOURCES: ChangeKind[] = ['status', 'groups', 'profiles', 'whitelist'];
const NON_STATUS: ChangeKind[] = ['groups', 'profiles', 'whitelist'];

export function createChangeSync(options: ChangeSyncOptions): ChangeSync {
  const delayMs = options.delayMs ?? 20;
  const schedule = options.schedule ?? ((fn, ms) => setTimeout(fn, ms));
  const cancel = options.cancel ?? ((handle) => clearTimeout(handle));
  const dirty: Record<ChangeKind, number> = { status: 0, groups: 0, profiles: 0, whitelist: 0 };
  const forced: Record<ChangeKind, boolean> = { status: false, groups: false, profiles: false, whitelist: false };
  const inFlight: Record<ChangeKind, number> = { status: 0, groups: 0, profiles: 0, whitelist: 0 };
  const completed: Record<ChangeKind, number> = { status: 0, groups: 0, profiles: 0, whitelist: 0 };
  const waiters: Record<ChangeKind, { seq: number; resolve: () => void }[]> = { status: [], groups: [], profiles: [], whitelist: [] };
  let counter = 0;
  let draining = false;
  let timer: any = null;
  let timerDelay = 0;
  let hidden = options.isHidden();
  let exitEpoch = 0;
  let exitPending: { forced: boolean } | null = null;
  let exitActive: { epoch: number; forced: boolean } | null = null;
  let exitWaiters: (() => void)[] = [];

  function hasRunnable() {
    return RESOURCES.some((resource) => dirty[resource] > 0 && !inFlight[resource] && (!hidden || forced[resource]));
  }

  function scheduleDrain(ms: number) {
    if (timer != null) {
      if (ms >= timerDelay) return;
      cancel(timer);
      timer = null;
    }
    timerDelay = ms;
    timer = schedule(() => {
      timer = null;
      timerDelay = 0;
      void drain();
    }, ms);
  }

  function requestAt(resource: ChangeKind, seq: number, force = false) {
    if (!force && (seq <= completed[resource] || inFlight[resource] >= seq || dirty[resource] >= seq)) return;
    if (seq > dirty[resource]) dirty[resource] = seq;
    if (force) forced[resource] = true;
    if (!draining && (force || !hidden)) scheduleDrain(force ? 0 : delayMs);
  }

  function resolveWaiters(resource: ChangeKind, seq: number) {
    const list = waiters[resource];
    if (!list.length) return;
    const remaining: { seq: number; resolve: () => void }[] = [];
    for (const waiter of list) {
      if (waiter.seq <= seq) waiter.resolve();
      else remaining.push(waiter);
    }
    waiters[resource] = remaining;
  }

  function resolveExitWaiters() {
    const list = exitWaiters;
    exitWaiters = [];
    for (const resolve of list) resolve();
  }

  function invalidateExit() {
    exitEpoch += 1;
    exitActive = null;
    exitPending = null;
    resolveExitWaiters();
  }

  function startExit(forced: boolean) {
    const epoch = ++exitEpoch;
    const entry = { epoch, forced };
    exitActive = entry;
    const ctx: LoadContext = { seq: ++counter, stale: () => epoch !== exitEpoch };
    let promise: Promise<void>;
    try {
      promise = Promise.resolve(options.load.exitIp(ctx));
    } catch (error) {
      promise = Promise.reject(error);
    }
    const settle = (failed: boolean, error?: unknown) => {
      if (exitActive === entry) exitActive = null;
      if (epoch !== exitEpoch) {
        pumpExit();
        return;
      }
      if (failed) options.onError('exitIp', error);
      if (!exitPending) resolveExitWaiters();
      pumpExit();
    };
    void promise.then(() => settle(false), (error) => settle(true, error));
  }

  function pumpExit() {
    if (exitActive || !exitPending) return;
    if (hidden && !exitPending.forced) return;
    const forced = exitPending.forced;
    exitPending = null;
    startExit(forced);
  }

  async function runResource(resource: ChangeKind, seq: number) {
    inFlight[resource] = seq;
    const ctx: LoadContext = { seq, stale: () => dirty[resource] > 0 };
    let effect: StatusEffect | void;
    let error: unknown;
    let failed = false;
    try {
      effect = await options.load[resource](ctx);
    } catch (caught) {
      failed = true;
      error = caught;
    }
    inFlight[resource] = 0;
    if (failed) options.onError(resource, error);
    if (dirty[resource] > 0) {
      if (waiters[resource].length) {
        forced[resource] = true;
        if (!draining) scheduleDrain(0);
      }
      return;
    }
    if (!failed) {
      completed[resource] = Math.max(completed[resource], seq);
      if (resource === 'status') {
        const statusEffect = effect as StatusEffect | undefined;
        if (statusEffect?.routeChanged || statusEffect?.invalidateExitIp) {
          invalidateExit();
          if (statusEffect.exitIp) exitPending = { forced: false };
        } else if (statusEffect?.exitIp) {
          exitPending = { forced: false };
        }
        if (statusEffect?.routeChanged) requestAt('groups', seq);
      }
    }
    resolveWaiters(resource, seq);
  }

  async function drain(): Promise<void> {
    if (draining) return;
    draining = true;
    try {
      while (true) {
        hidden = options.isHidden();
        if (dirty.status > 0 && !inFlight.status && (!hidden || forced.status)) {
          const seq = dirty.status;
          dirty.status = 0;
          forced.status = false;
          await runResource('status', seq);
          continue;
        }
        const tasks: Promise<void>[] = [];
        for (const resource of NON_STATUS) {
          if (dirty[resource] === 0 || inFlight[resource]) continue;
          if (hidden && !forced[resource]) continue;
          const seq = dirty[resource];
          dirty[resource] = 0;
          forced[resource] = false;
          tasks.push(runResource(resource, seq));
        }
        pumpExit();
        if (!tasks.length) break;
        await Promise.all(tasks);
      }
    } finally {
      draining = false;
      if (hasRunnable()) scheduleDrain(0);
    }
  }

  function notify(kinds: ChangeKind | ChangeKind[]) {
    const list = Array.isArray(kinds) ? kinds : [kinds];
    const seq = ++counter;
    for (const kind of list) requestAt(kind, seq);
  }

  function refresh(resource: SyncResource) {
    if (resource === 'exitIp') return refreshExit();
    const seq = ++counter;
    requestAt(resource, seq, true);
    return new Promise<void>((resolve) => {
      waiters[resource].push({ seq, resolve });
    });
  }

  function refreshExit() {
    return new Promise<void>((resolve) => {
      if (exitActive?.forced) {
        exitWaiters.push(resolve);
        return;
      }
      exitWaiters.push(resolve);
      if (exitActive) {
        exitEpoch += 1;
        exitPending = { forced: true };
        return;
      }
      exitPending = { forced: true };
      pumpExit();
    });
  }

  function setHidden(next: boolean) {
    hidden = next;
    if (!hidden) {
      if (hasRunnable()) scheduleDrain(0);
      pumpExit();
    }
  }

  function pending() {
    return draining || RESOURCES.some((resource) => dirty[resource] > 0 || inFlight[resource] > 0) || exitActive !== null || exitPending !== null;
  }

  return { notify, refresh, setHidden, pending };
}
