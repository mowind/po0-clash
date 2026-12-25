export type EngineErrorKind = 'noSubscription' | 'missingKernel' | 'systemProxy' | 'kernelExit' | 'protocolVersion' | 'unknown';

export function classifyEngineError(message: unknown): EngineErrorKind {
  const text = String(message ?? '').toLowerCase();
  if (text.includes('add a subscription')) return 'noSubscription';
  if (text.includes('mihomo binary is not set')) return 'missingKernel';
  if (text.includes('system proxy')) return 'systemProxy';
  if (text.includes('mihomo exited') || text.includes('cannot start mihomo')) return 'kernelExit';
  if (text.includes('protocol') && (text.includes('version') || text.includes('mismatch') || text.includes('unsupported'))) return 'protocolVersion';
  return 'unknown';
}

export type EngineErrorView = {
  hint: string;
  label: string;
  page: 'logs' | 'profiles' | 'settings';
};

export const engineErrorViews: Record<EngineErrorKind, EngineErrorView> = {
  noSubscription: { hint: 'home.error.noSubscription', label: 'nav.profiles', page: 'profiles' },
  missingKernel: { hint: 'home.error.missingKernel', label: 'nav.settings', page: 'settings' },
  systemProxy: { hint: 'home.error.systemProxy', label: 'nav.settings', page: 'settings' },
  kernelExit: { hint: 'home.error.kernelExit', label: 'home.error.viewLogs', page: 'logs' },
  protocolVersion: { hint: 'home.error.protocolVersion', label: 'home.error.viewLogs', page: 'logs' },
  unknown: { hint: 'home.error.unknown', label: 'home.error.viewLogs', page: 'logs' },
};
