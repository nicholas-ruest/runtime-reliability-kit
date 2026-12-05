'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const cp = require('node:child_process');
const assert = require('node:assert/strict');
const root = path.resolve(__dirname,'..');
const pkg = require('../npm/package.json');
const config = require('../release.json');
const launcher = require('../npm/bin/cli.cjs');
assert.throws(()=>launcher.selectPlatform('freebsd','x64',true),/Unsupported/);
assert.throws(()=>launcher.selectPlatform('linux','x64',false),/musl/);
const key = `${process.platform}-${process.arch}`;
const directory = path.join(root,'dist',key);
const manifest = JSON.parse(fs.readFileSync(path.join(directory,'artifacts.json'),'utf8'));
const temp = fs.mkdtempSync(path.join(os.tmpdir(),`${config.kit}-npm-`));
try {
 fs.writeFileSync(path.join(temp,'package.json'),JSON.stringify({name:'kit-install-check',version:'1.0.0',private:true}));
 const npmCli = process.env.npm_execpath || (process.platform === 'win32' ? path.join(path.dirname(process.execPath), 'node_modules/npm/bin/npm-cli.js') : fs.realpathSync(cp.execFileSync('which', ['npm'], {encoding:'utf8'}).trim()));
 const install = cp.spawnSync(process.execPath,[npmCli,'install','--offline','--ignore-scripts','--no-audit','--no-fund',...manifest.artifacts.map(a=>path.join(directory,a.file))],{cwd:temp,encoding:'utf8',shell:false});
 assert.equal(install.status,0,install.stderr+install.stdout);
 const command = path.join(temp,'node_modules',pkg.name,'bin','cli.cjs');
 for (const args of [['--version'],['--help'],...config.components.map(c=>[c.name,'--help'])]) {
  const result = cp.spawnSync(process.execPath,[command,...args],{cwd:temp,encoding:'utf8'});
  assert.equal(result.status,0,`${args.join(' ')}: ${result.stderr}`);
  assert.ok(result.stdout.length>0);
 }
 const shim = cp.spawnSync(process.execPath,[npmCli,'exec','--offline','--',config.kit,'--help'],{cwd:temp,encoding:'utf8'});
 assert.equal(shim.status,0,shim.stderr);
 assert.ok(shim.stdout.includes(config.kit));
 const invalid = cp.spawnSync(process.execPath,[command,'__invalid_command__'],{encoding:'utf8'});
 assert.equal(invalid.status,2,'Rust usage exit code must survive launcher');
 const platform = require('../npm/platforms.json')[key];
 const binary = path.join(temp,'node_modules',`${pkg.name}-${platform.suffix}`,'bin',platform.executable);
 // Compare the launcher against the same binary, including spaces and punctuation as literal args.
 const args = ['__invalid_command__','a b','$(echo must-not-run)','--','x;y'];
 const direct = cp.spawnSync(binary,args,{encoding:'utf8'});
 const wrapped = cp.spawnSync(process.execPath,[command,...args],{encoding:'utf8'});
 assert.equal(wrapped.status,direct.status);
 assert.equal(wrapped.stdout,direct.stdout);
 assert.equal(wrapped.stderr,direct.stderr);
 const nativeManifest=path.join(temp,'node_modules',`${pkg.name}-${platform.suffix}`,'package.json');
 const original=JSON.parse(fs.readFileSync(nativeManifest));
 fs.writeFileSync(nativeManifest,JSON.stringify({...original,version:'0.0.0'}));
 const mismatched=cp.spawnSync(process.execPath,[command,'--help'],{encoding:'utf8'});
 assert.equal(mismatched.status,1);assert.match(mismatched.stderr,/Version mismatch/);
 fs.rmSync(path.dirname(nativeManifest),{recursive:true});
 const missing=cp.spawnSync(process.execPath,[command,'--help'],{encoding:'utf8'});
 assert.equal(missing.status,1);assert.match(missing.stderr,/Missing native package/);
 console.log(`${config.kit}: packed npm installation, all subcommand help routes, argument/exit forwarding, version mismatch, and missing-binary checks passed.`);
} finally { fs.rmSync(temp,{recursive:true,force:true}); }
