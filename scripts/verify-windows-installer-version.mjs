#!/usr/bin/env node
const args = process.argv.slice(2);
if (args.length !== 2 || args[1] === '') {
  console.error('usage: verify-windows-installer-version.mjs <actual> <expected>');
  process.exitCode = 2;
} else {
  const [actual, expected] = args;
  if (actual !== expected) {
    console.error(`installer ProductVersion '${actual}' does not match '${expected}'`);
    process.exitCode = 1;
  }
}
