'use strict';
// Builds local tarballs only. Never calls npm publish.
const fs = require('node:fs');
const path = require('node:path');
const cp = require('node:child_process');
const crypto = require('node:crypto');
const root = path.resolve(__dirname, '..');
const pkg = require('../npm/package.json');
const platforms = require('../npm/platforms.json');
const config = require('../release.json');
const key = process.argv[2];
if (!platforms[key]) throw new Error(`Usage: node scripts/package-npm.cjs <${Object.keys(platforms).join('|')}>`);
const platform = platforms[key];
if (key !== `${process.platform}-${process.arch}`) throw new Error('Build and test packages on their native platform.');
const binary = path.join(root, 'target', platform.target, 'release', platform.executable);
const check = cp.spawnSync(binary, ['--version'], { encoding: 'utf8' });
if (check.error || check.status !== 0 || check.stdout.trim() !== `${config.kit} ${pkg.version}`) {
  throw new Error(`Missing or incorrect release binary: ${binary}. Build with cargo build --release --locked --target ${platform.target} -p ${config.kit}`);
}
const output = path.join(root, 'dist', key);
if (fs.existsSync(output)) throw new Error(`Output already exists: ${output}. Move the previous dist/${key} aside before rebuilding.`);
fs.mkdirSync(output, { recursive: true });
const native = path.join(output, 'native');
fs.mkdirSync(path.join(native, 'bin'), { recursive: true });
fs.copyFileSync(binary, path.join(native, 'bin', platform.executable));
fs.chmodSync(path.join(native, 'bin', platform.executable), 0o755);
for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES.md']) fs.copyFileSync(path.join(root, 'npm', file), path.join(native, file));
// Include registry dependency license texts alongside the component notices.
const graph = JSON.parse(cp.execFileSync('cargo', ['metadata','--locked','--format-version','1','--filter-platform',platform.target], {cwd:root,encoding:'utf8',maxBuffer:32*1024*1024}));
let dependencyNotices = '\n# Registry dependency license texts\n';
for (const dependency of graph.packages.filter(p=>p.source)) {
  dependencyNotices += `\n## ${dependency.name} ${dependency.version} (${dependency.license || 'see source'})\n\nSource: ${dependency.repository || dependency.source}\n`;
  const location = path.dirname(dependency.manifest_path);
  const licenseFiles = new Set(fs.readdirSync(location).filter(f=>/^(license|licence|copying|notice)/i.test(f)));
  if (dependency.license_file) licenseFiles.add(dependency.license_file);
  for (const file of [...licenseFiles].sort()) {
    const full = path.resolve(location,file);
    if (fs.statSync(full).isFile()) dependencyNotices += `\n### ${file}\n\n${fs.readFileSync(full,'utf8')}\n`;
  }
}
fs.appendFileSync(path.join(native,'THIRD_PARTY_NOTICES.md'),dependencyNotices);
fs.writeFileSync(path.join(native, 'README.md'), `# ${config.kit}: ${key}\n\nNative binary for [${pkg.name}](https://www.npmjs.com/package/${pkg.name}). Install the main package to get the command launcher.\n\nBuilt from ${cp.execFileSync('git', ['rev-parse', 'HEAD'], {cwd:root,encoding:'utf8'}).trim()}\n`);
const manifest = {name:`${pkg.name}-${platform.suffix}`,version:pkg.version,description:`${config.kit} native executable for ${key}`,license:pkg.license,repository:pkg.repository,os:[platform.os],cpu:[platform.cpu],files:['bin/','LICENSE','README.md','THIRD_PARTY_NOTICES.md'],publishConfig:{access:'public'}};
if (platform.os === 'linux') manifest.libc = ['glibc'];
fs.writeFileSync(path.join(native, 'package.json'), JSON.stringify(manifest,null,2)+'\n');
function npm(args,cwd) {
  // npm_execpath is supplied by npm run; standalone usage resolves npm-cli.js through Node's installation.
  const npmCli = process.env.npm_execpath || (process.platform === 'win32' ? path.join(path.dirname(process.execPath), 'node_modules/npm/bin/npm-cli.js') : fs.realpathSync(cp.execFileSync('which', ['npm'], {encoding:'utf8'}).trim()));
  const result = cp.spawnSync(process.execPath,[npmCli,...args],{cwd,encoding:'utf8',shell:false});
  if (result.status !== 0) throw new Error(result.stderr || result.stdout || String(result.error));
  return result.stdout;
}
const artifacts = [];
for (const dir of [native,path.join(root,'npm')]) {
  const packed = JSON.parse(npm(['pack','--json','--ignore-scripts','--pack-destination',output],dir));
  const artifact = packed[0];
  if (dir===native && !artifact.files.some(f=>f.path===`bin/${platform.executable}`)) throw new Error('Native executable absent from tarball');
  artifacts.push({file:artifact.filename,sha256:crypto.createHash('sha256').update(fs.readFileSync(path.join(output,artifact.filename))).digest('hex'),name:artifact.name,version:artifact.version});
}
fs.writeFileSync(path.join(output,'artifacts.json'),JSON.stringify({commit:cp.execFileSync('git',['rev-parse','HEAD'],{cwd:root,encoding:'utf8'}).trim(),platform:key,artifacts},null,2)+'\n');
console.log(`Prepared ${artifacts.length} npm tarballs in ${output}. Nothing published.`);
