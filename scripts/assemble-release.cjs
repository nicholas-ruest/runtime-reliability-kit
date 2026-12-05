'use strict';
// Assembles already-tested artifacts. No registry writes or credential use.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const cp = require('node:child_process');
const root = path.resolve(__dirname, '..');
const config = require('../release.json');
const pkg = require('../npm/package.json');
const platforms = require('../npm/platforms.json');
const input = path.resolve(process.argv[2] || 'release-download');
const output = path.join(root, 'dist', 'release');
if (fs.existsSync(output)) throw new Error('dist/release already exists; move it aside before assembly.');
fs.mkdirSync(output, {recursive:true});
const hashes = new Map();
function add(source, expected) {
 const file = path.basename(source);
 const bytes = fs.readFileSync(source);
 const digest = crypto.createHash('sha256').update(bytes).digest('hex');
 if (expected && expected !== digest) throw new Error(`Checksum mismatch: ${file}`);
 if (hashes.has(file)) {
  if (hashes.get(file) !== digest) {
    // npm on Windows omits the Unix executable bit; compare every file byte
    // and allowed mode before retaining the executable Linux launcher archive.
    cp.execFileSync('python3',[path.join(__dirname,'compare-launchers.py'),path.join(output,file),source],{stdio:'inherit'});
  }
  return;
 }
 fs.copyFileSync(source,path.join(output,file));hashes.set(file,digest);
}
let commit;
for (const [key,platform] of Object.entries(platforms).sort(([a],[b])=>a==='linux-x64'?-1:b==='linux-x64'?1:a.localeCompare(b))) {
 const directory = path.join(input,`npm-${key}`);
 const manifest = JSON.parse(fs.readFileSync(path.join(directory,'artifacts.json'),'utf8'));
 if (manifest.platform !== key || (commit && manifest.commit !== commit)) throw new Error('Artifacts come from different platforms or revisions.');
 commit = manifest.commit;
 const expected = new Set([pkg.name,`${pkg.name}-${platform.suffix}`]);
 if (manifest.artifacts.length !== 2) throw new Error(`Expected two npm packages for ${key}`);
 for (const artifact of manifest.artifacts) {
  if (!expected.delete(artifact.name) || artifact.version !== pkg.version || path.basename(artifact.file) !== artifact.file) throw new Error(`Invalid artifact manifest for ${key}`);
  add(path.join(directory,artifact.file),artifact.sha256);
 }
 if (expected.size) throw new Error(`Missing package for ${key}`);
}
for (const component of [...config.components,{name:config.kit,version:pkg.version}]) {
 add(path.join(input,'crates',`${component.name}-${component.version}.crate`));
}
fs.writeFileSync(path.join(output,'SHA256SUMS'),[...hashes].sort(([a],[b])=>a.localeCompare(b)).map(([file,hash])=>`${hash}  ${file}`).join('\n')+'\n');
fs.copyFileSync(path.join(root,'docs/publishing.md'),path.join(output,'PUBLISHING.md'));
fs.writeFileSync(path.join(output,'release.json'),JSON.stringify({kit:config.kit,version:pkg.version,commit,files:[...hashes.keys()].sort()},null,2)+'\n');
console.log(`Assembled ${hashes.size} verified archives for ${config.kit}@${pkg.version}, commit ${commit}. Nothing published.`);
