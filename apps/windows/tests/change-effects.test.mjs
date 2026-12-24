import assert from 'node:assert/strict';
import test from 'node:test';
import { changeEffect } from '../src/lib/change-effects.ts';
import { withDelays } from '../src/lib/delay-batch.ts';

const groups = () => [{ name: 'G', now: 'A', nodes: [{ name: 'A', delay: null }] }];

test('change payloads map to refresh kinds and delay cache invalidation', () => {
  assert.deepEqual(changeEffect('status'), { kinds: ['status'], clearDelays: false, pollDelay: false });
  assert.deepEqual(changeEffect('groups'), { kinds: ['groups', 'status'], clearDelays: false, pollDelay: true });
  assert.deepEqual(changeEffect('profiles'), { kinds: ['profiles', 'status'], clearDelays: false, pollDelay: false });
  assert.deepEqual(changeEffect('providers'), { kinds: ['groups', 'status'], clearDelays: true, pollDelay: false });
  assert.deepEqual(changeEffect('whitelist'), { kinds: ['whitelist'], clearDelays: false, pollDelay: false });
  assert.deepEqual(changeEffect('delayTest'), { kinds: [], clearDelays: false, pollDelay: true });
  assert.equal(changeEffect('unknown'), null);
  assert.equal(changeEffect(null), null);
  assert.equal(changeEffect({ kind: 'profiles' }), null);
});

test('profiles events wait for configGeneration; providers still drop measured delays immediately', () => {
  const delays = new Map([['A', 30]]);
  assert.equal(withDelays(groups(), delays)[0].nodes[0].delay, 30);
  const profiles = changeEffect('profiles');
  assert.equal(profiles.clearDelays, false);
  assert.equal(withDelays(groups(), delays)[0].nodes[0].delay, 30);
  const providers = changeEffect('providers');
  assert.equal(providers.clearDelays, true);
  if (providers.clearDelays) delays.clear();
  assert.equal(withDelays(groups(), delays)[0].nodes[0].delay, null);
  delays.set('A', 30);
  const selectNode = [changeEffect('status'), changeEffect('groups')];
  assert.equal(selectNode.some((effect) => effect.clearDelays), false);
  assert.equal(withDelays(groups(), delays)[0].nodes[0].delay, 30);
});
