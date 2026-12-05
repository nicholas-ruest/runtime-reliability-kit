import importlib.util
import io
from pathlib import Path
import tarfile
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('comparison', Path(__file__).with_name('compare-launchers.py'))
comparison = importlib.util.module_from_spec(spec)
spec.loader.exec_module(comparison)


class LauncherArchiveTests(unittest.TestCase):
    def test_windows_mode_and_tar_metadata_only(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            def write(name, mode=0o755, content=b'launcher', extra=False):
                path = root / name
                entries = [('package/bin/cli.cjs', mode, content), ('package/package.json', 0o644, b'{}')]
                if extra:
                    entries.append(('package/unexpected', 0o644, b'x'))
                with tarfile.open(path, 'w:gz') as archive:
                    for file, permissions, data in entries:
                        info = tarfile.TarInfo(file)
                        info.mode = permissions
                        info.size = len(data)
                        info.mtime = mode
                        archive.addfile(info, io.BytesIO(data))
                return path
            canonical = write('unix.tgz')
            comparison.compare(canonical, write('windows.tgz', mode=0o644))
            with self.assertRaises(ValueError):
                comparison.compare(canonical, write('changed.tgz', content=b'changed'))
            with self.assertRaises(ValueError):
                comparison.compare(canonical, write('permissions.tgz', mode=0o777))
            with self.assertRaises(ValueError):
                comparison.compare(canonical, write('extra.tgz', extra=True))
            with self.assertRaises(ValueError):
                comparison.compare(write('non-executable.tgz', mode=0o644), canonical)


if __name__ == '__main__':
    unittest.main()
