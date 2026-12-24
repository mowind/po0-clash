import { proxy, snapshot } from 'valtio';
import { invoke } from '../ipc';
import { createSettingsQueue } from '../lib/settings-queue.js';
import { createOptionsPatchQueue } from '../lib/options-patch';
import { invalidateDelayCache, notify } from './core';

export const settings = proxy({ value: null as any });

const queue = createSettingsQueue({
  read: () => invoke('app_settings'),
  write: (value: any) => invoke('set_app_settings', { settings: value }),
  // valtio stores its nested proxies in the object it is given, and a proxy cannot be cloned for the next write.
  publish: (value: any) => (settings.value = structuredClone(value)),
  onError: notify,
});

export const loadSettings = () => queue.load();

export const updateSettings = (patch: Record<string, unknown>): Promise<boolean> => queue.update(patch) as unknown as Promise<boolean>;

export const engine = proxy({ options: null as any });

const patchOptionQueue = createOptionsPatchQueue({
  current: () => (engine.options ? (snapshot(engine.options) as Record<string, unknown>) : null),
  replace: (options) => {
    engine.options = options;
  },
  load: () => invoke('engine_options'),
  write: (options) => invoke('set_engine_options', { options }),
  onError: notify,
  onSaved: (patch, previous, next) => {
    if ('testUrl' in patch && next.testUrl !== previous.testUrl) invalidateDelayCache();
  },
});

export async function loadOptions() {
  await patchOptionQueue.load();
}

/** Applies `patch` to the engine options and writes the whole set back, as the core takes no partial update. */
export const patchOptions = (patch: Record<string, unknown>) => patchOptionQueue(patch);

export const scripts = proxy({ list: [] as any[] });

export async function loadScripts() {
  scripts.list = await invoke('scripts');
}

export const toLines = (list?: string[]) => (list ?? []).join('\n');
export const fromLines = (text: string) =>
  text
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean);

export const toPairs = (map?: Record<string, string>) =>
  Object.entries(map ?? {})
    .map(([key, value]) => `${key}=${value}`)
    .join('\n');
export const fromPairs = (text: string) =>
  Object.fromEntries(
    fromLines(text)
      .map((line) => line.split('='))
      .filter((parts) => parts.length >= 2 && parts[0].trim())
      .map(([key, ...rest]) => [key.trim(), rest.join('=').trim()]),
  );
