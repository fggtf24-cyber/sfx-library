$ErrorActionPreference='Stop'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$compiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (!(Test-Path -LiteralPath $compiler)) { $compiler = (Get-Command makensis.exe -CommandType Application).Source }
New-Item -ItemType Directory -Force -Path dist | Out-Null
& $compiler /V2 "/DVERSION=$version" tools\windows.nsi
if ($LASTEXITCODE) {throw 'Installer build failed'}
Copy-Item -LiteralPath 'target/release/sfx-library.exe' -Destination "dist/SFXLibrary-$version-win-x64.exe"
Get-ChildItem "dist/SFXLibrary-$version*.exe" | Select-Object Name,Length
