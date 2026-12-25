import assert from 'node:assert/strict';
import test from 'node:test';
import { classifyEngineError, engineErrorViews } from '../src/lib/engine-error.ts';

test('classifyEngineError covers the actionable core failures', () => {
  assert.equal(classifyEngineError('add a subscription first'), 'noSubscription');
  assert.equal(classifyEngineError('the mihomo binary is not set'), 'missingKernel');
  assert.equal(classifyEngineError('cannot set the system proxy: access denied'), 'systemProxy');
  assert.equal(classifyEngineError('cannot start mihomo: permission denied'), 'kernelExit');
  assert.equal(classifyEngineError('mihomo exited (exit status 1): boom'), 'kernelExit');
  assert.equal(classifyEngineError('protocol version mismatch: server is too old'), 'protocolVersion');
  assert.equal(classifyEngineError('something else'), 'unknown');
  assert.equal(classifyEngineError(null), 'unknown');
});

test('each failure kind maps to one consistent hint and action', () => {
  assert.deepEqual(engineErrorViews, {
    noSubscription: { hint: 'home.error.noSubscription', label: 'nav.profiles', page: 'profiles' },
    missingKernel: { hint: 'home.error.missingKernel', label: 'nav.settings', page: 'settings' },
    systemProxy: { hint: 'home.error.systemProxy', label: 'nav.settings', page: 'settings' },
    kernelExit: { hint: 'home.error.kernelExit', label: 'home.error.viewLogs', page: 'logs' },
    protocolVersion: { hint: 'home.error.protocolVersion', label: 'home.error.viewLogs', page: 'logs' },
    unknown: { hint: 'home.error.unknown', label: 'home.error.viewLogs', page: 'logs' },
  });
});
