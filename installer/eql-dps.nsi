; The EQL DPS installer. rebuild.ps1 compiles it and passes the defines:
;   NAME, BUNDLE_ID, VERSION   from bundle.json and app/Cargo.toml
;   EXE                        the release build of the app
;   LLAMA_DIR                  the unpacked, hash-checked llama.cpp release
;   OUTFILE                    the installer to write
;
; Command line: /S installs silently. The chat choice is what is installed now (none on a first
; install); /CHAT=1 or /CHAT=0 overrides it. The uninstaller's /DATA=1 also deletes the app data.
;
; It uses the same name, folder and uninstall key as the old Tauri version, so it installs over it.
; Settings and the downloaded model are only ever deleted by the uninstaller, and only when asked.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include LogicLib.nsh
!include Sections.nsh
!include FileFunc.nsh
!include MUI2.nsh

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define APP_EXE "eql-dps.exe"
; What the app looks for to turn chat on (plugins/eql-chat/src/model.rs).
!define CHAT_SERVER "llama\llama-server.exe"

Name "${NAME}"
OutFile "${OUTFILE}"
BrandingText " "
InstallDir "$LOCALAPPDATA\${NAME}"
; An existing install is updated where it is. NSIS drops the quotes around the value.
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

; The same icon as the one in the exe (app/build.rs). Paths are relative to this file.
!define MUI_ICON "..\app\assets\icon.ico"
!define MUI_UNICON "..\app\assets\icon.ico"
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "安裝時會關掉正在跑的 ${NAME}。設定和已下載的翻譯模型會留著。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "TradChinese"

; Closes the app and its llama-server, but only the ones running from $INSTDIR.
; The path goes through the environment, so no character in it needs escaping. It can be missing:
; two installers started together may share a plugin folder, and the first to finish deletes it.
; Then nothing is closed, because every path starts with an empty one.
; Sysnative: this installer is 32-bit, and a 32-bit PowerShell cannot see where a 64-bit process runs from.
!macro StopApp
  DetailPrint "關掉正在跑的 ${NAME}"
  System::Call 'kernel32::SetEnvironmentVariable(t "EQL_INSTALL_DIR", t "$INSTDIR\")'
  nsExec::Exec `"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "Get-Process eql-dps,llama-server -ErrorAction SilentlyContinue | Where-Object { $$env:EQL_INSTALL_DIR -and $$_.Path -and $$_.Path.StartsWith($$env:EQL_INSTALL_DIR, 'OrdinalIgnoreCase') } | Stop-Process -Force -PassThru | Wait-Process -Timeout 15"`
  Pop $0
!macroend

; NSIS skips a file it cannot write when it runs silently, so every copy is checked.
; A silent install shows nothing, so the reason also goes to standard output (UTF-16) for rebuild.ps1.
!macro StopOnError what
  ${If} ${Errors}
    DetailPrint "安裝失敗：${what}"
    System::Call 'kernel32::GetStdHandle(i -11) p .r0'
    FileWriteUTF16LE $0 "${what}"
    SetErrorLevel 2
    Abort "安裝失敗：${what}"
  ${EndIf}
!macroend

; Writes a file, trying for 10 seconds: an exe can stay locked for a moment after its process ended.
; "try" sets the error flag instead of asking the user. The flag is still set if the last try fails,
; and the old file is then unchanged.
!macro WriteFile from name
  StrCpy $R0 0
  SetOverwrite try
  ${Do}
    ClearErrors
    File "/oname=${name}" "${from}"
    ${IfNot} ${Errors}
      ${ExitDo}
    ${EndIf}
    IntOp $R0 $R0 + 1
    ${If} $R0 >= 20
      SetErrors
      ${ExitDo}
    ${EndIf}
    Sleep 500
  ${Loop}
  SetOverwrite on
!macroend

; Renames a folder, trying for 10 seconds: an antivirus often has just unpacked files open for a
; moment, and a folder cannot be renamed until they are closed. Sets the error flag if it fails.
!macro MoveFolder from to
  StrCpy $R0 0
  ${Do}
    ClearErrors
    Rename "${from}" "${to}"
    ${IfNot} ${Errors}
      ${ExitDo}
    ${EndIf}
    IntOp $R0 $R0 + 1
    ${If} $R0 >= 20
      SetErrors
      ${ExitDo}
    ${EndIf}
    Sleep 500
  ${Loop}
!macroend

; Deletes a file (command "Delete") or a folder ("RMDir /r") of the program, trying for 10 seconds:
; a file can stay locked for a moment after its process ended. Stops the uninstall if it fails.
; Looks at whether the path is gone, not at the error flag: it may have been missing all along.
!macro DeleteOrStop command path what
  StrCpy $R0 0
  ${Do}
    ${command} "${path}"
    ${IfNot} ${FileExists} "${path}"
      ${ExitDo}
    ${EndIf}
    IntOp $R0 $R0 + 1
    ${If} $R0 >= 20
      DetailPrint "解除安裝失敗：刪不掉 ${what}，可能還在使用中"
      SetErrorLevel 2
      Abort "解除安裝失敗：刪不掉 ${what}，可能還在使用中"
    ${EndIf}
    Sleep 500
  ${Loop}
!macroend

Var IsUpdate

Section "${NAME}" SecApp
  SectionIn RO
  ; Over the Tauri version (only it writes MainBinaryName) counts as a first install.
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "MainBinaryName"
  ${If} $0 == ""
  ${AndIf} ${FileExists} "$INSTDIR\${APP_EXE}"
    StrCpy $IsUpdate 1
  ${EndIf}
  !insertmacro StopApp

  SetOutPath "$INSTDIR"
  !insertmacro WriteFile "${EXE}" "${APP_EXE}"
  !insertmacro StopOnError "寫不進 ${APP_EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  !insertmacro StopOnError "寫不進 uninstall.exe"

  ; Emptied first, so no text of an older release stays behind.
  RMDir /r "$INSTDIR\licenses"
  SetOutPath "$INSTDIR\licenses"
  ClearErrors
  File "/oname=EQL-DPS-LICENSE.txt" "..\LICENSE"
  File "licenses\*.*"
  !insertmacro StopOnError "寫不進授權文字"
  SetOutPath "$INSTDIR"
SectionEnd

Section /o "公會聊天翻譯" SecChat
  ; Unpacked next to the installed folder and swapped in after it: a failed update keeps the old
  ; one, and no file of an older release stays behind.
  RMDir /r "$INSTDIR\llama.new"
  SetOutPath "$INSTDIR\llama.new"
  ClearErrors
  File /r "${LLAMA_DIR}\*.*"
  !insertmacro StopOnError "寫不進 llama.cpp"
  SetOutPath "$INSTDIR"
SectionEnd

Section "-finish"
  ; Moved aside in one step, which fails as a whole while a file in it is open. Deleting it in
  ; place could stop halfway, and the next update would take the chat for not installed.
  RMDir /r "$INSTDIR\llama.old"
  ${If} ${FileExists} "$INSTDIR\llama\*.*"
    !insertmacro MoveFolder "$INSTDIR\llama" "$INSTDIR\llama.old"
    !insertmacro StopOnError "舊的 llama.cpp 還在使用中"
  ${EndIf}
  ${If} ${SectionIsSelected} ${SecChat}
    !insertmacro MoveFolder "$INSTDIR\llama.new" "$INSTDIR\llama"
    ${If} ${Errors}
      !insertmacro MoveFolder "$INSTDIR\llama.old" "$INSTDIR\llama"
      SetErrors
    ${EndIf}
    !insertmacro StopOnError "換不進新的 llama.cpp"
  ${EndIf}
  RMDir /r "$INSTDIR\llama.new"
  RMDir /r "$INSTDIR\llama.old"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "eql"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0

  ; What only the Tauri version wrote.
  DeleteRegValue HKCU "${UNINSTALL_KEY}" "MainBinaryName"
  DeleteRegKey HKCU "Software\eql\${NAME}"
  DeleteRegKey /ifempty HKCU "Software\eql"

  ; An update leaves the shortcut as the user has it, also when they deleted it.
  ${If} $IsUpdate != 1
    CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${APP_EXE}"
  ${EndIf}
SectionEnd

LangString DescApp ${LANG_TRADCHINESE} "傷害統計視窗。"
LangString DescChat ${LANG_TRADCHINESE} "內附 llama.cpp。第一次開啟時下載 4.7 GB 的模型，約佔 5 GB 顯示記憶體。"
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} $(DescApp)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecChat} $(DescChat)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ${If} ${FileExists} "$INSTDIR\${CHAT_SERVER}"
    !insertmacro SelectSection ${SecChat}
  ${EndIf}
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/CHAT=" $1
  ${IfNot} ${Errors}
    ${If} $1 == 1
      !insertmacro SelectSection ${SecChat}
    ${Else}
      !insertmacro UnselectSection ${SecChat}
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "un.${NAME}" UnApp
  SectionIn RO
  !insertmacro StopApp
  SetOutPath "$TEMP"
  ; What can be in use goes first. uninstall.exe, the uninstall key and the app data (the next
  ; section) are only deleted after it, so a stopped uninstall can be run again.
  !insertmacro DeleteOrStop "Delete" "$INSTDIR\${APP_EXE}" "${APP_EXE}"
  !insertmacro DeleteOrStop "RMDir /r" "$INSTDIR\llama" "llama.cpp"
  !insertmacro DeleteOrStop "RMDir /r" "$INSTDIR\llama.new" "llama.cpp"
  !insertmacro DeleteOrStop "RMDir /r" "$INSTDIR\llama.old" "llama.cpp"
  !insertmacro DeleteOrStop "RMDir /r" "$INSTDIR\licenses" "授權文字"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd

Section /o "un.刪除 app 資料（設定和已下載的模型）" UnData
  RMDir /r "$APPDATA\${BUNDLE_ID}"
  RMDir /r "$LOCALAPPDATA\${BUNDLE_ID}"
SectionEnd

Function un.onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/DATA=" $1
  ${IfNot} ${Errors}
  ${AndIf} $1 == 1
    !insertmacro SelectSection ${UnData}
  ${EndIf}
FunctionEnd
