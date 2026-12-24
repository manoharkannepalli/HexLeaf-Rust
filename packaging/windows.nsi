Unicode True
Name "HexLeaf Rust"
OutFile "..\dist\HexLeaf-Windows-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\HexLeaf Rust"
InstallDirRegKey HKCU "Software\HexLeafRust" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
Section "Install"
 SetOutPath "$INSTDIR"
 File "..\target\release\hexleaf.exe"
 File "..\LICENSE"
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 CreateDirectory "$SMPROGRAMS\HexLeaf Rust"
 CreateShortcut "$SMPROGRAMS\HexLeaf Rust\HexLeaf Rust.lnk" "$INSTDIR\hexleaf.exe"
 CreateShortcut "$SMPROGRAMS\HexLeaf Rust\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
 WriteRegStr HKCU "Software\HexLeafRust" "InstallDir" "$INSTDIR"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\HexLeafRust" "DisplayName" "HexLeaf Rust"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\HexLeafRust" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\HexLeafRust" "DisplayVersion" "0.1.0"
SectionEnd
Section "Uninstall"
 Delete "$SMPROGRAMS\HexLeaf Rust\HexLeaf Rust.lnk"
 Delete "$SMPROGRAMS\HexLeaf Rust\Uninstall.lnk"
 RMDir "$SMPROGRAMS\HexLeaf Rust"
 Delete "$INSTDIR\hexleaf.exe"
 Delete "$INSTDIR\LICENSE"
 Delete "$INSTDIR\Uninstall.exe"
 RMDir "$INSTDIR"
 DeleteRegKey HKCU "Software\HexLeafRust"
 DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\HexLeafRust"
SectionEnd
