export type ConnectionPhase = 'connected' | 'connecting' | 'disconnected';

export function connectionPhase(status: any, busyEngine = false): ConnectionPhase {
  const state = status?.engine?.state;
  if (state === 'running') return 'connected';
  if (state === 'starting' || busyEngine) return 'connecting';
  return 'disconnected';
}

export function runtimeFacts(status: any) {
  const engineState = status?.engine?.state ?? 'stopped';
  const routeMode = status?.routeMode ?? 'systemProxy';
  return {
    connected: engineState === 'running',
    engineState,
    routeMode,
    tunActive: engineState === 'running' && routeMode === 'tun',
    currentNode: status?.currentNode || '',
  };
}

export type CurrentProxyView = 'stopped' | 'direct' | 'noGroup' | 'ready';

export function currentProxyView(status: any, hasGroup: boolean): CurrentProxyView {
  if (status?.engine?.state !== 'running') return 'stopped';
  if (status?.mode === 'direct') return 'direct';
  return hasGroup ? 'ready' : 'noGroup';
}
