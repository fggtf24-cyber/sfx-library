Unicode True
!include "MUI2.nsh"
!include "FileFunc.nsh"
!define APP "SFX Library"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SFXLibraryRust"
Name "SFX Library ${VERSION}"
OutFile "..\dist\SFXLibrary-${VERSION}-Setup.exe"
Icon "..\build\icon.ico"
InstallDir "$LOCALAPPDATA\Programs\SFX Library Rust"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "SFX Library"
VIAddVersionKey "FileDescription" "SFX Library Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "fggtf24-cyber"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\SFX Library.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "English"
Section
 ; Do not require a separate manual install on Windows without WebView2.
 IfFileExists "$PROGRAMFILES32\Microsoft\EdgeWebView\Application\*.*" runtime_ok
 IfFileExists "$LOCALAPPDATA\Microsoft\EdgeWebView\Application\*.*" runtime_ok
 InitPluginsDir
 SetOutPath "$PLUGINSDIR"
 File "..\build\MicrosoftEdgeWebview2Setup.exe"
 ExecWait '"$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" /silent /install' $R2
 StrCmp $R2 0 runtime_ok
 MessageBox MB_OK|MB_ICONSTOP "Microsoft Edge WebView2 installation failed ($R2). Check the internet connection and retry." /SD IDOK
 SetErrorLevel 1
 Abort
 runtime_ok:
 SetOutPath "$INSTDIR"
 File "/oname=SFX Library.exe" "..\target\release\sfx-library.exe"
 File /oname=WaveSurfer-LICENSE.txt "..\node_modules\wavesurfer.js\LICENSE"
 WriteUninstaller "$INSTDIR\Uninstall SFX Library Rust.exe"
 CreateShortcut "$SMPROGRAMS\SFX Library.lnk" "$INSTDIR\SFX Library.exe"
 CreateShortcut "$DESKTOP\SFX Library.lnk" "$INSTDIR\SFX Library.exe"
 WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "SFX Library (Rust)"
 WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
 WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\SFX Library.exe"
 WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall SFX Library Rust.exe"'
 IfSilent 0 done
 ${GetParameters} $R0
 ClearErrors
 ${GetOptions} $R0 "--force-run" $R1
 IfErrors done
 Exec '"$INSTDIR\SFX Library.exe"'
 done:
SectionEnd
Section "Uninstall"
 Delete "$INSTDIR\SFX Library.exe"
 Delete "$INSTDIR\WaveSurfer-LICENSE.txt"
 Delete "$INSTDIR\Uninstall SFX Library Rust.exe"
 Delete "$SMPROGRAMS\SFX Library Rust.lnk"
 Delete "$DESKTOP\SFX Library Rust.lnk"
 Delete "$SMPROGRAMS\SFX Library.lnk"
 Delete "$DESKTOP\SFX Library.lnk"
 DeleteRegKey HKCU "${UNINSTALL_KEY}"
 RMDir "$INSTDIR"
SectionEnd
