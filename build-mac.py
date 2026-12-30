"""Windows → Apple Silicon ZIP with local ad-hoc signatures.

Keep the original Unix links and modes in the ZIP even when the NTFS
build user cannot create symbolic links.
"""
import hashlib
import json
import plistlib
import shutil
import stat
import struct
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED


def read_json(path):
    return Path(path).read_text(encoding="utf-8")


pkg = json.loads(read_json("package.json"))
build = pkg["build"]
name, version = pkg["productName"], pkg["version"]
dist = Path("dist")
dist.mkdir(exist_ok=True)
electron = Path("node_modules/electron")
runtime = json.loads(read_json(electron / "package.json"))["version"]
archive = dist / f"electron-v{runtime}-darwin-arm64.zip"
checksum = json.loads(read_json(electron / "checksums.json"))[archive.name]
if not archive.exists():
    url = f"https://github.com/electron/electron/releases/download/v{runtime}/{archive.name}"
    temp = archive.with_suffix(".part")
    subprocess.run(["curl.exe", "-fL", "--retry", "2", "-o", temp, url], check=True)
    temp.replace(archive)
if hashlib.sha256(archive.read_bytes()).hexdigest() != checksum:
    raise ValueError(f"Bad Electron checksum: {archive}")

# Use the existing builder file filters and production dependencies. Only the
# platform-independent app.asar is taken from this separate staging directory.
stage = dist / "mac-stage"
subprocess.run(["node", "node_modules/electron-builder/cli.js", "--win", "--dir",
                "--publish", "never", "--config.win.signAndEditExecutable=false",
                f"--config.directories.output={stage.as_posix()}",
                "--config.electronDist=node_modules/electron/dist"], check=True)
resources = stage / "win-unpacked/resources"
asar = (resources / "app.asar").read_bytes()
length, = struct.unpack_from("<I", asar, 12)
header = asar[16:16 + length]
if (resources / "app.asar.unpacked").exists() or any(
        ext in header.lower() for ext in (b'.node"', b'.exe"', b'.dll"')):
    raise ValueError("Native dependencies detected. Build on a Mac with npm run dist:mac.")
integrity = {"algorithm": "SHA256", "hash": hashlib.sha256(header).hexdigest()}


def customize(info):
    values = plistlib.loads(info)
    helper = values["CFBundleName"].removeprefix("Electron")
    bundle_id = build["appId"]
    if helper:
        bundle_id += ".helper" + helper.removeprefix(" Helper").replace(" (", ".").rstrip(")")
    else:
        values.update(build["mac"]["extendInfo"])
        values.update(LSApplicationCategoryType=build["mac"]["category"],
                      ElectronAsarIntegrity={"Resources/app.asar": integrity})
    values.update(CFBundleName=name + helper, CFBundleDisplayName=name + helper,
                  CFBundleExecutable=name + helper, CFBundleIdentifier=bundle_id,
                  CFBundleVersion=version, CFBundleShortVersionString=version)
    return plistlib.dumps(values)


def signing_tool():
    release = "0.29.0"
    tool = f"apple-codesign-{release}-x86_64-pc-windows-msvc"
    url = f"https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign/{release}/{tool}.zip"
    expected = "54bb500e2da7a8de02fcae0f331d1cac6e6d7173b4281042ff9c528ba3159aaa"
    download = dist / f"{tool}.zip"
    if not download.exists() or hashlib.sha256(download.read_bytes()).hexdigest() != expected:
        subprocess.run(["curl.exe", "-fL", "--retry", "2", "-o", download, url], check=True)
    if hashlib.sha256(download.read_bytes()).hexdigest() != expected:
        raise ValueError(f"Bad rcodesign checksum: {download}")
    with ZipFile(download) as package:
        return package.extract(f"{tool}/rcodesign.exe", dist / "apple-sign")


def sign_bundle(source, destination):
    rcodesign = signing_tool()
    with tempfile.TemporaryDirectory(dir=stage) as work, ZipFile(source) as unsigned:
        root = Path(work)
        app = root / f"{name}.app"
        for item in unsigned.infolist():
            if not stat.S_ISLNK(item.external_attr >> 16):
                unsigned.extract(item, root)
        # Sign inside out. The outer seal uses the framework's top-level
        # executable and Info.plist, which Finder resolves via symlinks.
        frameworks = app / "Contents/Frameworks"
        for helper in frameworks.glob("*.app"):
            subprocess.run([rcodesign, "sign", helper], check=True)
        for framework in frameworks.glob("*.framework"):
            current = framework / "Versions/A"
            subprocess.run([rcodesign, "sign", current], check=True)
            (framework / "Resources").mkdir()
            for file in ("Resources/Info.plist", framework.stem):
                shutil.copyfile(current / file, framework / file)
        subprocess.run([rcodesign, "sign", "--shallow", app], check=True)
        # Only the original paths and new resource seals belong in the ZIP.
        # The temporary copies above are replaced by the original symlinks.
        with ZipFile(destination, "w") as signed:
            for item in unsigned.infolist():
                data = ((root / item.filename).read_bytes() if stat.S_ISREG(item.external_attr >> 16)
                        else unsigned.read(item))
                signed.writestr(item, data)
            for seal in app.rglob("_CodeSignature/CodeResources"):
                item = ZipInfo(seal.relative_to(root).as_posix())
                item.create_system, item.external_attr = 3, 0o100644 << 16
                signed.writestr(item, seal.read_bytes(), compress_type=ZIP_DEFLATED)


output = dist / f"SFXLibrary-{version}-mac-arm64-adhoc.zip"
pending = output.with_suffix(".tmp")
intermediate = stage / "unsigned.zip"
with ZipFile(archive) as source, ZipFile(intermediate, "w") as target:
    for entry in source.infolist():
        path = entry.filename
        if path == "version" or path.endswith("/default_app.asar"):
            continue
        data = source.read(entry)
        if not path.startswith("Electron.app/"):
            path = "Electron.app/Contents/Resources/" + path
        if path.endswith(".app/Contents/Info.plist"):
            data = customize(data)
        elif path.endswith("/electron.icns"):
            data = Path(build["mac"]["icon"]).read_bytes()
        if stat.S_ISREG(entry.external_attr >> 16) and entry.external_attr >> 16 & 0o111:
            if not data.startswith(bytes.fromhex("cffaedfe0c000001")):
                raise ValueError(f"Expected arm64 Mach-O: {path}")
        path = path.replace("Electron.app/", name + ".app/", 1).replace("Electron Helper", name + " Helper")
        if path.endswith("/MacOS/Electron"):
            path = path.removesuffix("Electron") + name
        item = ZipInfo(path, entry.date_time)
        item.create_system, item.external_attr = 3, entry.external_attr
        target.writestr(item, data, compress_type=entry.compress_type, compresslevel=1)
    item = ZipInfo(f"{name}.app/Contents/Resources/app.asar")
    item.create_system, item.external_attr = 3, 0o100644 << 16
    target.writestr(item, asar, compress_type=ZIP_DEFLATED)

sign_bundle(intermediate, pending)
with ZipFile(pending) as result:
    if result.testzip():
        raise ValueError("ZIP verification failed")
    result.getinfo(f"{name}.app/Contents/MacOS/{name}")
    for path in result.namelist():
        if path.endswith(".app/Contents/Info.plist"):
            result.getinfo(path.removesuffix("Info.plist") + "_CodeSignature/CodeResources")
        if path.endswith(".framework/Versions/A/Resources/Info.plist"):
            result.getinfo(path.removesuffix("Resources/Info.plist") + "_CodeSignature/CodeResources")
pending.replace(output)
print(output)
