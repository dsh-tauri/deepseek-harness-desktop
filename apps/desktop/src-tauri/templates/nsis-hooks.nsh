; Deepseek Harness Desktop: 随包运行时的安装期解压。
;
; Windows 安装包把 node / pnpm / 内核各打成一个 .tgz 单文件（见
; `.github/actions/prepare-bundle-resources`）。NSIS 因此只处理三个文件，不再遍历
; 几万条深路径：此前 makensis 打不开
; `...\dsh-experimental-inspector\lib\devtools\models\issues_manager\descriptions\*.md`
; （Windows MAX_PATH 260）会让整个打包失败。
;
; 文件复制完成后解压到安装目录的 `resources\<name>`（清单的托管根是
; `$Resources/<name>`，与 macOS/Linux 的布局一致），成功即删归档——安装完成后
; `resources/` 里不再保留副本，也不产生双份磁盘占用。解压失败不继续：缺内核的安装包装上也起不来。

!macro DshExtractBundledRuntime ARCHIVE TARGET LABEL
  ${If} ${FileExists} "$INSTDIR\resources\${ARCHIVE}"
    ${IfNot} ${FileExists} "$SYSDIR\tar.exe"
      MessageBox MB_ICONSTOP "$(DshBundleTarMissing)"
      Abort
    ${EndIf}
    CreateDirectory "$INSTDIR\resources\${TARGET}"
    DetailPrint "Extracting the bundled ${LABEL}"
    ClearErrors
    nsExec::ExecToStack `"$SYSDIR\tar.exe" -xzf "$INSTDIR\resources\${ARCHIVE}" -C "$INSTDIR\resources\${TARGET}"`
    Pop $R0
    Pop $R1
    ${If} $R0 != 0
      DetailPrint "tar exited with $R0"
      MessageBox MB_ICONSTOP "$(DshBundleExtractFailed)"
      Abort
    ${EndIf}
    Delete "$INSTDIR\resources\${ARCHIVE}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro DshExtractBundledRuntime "dsh.tgz" "dsh" "Harness core"
  !insertmacro DshExtractBundledRuntime "node.tgz" "node" "Node.js runtime"
  !insertmacro DshExtractBundledRuntime "pnpm.tgz" "pnpm" "pnpm"
!macroend

; 用 POSTUNINSTALL 而不是 PREUNINSTALL：后者在 `CheckIfAppIsRunning` 之前执行，
; 应用还占着 node_modules 里的文件时 RMDir /r 会删不干净。
!macro NSIS_HOOK_POSTUNINSTALL
  ; 解压出来的运行时不是 `File` 记录的文件，默认卸载流程删不到，这里只清掉这三个
  ; 运行时目录；`resources` 与安装目录仅在空了之后才移除，不碰用户数据。
  RMDir /r "$INSTDIR\resources\dsh"
  RMDir /r "$INSTDIR\resources\node"
  RMDir /r "$INSTDIR\resources\pnpm"
  RMDir "$INSTDIR\resources"
  RMDir "$INSTDIR"
!macroend
