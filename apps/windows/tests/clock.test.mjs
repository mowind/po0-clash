import assert from 'node:assert/strict';
import test from 'node:test';
import { clockNow, subscribeClock } from '../src/lib/clock.ts';

test('clock subscribers share one timer and visibility listener', (t) => {
  t.mock.timers.enable({ apis: ['setInterval'] });
  const doc = {
    hidden: false,
    listeners: new Set(),
    addEventListener(type, listener) {
      if (type === 'visibilitychange') this.listeners.add(listener);
    },
    removeEventListener(type, listener) {
      if (type === 'visibilitychange') this.listeners.delete(listener);
    },
  };
  Object.defineProperty(globalThis, 'document', { value: doc, configurable: true });
  const stops = [];
  t.after(() => {
    for (const stop of stops) stop();
    delete globalThis.document;
  });

  const first = [];
  const second = [];
  stops.push(subscribeClock(() => first.push(clockNow())));
  stops.push(subscribeClock(() => second.push(clockNow())));
  assert.equal(doc.listeners.size, 1);
  assert.equal(first.length, 1);
  assert.equal(second.length, 1);

  t.mock.timers.tick(1_000);
  assert.equal(first.length, 2);
  assert.equal(second.length, 2);

  doc.hidden = true;
  for (const listener of doc.listeners) listener();
  t.mock.timers.tick(10_000);
  assert.equal(first.length, 2);

  doc.hidden = false;
  for (const listener of doc.listeners) listener();
  assert.equal(first.length, 3);
  assert.equal(second.length, 3);
  t.mock.timers.tick(1_000);
  assert.equal(first.length, 4);

  stops[0]();
  assert.equal(doc.listeners.size, 1);
  t.mock.timers.tick(1_000);
  assert.equal(first.length, 4);
  assert.equal(second.length, 5);

  stops[1]();
  assert.equal(doc.listeners.size, 0);
  t.mock.timers.tick(10_000);
  assert.equal(second.length, 5);
});
