export interface DelayResult {
  name: string;
  delay: number;
  error?: string | null;
}

export interface DelayBatchMeta {
  id: number;
  total: number;
  nodes: string[];
  owners: string[];
  context?: unknown;
}

export interface DelayProgress {
  done: number;
  total: number;
}

export type DelayTestState = 'running' | 'completed' | 'cancelled' | 'superseded';

export interface DelayTestSnapshot {
  id: number;
  state: DelayTestState;
  total: number;
  done: number;
  results: DelayResult[];
  nextCursor: number;
}

export interface DelayBatchHooks {
  onStart?: (meta: DelayBatchMeta) => void;
  onProgress?: (results: DelayResult[], progress: DelayProgress, meta: DelayBatchMeta, terminal: boolean) => void;
  onPendingChange?: (pending: readonly string[]) => void;
  onEnd?: (state: DelayTestState, meta: DelayBatchMeta) => void;
  onError?: (error: unknown) => void;
}

export interface DelayBatchClient {
  start(nodes: string[], owners: string[], context?: unknown): Promise<DelayTestState>;
  cancel(): Promise<void>;
  invalidate(): void;
  onEvent(): void;
  isPending(name: string): boolean;
  isActive(): boolean;
  progress(): DelayProgress | null;
}

export function applyDelays<T extends { nodes: any[] }>(groups: T[], delays: Map<string, number>): T[] {
  let nextGroups: any[] | null = null;
  for (let groupIndex = 0; groupIndex < groups.length; groupIndex++) {
    const group = groups[groupIndex];
    let nextNodes: any[] | null = null;
    for (let nodeIndex = 0; nodeIndex < group.nodes.length; nodeIndex++) {
      const node = group.nodes[nodeIndex];
      const stored = delays.get(node.name);
      const current = node.delay ?? null;
      const desired = stored !== undefined ? stored : current;
      if (desired !== current) {
        if (!nextNodes) nextNodes = group.nodes.slice();
        nextNodes[nodeIndex] = { ...node, delay: desired };
      }
    }
    if (nextNodes) {
      if (!nextGroups) nextGroups = groups.slice();
      nextGroups[groupIndex] = { ...group, nodes: nextNodes };
    }
  }
  return (nextGroups ?? groups) as T[];
}

export function withDelays<T extends { nodes: any[] }>(groups: readonly T[], delays: Map<string, number>): T[] {
  return groups.map((group) => ({
    ...group,
    nodes: group.nodes.map((node: any) => ({ ...node, delay: delays.get(node.name) ?? node.delay ?? null })),
  }));
}

export function adoptDelays<T extends { nodes: any[] }>(groups: readonly T[], delays: Map<string, number>): void {
  for (const group of groups) {
    for (const node of group.nodes) {
      if (typeof node.delay === 'number') delays.set(node.name, node.delay);
    }
  }
}

function normalizeState(value: unknown): DelayTestState {
  const state = String(value ?? 'superseded').toLowerCase();
  if (state === 'running' || state === 'completed' || state === 'cancelled' || state === 'superseded') return state;
  if (state === 'canceled') return 'cancelled';
  return 'superseded';
}

function normalizeSnapshot(raw: any, fallback: { id: number; cursor: number; total: number }): DelayTestSnapshot {
  const results: DelayResult[] = Array.isArray(raw?.results)
    ? raw.results.map((item: any) => ({
        name: String(item?.name ?? ''),
        delay: typeof item?.delay === 'number' && Number.isFinite(item.delay) ? item.delay : 0,
        error: item?.error ?? null,
      }))
    : [];
  const nextCursorRaw = raw?.nextCursor ?? raw?.next_cursor;
  const nextCursor = typeof nextCursorRaw === 'number' && Number.isFinite(nextCursorRaw)
    ? nextCursorRaw
    : fallback.cursor + results.length;
  return {
    id: typeof raw?.id === 'number' && Number.isFinite(raw.id) ? raw.id : fallback.id,
    state: normalizeState(raw?.state),
    total: typeof raw?.total === 'number' && Number.isFinite(raw.total) ? raw.total : fallback.total,
    done: typeof raw?.done === 'number' && Number.isFinite(raw.done) ? raw.done : 0,
    results,
    nextCursor,
  };
}

interface ActiveBatch extends DelayBatchMeta {
  cursor: number;
  done: number;
  pending: Set<string>;
  resolve: (state: DelayTestState) => void;
  lastDone: number;
  polling: Promise<void> | null;
  again: boolean;
}

export function createDelayBatchClient(deps: {
  invoke: (command: string, args?: Record<string, unknown>) => Promise<any>;
  hooks?: DelayBatchHooks;
}): DelayBatchClient {
  const hooks = deps.hooks ?? {};
  let active: ActiveBatch | null = null;
  let generation = 0;
  let startChain: Promise<void> = Promise.resolve();

  function cancelCore(id: number) {
    if (!id) return;
    try {
      void Promise.resolve(deps.invoke('cancel_delay_test', { id })).catch(() => {});
    } catch {}
  }

  function finish(batch: ActiveBatch, state: DelayTestState) {
    if (active !== batch) return;
    active = null;
    const hadPending = batch.pending.size > 0;
    batch.pending.clear();
    if (hadPending) hooks.onPendingChange?.([]);
    hooks.onEnd?.(state, { id: batch.id, total: batch.total, nodes: batch.nodes, owners: batch.owners, context: batch.context });
    batch.resolve(state);
  }

  function poll(): Promise<void> {
    const batch = active;
    if (!batch) return Promise.resolve();
    if (batch.polling) {
      batch.again = true;
      return batch.polling;
    }
    const run = (async () => {
      await Promise.resolve();
      try {
        while (active === batch) {
          batch.again = false;
          let raw: any;
          try {
            raw = await deps.invoke('delay_test_status', { id: batch.id, cursor: batch.cursor });
          } catch (error) {
            if (active === batch) {
              hooks.onError?.(error);
              finish(batch, 'superseded');
            }
            return;
          }
          if (active !== batch) return;
          const snapshot = normalizeSnapshot(raw, batch);
          batch.cursor = snapshot.nextCursor;
          batch.done = snapshot.done;
          batch.total = snapshot.total;
          let pendingChanged = false;
          for (const result of snapshot.results) pendingChanged = batch.pending.delete(result.name) || pendingChanged;
          if (pendingChanged) hooks.onPendingChange?.([...batch.pending]);
          const terminal = snapshot.state !== 'running';
          const meta: DelayBatchMeta = { id: batch.id, total: batch.total, nodes: batch.nodes, owners: batch.owners, context: batch.context };
          if (snapshot.results.length || terminal || snapshot.done !== batch.lastDone) {
            batch.lastDone = snapshot.done;
            hooks.onProgress?.(snapshot.results, { done: snapshot.done, total: snapshot.total }, meta, terminal);
          }
          if (terminal) {
            finish(batch, snapshot.state);
            return;
          }
          if (!batch.again) return;
        }
      } finally {
        batch.polling = null;
        if (batch.again && active === batch) {
          batch.again = false;
          void poll();
        }
      }
    })();
    batch.polling = run;
    return run;
  }

  async function start(nodes: string[], owners: string[], context?: unknown): Promise<DelayTestState> {
    const myGeneration = ++generation;
    let release!: () => void;
    const turn = new Promise<void>((resolve) => { release = resolve; });
    const previous = startChain;
    startChain = previous.then(() => turn);
    await previous;
    let released = false;
    const releaseOnce = () => {
      if (released) return;
      released = true;
      release();
    };
    try {
      if (myGeneration !== generation) return 'superseded';
      if (active) finish(active, 'superseded');
      const unique: string[] = [];
      const seen = new Set<string>();
      for (const name of nodes) {
        if (seen.has(name)) continue;
        seen.add(name);
        unique.push(name);
      }
      if (!unique.length) return 'completed';
      const batch = await deps.invoke('start_delay_test', { nodes: unique });
      const id = typeof batch?.id === 'number' && Number.isFinite(batch.id) ? batch.id : 0;
      if (myGeneration !== generation) {
        cancelCore(id);
        return 'superseded';
      }
      if (active) finish(active, 'superseded');
      const total = typeof batch?.total === 'number' && Number.isFinite(batch.total) ? batch.total : unique.length;
      let resolveState!: (state: DelayTestState) => void;
      const result = new Promise<DelayTestState>((resolve) => { resolveState = resolve; });
      const meta: ActiveBatch = {
        id,
        total,
        nodes: unique,
        owners: [...owners],
        context,
        cursor: 0,
        done: 0,
        pending: new Set(unique),
        resolve: resolveState,
        lastDone: 0,
        polling: null,
        again: false,
      };
      active = meta;
      hooks.onStart?.({ id, total, nodes: unique, owners: [...owners], context });
      hooks.onPendingChange?.([...meta.pending]);
      void poll();
      releaseOnce();
      return await result;
    } finally {
      releaseOnce();
    }
  }

  async function cancel(): Promise<void> {
    const batch = active;
    if (!batch) return;
    try {
      await deps.invoke('cancel_delay_test', { id: batch.id });
    } catch (error) {
      if (active === batch) hooks.onError?.(error);
    }
    if (active === batch) await poll();
  }

  function invalidate() {
    generation++;
    if (active) {
      const id = active.id;
      finish(active, 'superseded');
      cancelCore(id);
    }
  }

  function onEvent() {
    if (active) void poll();
  }

  function isPending(name: string) {
    return !!active?.pending.has(name);
  }

  function isActive() {
    return active !== null;
  }

  function progress() {
    return active ? { done: active.done, total: active.total } : null;
  }

  return { start, cancel, invalidate, onEvent, isPending, isActive, progress };
}
