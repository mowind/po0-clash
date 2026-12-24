import assert from 'node:assert/strict';
import test from 'node:test';
import { deepEqual } from '../src/lib/equality.ts';

test('deepEqual compares nested snapshots by value and ignores key order', () => {
  assert.equal(deepEqual({ a: 1, b: [1, { c: 'x' }] }, { b: [1, { c: 'x' }], a: 1 }), true);
  assert.equal(deepEqual({ a: 1, b: [1, 2] }, { a: 1, b: [1, 3] }), false);
  assert.equal(deepEqual({ a: null }, { a: undefined }), false);
  assert.equal(deepEqual([1, 2], { 0: 1, 1: 2 }), false);
  assert.equal(deepEqual(null, null), true);
  assert.equal(deepEqual({ a: 1 }, { a: 1, b: 2 }), false);
});
