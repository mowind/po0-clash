let now = Date.now();
let timer: ReturnType<typeof setInterval> | undefined;
const listeners = new Set<() => void>();

function tick() {
  now = Date.now();
  for (const listener of listeners) listener();
}

function sync() {
  clearInterval(timer);
  timer = undefined;
  if (document.hidden) return;
  tick();
  timer = setInterval(tick, 1000);
}

export function subscribeClock(listener: () => void): () => void {
  if (typeof document === 'undefined') return () => {};
  const first = listeners.size === 0;
  listeners.add(listener);
  if (first) {
    document.addEventListener('visibilitychange', sync);
    now = Date.now();
    sync();
  } else {
    listener();
  }
  return () => {
    if (!listeners.delete(listener)) return;
    if (listeners.size === 0) {
      clearInterval(timer);
      timer = undefined;
      document.removeEventListener('visibilitychange', sync);
    }
  };
}

export function clockNow(): number {
  return now;
}
