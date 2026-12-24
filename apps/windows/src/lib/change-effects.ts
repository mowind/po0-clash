import type { ChangeKind } from './change-sync';

export interface ChangeEffect {
  kinds: ChangeKind[];
  clearDelays: boolean;
  pollDelay: boolean;
}

export function changeEffect(payload: unknown): ChangeEffect | null {
  if (typeof payload !== 'string') return null;
  switch (payload) {
    case 'status':
      return { kinds: ['status'], clearDelays: false, pollDelay: false };
    case 'groups':
      return { kinds: ['groups', 'status'], clearDelays: false, pollDelay: true };
    case 'profiles':
      return { kinds: ['profiles', 'status'], clearDelays: false, pollDelay: false };
    case 'providers':
      return { kinds: ['groups', 'status'], clearDelays: true, pollDelay: false };
    case 'whitelist':
      return { kinds: ['whitelist'], clearDelays: false, pollDelay: false };
    case 'delayTest':
      return { kinds: [], clearDelays: false, pollDelay: true };
    default:
      return null;
  }
}
