import { proxy, subscribe } from 'valtio';
import { invoke } from '../ipc';
import { t } from '../lib/i18n.js';
import { createUpdateChecker } from '../lib/update-checker.js';
import { app, notify } from './core';
import { settings } from './settings';

export type Release = { version: string; url: string; notes: string };

export const update = proxy({ release: null as Release | null, checking: false, open: false, automatic: false });

const checker = createUpdateChecker({
  enabled: () => !!settings.value?.autoCheckUpdate,
  fetchRelease: async () => {
    update.checking = true;
    try { return await invoke<Release | null>('check_update'); }
    finally { update.checking = false; }
  },
  publish: (release: Release | null, userInitiated: boolean) => {
    update.release = release;
    if (release) {
      update.automatic = !userInitiated;
      update.open = userInitiated || update.open;
    } else if (userInitiated) {
      notify(t('update.latest'), '', 'success');
    }
  },
  failure: (error: unknown) => notify(t('update.failed'), String(error instanceof Error ? error.message : error)),
});

export const checkUpdate = (userInitiated: boolean) => checker.check(userInitiated);

export function startUpdateCheck() {
  let route = '';
  let pending = false;
  let pendingNetwork = false;
  const runAuto = (networkChanged = false) => {
    if (document.hidden) {
      pending = true;
      pendingNetwork = pendingNetwork || networkChanged;
      return;
    }
    const network = networkChanged || pendingNetwork;
    pending = false;
    pendingNetwork = false;
    void checker.check(false, network);
  };
  subscribe(app, () => {
    const next = [app.status?.engine.state, app.status?.routeMode, app.status?.currentNode, app.status?.profileId].join('|');
    if (next === route) return;
    route = next;
    if (app.status?.engine.state === 'running') runAuto(true);
  });
  subscribe(settings, () => runAuto());
  window.addEventListener('online', () => runAuto(true));
  let timer: ReturnType<typeof setInterval> | undefined;
  const arm = () => {
    clearInterval(timer);
    timer = undefined;
    if (document.hidden) return;
    timer = setInterval(() => runAuto(), 5 * 60 * 1000);
  };
  document.addEventListener('visibilitychange', () => {
    arm();
    if (!document.hidden && pending) runAuto();
  });
  arm();
  runAuto();
}
