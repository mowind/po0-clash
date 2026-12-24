export interface OptionsPatchHost {
  current: () => Record<string, unknown> | null;
  replace: (options: Record<string, unknown>) => void;
  load: () => Promise<Record<string, unknown>>;
  write: (options: Record<string, unknown>) => Promise<void>;
  onError: (error: unknown) => void;
  onSaved?: (patch: Record<string, unknown>, previous: Record<string, unknown>, next: Record<string, unknown>) => void;
}

export interface OptionsPatchQueue {
  (patch: Record<string, unknown>): Promise<boolean>;
  load: () => Promise<void>;
}

export function createOptionsPatchQueue(host: OptionsPatchHost): OptionsPatchQueue {
  let tail: Promise<void> = Promise.resolve();
  const enqueue = <T>(run: () => Promise<T>): Promise<T> => {
    const result = tail.then(run);
    tail = result.then(() => undefined, () => undefined);
    return result;
  };

  const patch = Object.assign(
    (patch: Record<string, unknown>): Promise<boolean> =>
      enqueue(async () => {
        let current = host.current();
        if (!current) {
          try {
            current = await host.load();
            host.replace(current);
          } catch (error) {
            host.onError(error);
            return false;
          }
        }
        if (!current) return false;
        const previous = current;
        const next = { ...current, ...patch };
        host.replace(next);
        try {
          await host.write(next);
        } catch (error) {
          host.onError(error);
          try {
            host.replace(await host.load());
          } catch (reloadError) {
            host.onError(reloadError);
            host.replace(previous);
          }
          return false;
        }
        host.onSaved?.(patch, previous, next);
        return true;
      }),
    {
      load: (): Promise<void> =>
        enqueue(async () => {
          host.replace(await host.load());
        }),
    },
  );

  return patch;
}
