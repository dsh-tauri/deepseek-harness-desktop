; Deepseek Harness Desktop: 随包运行时的安装期解压。
;
; Windows 安装包把 node / pnpm / 内核各打成一个 .tgz 单文件（见
; `.github/actions/prepare-bundle-resources`）。NSIS 因此只处理三个文件，不再遍历
; 几万条深路径：此前 makensis 打不开
; `...\dsh-experimental-inspector\lib\devtools\models\issues_manager\descriptions\*.md`
; （Windows MAX_PATH 260）会让整个打包失败。
;
; 文件复制完成后解压到安装目录的 `dependencies\<name>`（清单的托管根是
; `$InstallDir/dependencies/<name>`），成功即删归档——安装完成后 `resources/` 里
; 不再保留副本，也不产生双份磁盘占用。解压失败不继续：缺内核的安装包装上也起不来。

!macro DshExtractBundledRuntime ARCHIVE TARGET LABEL
  ${If} ${FileExists} "$INSTDIR\resources\${ARCHIVE}"
    ${IfNot} ${FileExists} "$SYSDIR\tar.exe"
      MessageBox MB_ICONSTOP "$(DshBundleTarMissing)"
      Abort
    ${EndIf}
    CreateDirectory "$INSTDIR\dependencies\${TARGET}"
    DetailPrint "Extracting the bundled ${LABEL}"
    ClearErrors
    nsExec::ExecToStack `"$SYSDIR\tar.exe" -xzf "$INSTDIR\resources\${ARCHIVE}" -C "$INSTDIR\dependencies\${TARGET}"`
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
  !insertmacro DshExtractBundledRuntime "dsh-core.tgz" "dsh" "Harness core"
  !insertmacro DshExtractBundledRuntime "node.tgz" "node" "Node.js runtime"
  !insertmacro DshExtractBundledRuntime "pnpm.tgz" "pnpm" "pnpm"
!macroend

; 用 POSTUNINSTALL 而不是 PREUNINSTALL：后者在 `CheckIfAppIsRunning` 之前执行，
; 应用还占着 node_modules 里的文件时 RMDir /r 会删不干净。
!macro NSIS_HOOK_POSTUNINSTALL
  ; 解压出来的运行时不是 `File` 记录的文件，默认卸载流程删不到，这里整棵清掉；
  ; 再补一次 `RMDir` 免得卸载后留下一个空目录。
  RMDir /r "$INSTDIR\dependencies"
  RMDir "$INSTDIR"
!macroend
