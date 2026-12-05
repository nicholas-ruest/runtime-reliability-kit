#!/usr/bin/env python3
"""Validate version relationships and archive contents without publishing."""
import json
from pathlib import Path
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent
config = json.loads((ROOT / 'release.json').read_text())
manifest = tomllib.loads((ROOT / 'Cargo.toml').read_text())
npm = json.loads((ROOT / 'npm/package.json').read_text())
assert manifest['package']['name'] == config['kit']
assert manifest['package']['version'] == npm['version']
assert {c['name'] for c in config['components']} == {name for name, value in manifest['dependencies'].items() if isinstance(value, dict) and 'path' in value}
platforms = json.loads((ROOT / 'npm/platforms.json').read_text())
assert set(npm['optionalDependencies']) == {npm['name'] + '-' + p['suffix'] for p in platforms.values()}
for component in config['components']:
    entry = manifest['dependencies'][component['name']]
    source = tomllib.loads((ROOT / entry['path'] / 'Cargo.toml').read_text())
    assert component['version'] == source['package']['version']
    assert entry['version'] == '=' + component['version']
for version in npm['optionalDependencies'].values():
    assert version == npm['version']
for package in config['components'] + [{'name': config['kit'], 'version': npm['version']}]:
    name = package['name'] + '-' + package['version']
    archive = ROOT / 'target/package' / (name + '.crate')
    with tarfile.open(archive) as handle:
        names = handle.getnames()
        assert name + '/src/main.rs' in names, archive
        cargo = tomllib.loads(handle.extractfile(name + '/Cargo.toml').read().decode())
        for dependency in cargo.get('dependencies', {}).values():
            if isinstance(dependency, dict):
                assert 'path' not in dependency, archive
        if package['name'] != config['kit']:
            assert name + '/src/cli.rs' in names, archive
        assert any('/LICENSE' in item for item in names), archive
print('Version relationships and all crate archive manifests verified.')
