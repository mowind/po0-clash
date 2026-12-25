import { useSyncExternalStore } from 'react';
import { clockNow, subscribeClock } from './clock';

const idle = () => () => {};

export function useNow(active: boolean): number {
  return useSyncExternalStore(active ? subscribeClock : idle, clockNow, clockNow);
}
