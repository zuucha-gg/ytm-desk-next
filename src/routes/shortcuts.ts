export const shortcuts = [
  { action:'search', key:'k', modifier:true, keys:['Ctrl','K'], label:'搜索歌曲' },
  { action:'help', key:'h', modifier:true, keys:['Ctrl','H'], label:'打开快捷键面板' },
  { action:'play', key:' ', modifier:false, keys:['Space'], label:'播放或暂停' },
  { action:'previous', key:'arrowleft', modifier:true, keys:['Ctrl','←'], label:'上一首' },
  { action:'next', key:'arrowright', modifier:true, keys:['Ctrl','→'], label:'下一首' },
  { action:'back', key:'arrowleft', modifier:false, keys:['←'], label:'后退 5 秒' },
  { action:'forward', key:'arrowright', modifier:false, keys:['→'], label:'前进 5 秒' },
  { action:'theater', key:'f11', modifier:false, keys:['F11'], label:'进入或退出剧院模式' },
] as const;

export function matchShortcut(event: KeyboardEvent) {
  if (event.altKey || event.shiftKey || event.repeat || event.isComposing) return;
  const modifier = event.ctrlKey || event.metaKey;
  return shortcuts.find(shortcut => shortcut.key === event.key.toLowerCase() && shortcut.modifier === modifier);
}
