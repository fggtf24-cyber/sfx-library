# Windows host. Needs the ARM target, Zig 0.14.1 and macOS SDK linker stubs.
$ErrorActionPreference = 'Stop'
if (!$env:SDKROOT) { $env:SDKROOT = (Resolve-Path 'build/MacOSX14.5.sdk').Path }
if (!$env:SFX_ZIG) { $env:SFX_ZIG = (Get-Command zig.exe -CommandType Application).Source }
$env:ZIG_LIB_DIR = Join-Path (Split-Path -Parent $env:SFX_ZIG) 'lib'
$env:ZIG_GLOBAL_CACHE_DIR = "$PWD\build\zig-cache"
$env:MACOSX_DEPLOYMENT_TARGET = '13.0'
$env:CC_aarch64_apple_darwin = "$PWD\build\mac-cc.cmd"
$env:AR_aarch64_apple_darwin = "$PWD\build\mac-ar.cmd"
Set-Content -Encoding ascii $env:CC_aarch64_apple_darwin '@"%SFX_ZIG%" cc -target aarch64-macos %*'
Set-Content -Encoding ascii $env:AR_aarch64_apple_darwin '@"%SFX_ZIG%" ar %*'
$env:CRATE_CC_NO_DEFAULTS = '1'
$env:CFLAGS_aarch64_apple_darwin = '-O3 -fPIC'
$env:SFX_LLD = "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe"
$env:CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER = $env:SFX_LLD
$env:CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS = '-C linker-flavor=ld64.lld'
rustc tools/mac_link.rs -o build/mac_link.exe
if ($LASTEXITCODE) {throw 'Failed to build linker wrapper'}
cargo rustc --locked --release --target aarch64-apple-darwin -- -C "linker=$PWD\build\mac_link.exe"
if ($LASTEXITCODE) {throw 'ARM64 build failed'}
python tools/package_mac.py
if ($LASTEXITCODE) {throw 'Packaging failed'}
