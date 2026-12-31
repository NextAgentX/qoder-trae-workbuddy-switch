"""Offline fixtures: no git, registry, signing keys or application processes."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from importlib import import_module

release = import_module('verify-release')
merge = import_module('merge-update-manifests').merge_directory


class Release(unittest.TestCase):
    def test_complete_set_and_failures(self):
        for version in ('1.2.3', '9.0.0-rc.1'):
            with TemporaryDirectory() as temp:
                root = Path(temp)
                notes = root / 'release-notes.json'
                notes.write_text(json.dumps({'version': version, 'sections': [{'title': 'test', 'items': ['test']}]}))
                for name, cli, suffix, target, keys, file in [
                    ('mac-arm64', 'darwin-arm64', 'aarch64.dmg', 'macos-aarch64', ['darwin-aarch64'], 'BuddySwitch-macos-aarch64.app.tar.gz'),
                    ('mac-x64', 'darwin-x64', 'x86_64.dmg', 'macos-x86_64', ['darwin-x86_64'], 'BuddySwitch-macos-x86_64.app.tar.gz'),
                    ('win-x64', 'win32-x64.exe', 'x64-setup.exe', 'windows-x86_64', ['windows-x86_64-nsis', 'windows-x86_64'], 'BuddySwitch-windows-x86_64-setup.exe'),
                    ('linux-x64', 'linux-x64', 'amd64.deb', 'linux-x86_64', ['linux-x86_64-appimage', 'linux-x86_64'], f'BuddySwitch_{version}_amd64.AppImage'),
                    ('linux-arm64', 'linux-arm64', None, None, [], None),
                ]:
                    with TemporaryDirectory() as stage:
                        out = Path(stage)
                        (out / f'buddy-switch-{cli}').write_bytes(b'fixture')
                        if target:
                            (out / f'BuddySwitch_{version}_{suffix}').write_bytes(b'fixture')
                            (out / file).write_bytes(b'fixture')
                            (out / f'{file}.sig').write_text('fixture')
                            url = f'https://github.com/test/repo/releases/download/v{version}/{file}'
                            platforms = {key: {'signature': 'fixture', 'url': url} for key in keys}
                            (out / f'latest-{target}.json').write_text(json.dumps({'version': version, 'platforms': platforms}))
                        record = release.receipt(out, version, 'abc', notes)
                        (root / f'{name}.receipt').write_text(json.dumps(record))
                        for asset in out.iterdir():
                            (root / asset.name).write_bytes(asset.read_bytes())
                release.verify(root, version, 'test/repo', 'abc')
                left, right = root / 'mac-arm64.receipt', root / 'mac-x64.receipt'
                a, b = left.read_bytes(), right.read_bytes()
                left.write_bytes(b)
                right.write_bytes(a)
                with self.assertRaisesRegex(ValueError, 'artifacts'):
                    release.verify(root, version, 'test/repo', 'abc')
                left.write_bytes(a)
                right.write_bytes(b)
                for file in [notes, root / 'buddy-switch-linux-arm64', root / 'latest-macos-aarch64.json',
                             root / 'BuddySwitch-windows-x86_64-setup.exe.sig', root / f'BuddySwitch_{version}_amd64.deb']:
                    original = file.read_bytes()
                    file.write_bytes(b'')
                    with self.assertRaises(ValueError):
                        release.verify(root, version, 'test/repo', 'abc')
                    file.write_bytes(original)
                with self.assertRaises(ValueError):
                    release.verify(root, version, 'other/repo', 'abc')
                with self.assertRaises(ValueError):
                    release.verify(root, '1.0.0', 'test/repo', 'abc')
                with self.assertRaises(ValueError):
                    release.verify(root, version, 'test/repo', 'other-sha')
                merged = json.loads(merge(root).read_bytes())
                self.assertEqual(merged['version'], version)
                self.assertEqual(len(merged['platforms']), 6)


if __name__ == '__main__':
    unittest.main()
