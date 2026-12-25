import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const tauriDir = resolve(dirname(fileURLToPath(import.meta.url)), '../src-tauri');
const config = JSON.parse(readFileSync(resolve(tauriDir, 'tauri.conf.json'), 'utf8'));

const legalResources = {
  '../../../LICENSE': 'LICENSE',
  '../../../NOTICE': 'NOTICE',
  '../../../THIRD_PARTY_NOTICES.md': 'THIRD_PARTY_NOTICES.md',
  '../../../mihomo/tsubasa/LICENSE': 'mihomo/tsubasa/LICENSE',
  '../../../mihomo/tsubasa/NOTICE': 'mihomo/tsubasa/NOTICE',
};

test('bundle resources ship legal notices at fixed install paths', () => {
  for (const [source, target] of Object.entries(legalResources)) {
    assert.equal(config.bundle.resources[source], target);
    assert.ok(existsSync(resolve(tauriDir, source)), source);
  }
});
