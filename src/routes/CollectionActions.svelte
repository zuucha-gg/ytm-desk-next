<script lang="ts">
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import { Download, ListPlus, Play, Shuffle, SkipForward } from '@lucide/svelte';
  let { busy, downloading, play, shuffle, next, append, download }:
    { busy:boolean; downloading:boolean; play:()=>void; shuffle:()=>void; next:()=>void; append:()=>void; download:()=>void } = $props();
</script>

<div class="collection-actions" role="group" aria-label={t('合辑操作')}>
  <button class="primary" disabled={busy} onclick={play}><Play size={16}/> {t('播放全部')}</button>
  <button class="pill" disabled={busy} onclick={shuffle}><Shuffle size={16}/> {t('随机播放')}</button>
  <button class="pill" disabled={busy} onclick={next}><SkipForward size={16}/> {t('接下来播放')}</button>
  <button class="pill" disabled={busy} onclick={append}><ListPlus size={16}/> {t('加入队列')}</button>
  <button class="pill" disabled={downloading} onclick={download}><Download size={16}/> {t('下载全部')}</button>
</div>

<style>
  .collection-actions {display:flex; flex-wrap:wrap; gap:7px; margin:12px 0}
  button {display:inline-flex; align-items:center; gap:6px}
</style>
