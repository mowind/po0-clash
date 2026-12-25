import assert from 'node:assert/strict';
import test from 'node:test';
import { TRAFFIC_SLOTS, niceCeiling, trafficTicks } from '../src/lib/chart-scale.ts';

const KIB = 1024;

test('niceCeiling rounds throughput up to a stable step', () => {
  assert.equal(niceCeiling(0), 0.1 * KIB);
  assert.equal(niceCeiling(0.08 * KIB), 0.1 * KIB);
  assert.equal(niceCeiling(0.081 * KIB), 0.2 * KIB);
  assert.equal(niceCeiling(79 * KIB), 100 * KIB);
  assert.equal(niceCeiling(800 * KIB), 1000 * KIB);
  assert.equal(niceCeiling(801 * KIB), 1100 * KIB);
});

test('traffic chart has a fixed 45-slot axis and three ticks', () => {
  assert.equal(TRAFFIC_SLOTS, 45);
  assert.deepEqual(trafficTicks(100), [100, 50, 0]);
});

