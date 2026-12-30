$ErrorActionPreference='Stop'
$exe = Join-Path $PWD 'target/release/sfx-library.exe'
$image = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if ($image -match '(?i)\b(?:vcruntime|msvcp)14[0-9_]*d?\.dll\x00') {
    throw "Requires an external Visual C++ runtime ($($Matches[0])). Check .cargo/config.toml."
}
$runtime = Join-Path $PWD 'build\MicrosoftEdgeWebview2Setup.exe'
if (!(Test-Path -LiteralPath $runtime)) {
    & curl.exe -q -fsSL --proto '=https' --proto-redir '=https' --max-time 90 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -o $runtime
    if ($LASTEXITCODE) {throw 'WebView2 bootstrapper download failed'}
}
$signature = Get-AuthenticodeSignature -FilePath $runtime
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '^CN=Microsoft Corporation,') {
    throw 'WebView2 bootstrapper signature verification failed'
}
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$compiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (!(Test-Path -LiteralPath $compiler)) { $compiler = (Get-Command makensis.exe -CommandType Application).Source }
New-Item -ItemType Directory -Force -Path dist | Out-Null
& $compiler /V2 "/DVERSION=$version" tools\windows.nsi
if ($LASTEXITCODE) {throw 'Installer build failed'}
Copy-Item -LiteralPath 'target/release/sfx-library.exe' -Destination "dist/SFXLibrary-$version-win-x64.exe"
Get-ChildItem "dist/SFXLibrary-$version*.exe" | Select-Object Name,Length
