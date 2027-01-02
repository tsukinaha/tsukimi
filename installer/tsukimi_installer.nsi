Unicode True

; Tsukimi Installer Script
!include "MUI2.nsh"
!include "FileFunc.nsh"

Name "Tsukimi"
OutFile "tsukimi-x86_64-windows-gnu-installer.exe"
InstallDir "$LOCALAPPDATA\Tsukimi"
RequestExecutionLevel user

!define /file VERSION "version.txt"
VIProductVersion "${VERSION}"
VIAddVersionKey "ProductName" "Tsukimi"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "© 2024-2026 tsukinaha"
VIAddVersionKey "FileDescription" "Tsukimi Installer"

!macro CheckAndUninstallPrevious
    StrCpy $R1 ""

    ReadRegStr $R1 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "InstallLocation"
    ${If} $R1 == ""
        StrCpy $R1 "$LOCALAPPDATA\Tsukimi"
    ${EndIf}

    IfFileExists "$R1\uninstall.exe" 0 continue_install
        MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(PreviousInstallDetected)" IDOK uninstall
        Abort
    uninstall:
        RMDir /r "$R1"
        IfFileExists "$R1\bin\tsukimi.exe" 0 +3
            MessageBox MB_OK|MB_ICONSTOP "$(UninstallFailed)"
            Abort
        Delete "$SMPROGRAMS\Tsukimi\Tsukimi.lnk"
        Delete "$SMPROGRAMS\Tsukimi\Uninstall Tsukimi.lnk"
        RMDir "$SMPROGRAMS\Tsukimi"
        Delete "$DESKTOP\Tsukimi.lnk"
        DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi"
        StrCpy $INSTDIR $R1
    continue_install:
!macroend

!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "LICENSE.txt"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_WELCOME
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

LangString PreviousInstallDetected ${LANG_ENGLISH} "An old version of Tsukimi has been detected. Click 'OK' to upgrade, or 'Cancel' to exit."
LangString PreviousInstallDetected ${LANG_SIMPCHINESE} "检测到旧版本的Tsukimi。点击'确定'进行升级安装，或点击'取消'退出。"

LangString UninstallFailed ${LANG_ENGLISH} "Uninstallation of the old version failed. Please uninstall manually and try again."
LangString UninstallFailed ${LANG_SIMPCHINESE} "卸载旧版本失败。请手动卸载后再试。"

LangString SecTsukimiName ${LANG_ENGLISH} "Tsukimi"
LangString SecTsukimiName ${LANG_SIMPCHINESE} "Tsukimi"

LangString SecTsukimiDesc ${LANG_ENGLISH} "Install Tsukimi application."
LangString SecTsukimiDesc ${LANG_SIMPCHINESE} "安装Tsukimi应用程序。"

LangString SecDesktopShortcutName ${LANG_ENGLISH} "Desktop Shortcut"
LangString SecDesktopShortcutName ${LANG_SIMPCHINESE} "桌面快捷方式"

LangString SecDesktopShortcutDesc ${LANG_ENGLISH} "Create a shortcut for Tsukimi on the desktop."
LangString SecDesktopShortcutDesc ${LANG_SIMPCHINESE} "在桌面上创建Tsukimi的快捷方式。"

LangString UninstallQuestion ${LANG_ENGLISH} "Are you sure you want to completely remove Tsukimi and all of its components?"
LangString UninstallQuestion ${LANG_SIMPCHINESE} "您确定要完全移除 Tsukimi 及其所有组件吗？"

Section "$(SecTsukimiName)" SecTsukimi
    SectionIn RO
    SetOutPath "$INSTDIR"

    File /r "tsukimi-x86_64-windows-gnu\*.*"

    WriteUninstaller "$INSTDIR\uninstall.exe"

    CreateDirectory "$SMPROGRAMS\Tsukimi"
    CreateShortcut "$SMPROGRAMS\Tsukimi\Tsukimi.lnk" "$INSTDIR\bin\tsukimi.exe"
    CreateShortcut "$SMPROGRAMS\Tsukimi\Uninstall Tsukimi.lnk" "$INSTDIR\uninstall.exe"

    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "DisplayName" "Tsukimi"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "DisplayIcon" "$INSTDIR\bin\tsukimi.exe"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "Publisher" "tsukinaha"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "DisplayVersion" "${VERSION}"
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "NoModify" 1
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "NoRepair" 1

    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    IntFmt $0 "0x%08X" $0
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi" "EstimatedSize" "$0"
SectionEnd

Section "$(SecDesktopShortcutName)" SecDesktopShortcut
    SectionIn 1
    CreateShortcut "$DESKTOP\Tsukimi.lnk" "$INSTDIR\bin\tsukimi.exe"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecTsukimi} $(SecTsukimiDesc)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktopShortcut} $(SecDesktopShortcutDesc)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
    RMDir /r "$INSTDIR"

    Delete "$SMPROGRAMS\Tsukimi\Tsukimi.lnk"
    Delete "$SMPROGRAMS\Tsukimi\Uninstall Tsukimi.lnk"
    RMDir "$SMPROGRAMS\Tsukimi"

    Delete "$DESKTOP\Tsukimi.lnk"

    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tsukimi"
SectionEnd

Function .onInit
    !insertmacro MUI_LANGDLL_DISPLAY
    StrCpy $INSTDIR "$LOCALAPPDATA\Tsukimi"
    !insertmacro CheckAndUninstallPrevious
FunctionEnd

Function un.onInit
    !insertmacro MUI_UNGETLANGUAGE
    MessageBox MB_YESNO|MB_ICONQUESTION "$(UninstallQuestion)" /SD IDYES IDYES +2
    Abort
FunctionEnd
