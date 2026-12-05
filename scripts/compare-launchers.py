#!/usr/bin/env python3
"""Compare npm launcher payloads; Windows may omit the Unix executable bit."""
import sys
import tarfile


def payload(filename, *, canonical=False):
    files = {}
    with tarfile.open(filename, 'r:gz') as archive:
        for member in archive:
            if not member.isfile() or member.name in files:
                raise ValueError('Unexpected tar entry or duplicate: ' + member.name)
            expected = {0o755} if member.name == 'package/bin/cli.cjs' else {0o644}
            if not canonical and member.name == 'package/bin/cli.cjs':
                expected.add(0o644)
            if member.mode not in expected:
                raise ValueError('Unexpected file permissions: ' + member.name)
            files[member.name] = archive.extractfile(member).read()
    if 'package/bin/cli.cjs' not in files or 'package/package.json' not in files:
        raise ValueError('Missing launcher or manifest')
    return files


def compare(canonical, candidate):
    if payload(canonical, canonical=True) != payload(candidate):
        raise ValueError('Launcher file names or contents differ across runners')


if __name__ == '__main__':
    if len(sys.argv) != 3:
        raise SystemExit('Usage: compare-launchers.py <canonical.tgz> <candidate.tgz>')
    compare(sys.argv[1], sys.argv[2])
