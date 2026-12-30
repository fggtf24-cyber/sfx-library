"""Package the stand-alone Rust ARM64 executable, signing the finished bundle."""
import hashlib
import platform
import plistlib
import shutil
import stat
import subprocess
import tempfile
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

name = 'SFX Library'
version = tomllib.loads(Path('Cargo.toml').read_text(encoding='utf-8'))['package']['version']
dist = Path('dist')
dist.mkdir(exist_ok=True)
binary = Path('target/aarch64-apple-darwin/release/sfx-library')
if binary.read_bytes()[:8] != bytes.fromhex('cffaedfe0c000001'):
    raise ValueError('Expected an ARM64 Mach-O executable')
out = dist / f'SFXLibrary-{version}-mac-arm64.zip'


def signing_tool():
    tool = 'apple-codesign-0.29.0-x86_64-pc-windows-msvc'
    package = dist / f'{tool}.zip'
    if not package.exists():
        url = f'https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign/0.29.0/{tool}.zip'
        subprocess.run(['curl.exe', '-fsSL', '--retry', '2', '-o', package, url], check=True)
    if hashlib.sha256(package.read_bytes()).hexdigest() != '54bb500e2da7a8de02fcae0f331d1cac6e6d7173b4281042ff9c528ba3159aaa':
        raise ValueError('rcodesign checksum mismatch')
    with ZipFile(package) as archive:
        return archive.extract(f'{tool}/rcodesign.exe', dist / 'apple-sign')


with tempfile.TemporaryDirectory(dir=dist) as work:
    app = Path(work) / f'{name}.app'
    contents = app / 'Contents'
    exe = contents / 'MacOS' / name
    exe.parent.mkdir(parents=True)
    res = contents / 'Resources'
    res.mkdir()
    shutil.copyfile(binary, exe)
    exe.chmod(0o755)
    shutil.copyfile('build/icon-mac.icns', res / 'icon.icns')
    shutil.copyfile('node_modules/wavesurfer.js/LICENSE', res / 'WaveSurfer-LICENSE.txt')
    info = dict(CFBundleName=name, CFBundleExecutable=name, CFBundleDisplayName=name,
                CFBundleIdentifier='com.fggtf24.sfxlibrary.rust', CFBundlePackageType='APPL',
                CFBundleShortVersionString=version, CFBundleVersion=version,
                CFBundleInfoDictionaryVersion='6.0', CFBundleIconFile='icon.icns',
                NSHighResolutionCapable=True, NSPrincipalClass='NSApplication',
                LSApplicationCategoryType='public.app-category.music', LSMinimumSystemVersion='13.0',
                NSDocumentsFolderUsageDescription='SFX Library saves your sound clips and downloads in Documents.')
    (contents / 'Info.plist').write_bytes(plistlib.dumps(info))
    if platform.system() == 'Darwin':
        subprocess.run(['codesign', '--force', '--sign', '-', '--timestamp=none', app], check=True)
        subprocess.run(['codesign', '--verify', '--strict', '--verbose=2', app], check=True)
    else:
        subprocess.run([signing_tool(), 'sign', app], check=True)
    tmp = Path(work) / 'release.zip'
    with ZipFile(tmp, 'w') as archive:
        for path in app.rglob('*'):
            if path.is_file():
                entry = ZipInfo(path.relative_to(work).as_posix())
                entry.create_system = 3
                entry.external_attr = (stat.S_IFREG | (0o755 if path == exe else 0o644)) << 16
                archive.writestr(entry, path.read_bytes(), compress_type=ZIP_DEFLATED)
    with ZipFile(tmp) as archive:
        if archive.testzip() or not archive.read(f'{name}.app/Contents/_CodeSignature/CodeResources'):
            raise ValueError('Incomplete ARM64 archive')
        if not (archive.getinfo(f'{name}.app/Contents/MacOS/{name}').external_attr >> 16 & 0o111):
            raise ValueError('Missing execute permission')
    tmp.replace(out)
print(out, out.stat().st_size, hashlib.sha256(out.read_bytes()).hexdigest())
