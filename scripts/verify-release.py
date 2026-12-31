"""Validate the complete, same-run release set before publishing any channel."""
import hashlib
import json
import os
import sys
from pathlib import Path


def digest(path):
    if not path.is_file() or not path.stat().st_size:
        raise ValueError(f"missing or empty: {path}")
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def receipt(root, version, sha, notes):
    return {'version': version, 'sha': sha, 'notes': digest(notes),
            'files': {path.name: digest(path) for path in root.iterdir()}}


def verify(root, version, repository, sha):
    prefix = f'BuddySwitch_{version}_'
    # 按平台核对，不接受总文件数正确但收据串台、或混入旧构建的集合。
    required = {
        'mac-arm64': {'buddy-switch-darwin-arm64', prefix + 'aarch64.dmg'},
        'mac-x64': {'buddy-switch-darwin-x64', prefix + 'x86_64.dmg'},
        'win-x64': {'buddy-switch-win32-x64.exe', prefix + 'x64-setup.exe'},
        'linux-x64': {'buddy-switch-linux-x64', prefix + 'amd64.deb'},
        'linux-arm64': {'buddy-switch-linux-arm64'},
    }
    manifests = {
        'mac-arm64': ('macos-aarch64', ['darwin-aarch64'], 'BuddySwitch-macos-aarch64.app.tar.gz'),
        'mac-x64': ('macos-x86_64', ['darwin-x86_64'], 'BuddySwitch-macos-x86_64.app.tar.gz'),
        'win-x64': ('windows-x86_64', ['windows-x86_64', 'windows-x86_64-nsis'], 'BuddySwitch-windows-x86_64-setup.exe'),
        'linux-x64': ('linux-x86_64', ['linux-x86_64', 'linux-x86_64-appimage'], prefix + 'amd64.AppImage'),
    }
    for name, (platform, _, asset) in manifests.items():
        required[name].update((f'latest-{platform}.json', asset, f'{asset}.sig'))
    if set(root.glob('*.receipt')) != {root / f'{name}.receipt' for name in required}:
        raise ValueError('unexpected or missing platform receipt')
    files = {}
    for name, expected in required.items():
        record = json.loads((root / f'{name}.receipt').read_bytes())
        if record['sha'] != sha or record['version'] != version or record['notes'] != digest(root / 'release-notes.json'):
            raise ValueError(f'inconsistent build inputs: {name}')
        if record['files'].keys() != expected:
            raise ValueError(f'unexpected or missing artifacts: {name}')
        files.update(record['files'])
    actual = {p.name: digest(p) for p in root.iterdir() if p.suffix != '.receipt' and p.name != 'release-notes.json'}
    if files != actual:
        raise ValueError('artifact checksum mismatch')
    notes = json.loads((root / 'release-notes.json').read_bytes())
    if notes['version'] != version or not (notes.get('sections') or notes.get('breaking')):
        raise ValueError('wrong or empty release notes')
    for platform, keys, name in manifests.values():
        manifest = json.loads((root / f'latest-{platform}.json').read_bytes())
        signature = (root / f'{name}.sig').read_text().strip()
        url = f'https://github.com/{repository}/releases/download/v{version}/{name}'
        expected = {key: {'url': url, 'signature': signature} for key in keys}
        if not signature or manifest['version'] != version or manifest['platforms'] != expected:
            raise ValueError(f'invalid manifest: {platform}')
    if files[prefix + 'x64-setup.exe'] != files[manifests['win-x64'][2]]:
        raise ValueError('Windows updater and installer differ')


if __name__ == '__main__':
    version, sha = os.environ['VER'], os.environ['GITHUB_SHA']
    if len(sys.argv) == 2:
        root = Path('dist-bin')
        record = receipt(root, version, sha, Path('src/data/release-notes.json'))
        (root / f'{sys.argv[1]}.receipt').write_text(json.dumps(record))
    else:
        verify(Path('artifacts'), version, os.environ['GITHUB_REPOSITORY'], sha)
