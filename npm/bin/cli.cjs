#!/usr/bin/env node
'use strict';
const { spawnSync } = require('node:child_process');
const { join } = require('node:path');
const metadata = require('../package.json');
const platforms = require('../platforms.json');

function selectPlatform(platform, arch, glibc) {
  const key = `${platform}-${arch}`;
  if (!platforms[key] || (platform === 'linux' && !glibc)) {
    throw new Error(`Unsupported platform: ${key}${platform === 'linux' && !glibc ? ' (musl)' : ''}. Supported: ${Object.keys(platforms).join(', ')}. Linux requires glibc. Install from Cargo on other platforms.`);
  }
  return platforms[key];
}
function resolveBinary() {
  const glibc = process.platform !== 'linux' || process.report.getReport().header.glibcVersionRuntime;
  const entry = selectPlatform(process.platform, process.arch, glibc);
  const dependency = `${metadata.name}-${entry.suffix}`;
  let manifest;
  try { manifest = require.resolve(`${dependency}/package.json`); }
  catch { throw new Error(`Missing native package ${dependency}@${metadata.version}. Reinstall with optional dependencies enabled (npm install --include=optional ${metadata.name}).`); }
  const installed = require(manifest);
  if (installed.version !== metadata.version) {
    throw new Error(`Version mismatch: launcher ${metadata.version}, native package ${installed.version}. Reinstall matching versions.`);
  }
  return join(require('node:path').dirname(manifest), 'bin', entry.executable);
}
function main(args = process.argv.slice(2)) {
  try {
    const result = spawnSync(resolveBinary(), args, { stdio: 'inherit', windowsHide: false, shell: false });
    if (result.error) throw result.error;
    if (result.signal) {
      process.kill(process.pid, result.signal);
      return 1;
    }
    return result.status === null ? 1 : result.status;
  } catch (error) {
    console.error(`${metadata.name}: ${error.message}`);
    return 1;
  }
}
module.exports = { selectPlatform, resolveBinary, main };
if (require.main === module) process.exitCode = main();
