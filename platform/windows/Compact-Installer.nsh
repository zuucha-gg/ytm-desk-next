LangString MpvOffer ${LANG_ENGLISH} "Download the optional libmpv audio engine now? The official download is about 54 MiB and enables karaoke, pitch, and other advanced audio effects."
LangString MpvOffer ${LANG_SIMPCHINESE} "现在下载可选的 libmpv 音频引擎吗？官方组件约 54 MiB，可启用卡拉 OK、音高和其他高级音效。"
LangString MpvOffer ${LANG_TRADCHINESE} "現在下載選用的 libmpv 音訊引擎嗎？官方元件約 54 MiB，可啟用卡拉 OK、音高和其他進階音效。"
LangString MpvDownloadFailed ${LANG_ENGLISH} "libmpv could not be downloaded or verified. Windows native playback is ready. Run this setup again to retry."
LangString MpvDownloadFailed ${LANG_SIMPCHINESE} "libmpv 下载或校验失败。Windows 原生播放可正常使用，重新运行安装程序可重试。"
LangString MpvDownloadFailed ${LANG_TRADCHINESE} "libmpv 下載或驗證失敗。Windows 原生播放可正常使用，重新執行安裝程式可重試。"

!macro NSIS_HOOK_POSTINSTALL
  ${IfNot} ${FileExists} "$INSTDIR\tools\libmpv-2.dll"
    ${GetOptions} $CMDLINE "/WITHLIBMPV" $R8
    ${If} ${Errors}
      ClearErrors
      ${If} ${Silent}
        Goto compact_mpv_done
      ${EndIf}
      ${If} $PassiveMode = 1
        Goto compact_mpv_done
      ${EndIf}
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(MpvOffer)" IDNO compact_mpv_done
    ${EndIf}
    InitPluginsDir
    File "/oname=$PLUGINSDIR\SetupLibmpv.exe" "$%YTM_NEXT_LIBMPV_SETUP_HELPER%"
    DetailPrint "libmpv 0.42.0"
    nsExec::ExecToLog /TIMEOUT=180000 '"$PLUGINSDIR\SetupLibmpv.exe" "$INSTDIR\tools"'
    Pop $R8
    ${If} $R8 != 0
      DetailPrint "$(MpvDownloadFailed)"
      ${IfNot} ${Silent}
        ${If} $PassiveMode <> 1
          MessageBox MB_OK|MB_ICONEXCLAMATION "$(MpvDownloadFailed)"
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
  compact_mpv_done:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    Delete "$INSTDIR\tools\libmpv-2.dll"
    Delete "$INSTDIR\tools\libmpv-LICENSE.LGPL.txt"
    RMDir "$INSTDIR\tools"
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
