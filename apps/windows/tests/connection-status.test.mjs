import assert from 'node:assert/strict';
import test from 'node:test';
import { connectionPhase, currentProxyView, runtimeFacts } from '../src/lib/connection-status.ts';

test('connectionPhase derives connected, connecting and disconnected', () => {
  assert.equal(connectionPhase({ engine: { state: 'running' } }), 'connected');
  assert.equal(connectionPhase({ engine: { state: 'running' } }, true), 'connected');
  assert.equal(connectionPhase({ engine: { state: 'starting' } }), 'connecting');
  assert.equal(connectionPhase({ engine: { state: 'stopped' } }, true), 'connecting');
  assert.equal(connectionPhase({ engine: { state: 'stopped' } }), 'disconnected');
  assert.equal(connectionPhase(null), 'disconnected');
});

test('runtimeFacts derives tun state and current node from Status', () => {
  assert.deepEqual(runtimeFacts(null), {
    connected: false,
    engineState: 'stopped',
    routeMode: 'systemProxy',
    tunActive: false,
    currentNode: '',
  });
  assert.deepEqual(runtimeFacts({ engine: { state: 'running' }, routeMode: 'tun', currentNode: 'Tokyo' }), {
    connected: true,
    engineState: 'running',
    routeMode: 'tun',
    tunActive: true,
    currentNode: 'Tokyo',
  });
  assert.equal(runtimeFacts({ engine: { state: 'stopped' }, routeMode: 'tun' }).tunActive, false);
});

test('currentProxyView gives direct mode its own empty state', () => {
  assert.equal(currentProxyView({ engine: { state: 'running' }, mode: 'direct' }, false), 'direct');
  assert.equal(currentProxyView({ engine: { state: 'running' }, mode: 'direct' }, true), 'direct');
  assert.equal(currentProxyView({ engine: { state: 'running' }, mode: 'rule' }, false), 'noGroup');
  assert.equal(currentProxyView({ engine: { state: 'running' }, mode: 'rule' }, true), 'ready');
  assert.equal(currentProxyView({ engine: { state: 'stopped' }, mode: 'direct' }, false), 'stopped');
});
