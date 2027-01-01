<script lang="ts">
  import Artwork from '../Artwork.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { ChevronDown, ChevronUp, Compass, Disc3, Flame, Play, RefreshCw, Sparkles } from '@lucide/svelte';
  import type { Translate } from '../i18n';
  import { contextTrigger, showCollectionContextMenu, showTrackContextMenu } from './context-menu';

  type Card = {
    id: string;
    title: string;
    detail: string;
    cover: string;
    coverAlternatives?: string[];
    kind?: string;
    artistId?: string;
  };
  type Shelf = { title: string; items: Card[] };
  type Section = 'explore' | 'charts' | 'moods' | 'releases' | 'reels';

  let {
    busy = false,
    onplay,
    onopenartist,
    onopencollection,
    translate: t = (s: string) => s,
  }: {
    busy?: boolean;
    onplay: (song: Card) => void;
    onopenartist?: (idOrName: string, isId?: boolean, videoId?: string) => void;
    onopencollection?: (item: Card) => void;
    translate?: Translate;
  } = $props();

  let section = $state<Section>('explore');
  let loading = $state(false);
  let error = $state('');
  let cache = $state<Partial<Record<Section, Shelf[]>>>({});
  let reelIndex = $state(0);
  const shelves = $derived(cache[section] ?? []);
  const reelTracks = $derived.by(() => {
    const seen = new Set<string>();
    const out: Card[] = [];
    for (const key of ['charts', 'explore', 'releases'] as const) {
      for (const shelf of cache[key] ?? []) {
        for (const item of shelf.items) {
          if (/^[\w-]{11}$/.test(item.id) && !seen.has(item.id)) {
            seen.add(item.id);
            out.push(item);
          }
        }
      }
    }
    return out;
  });

  function stepReel(delta: number) {
    if (!reelTracks.length) return;
    reelIndex = (reelIndex + delta + reelTracks.length) % reelTracks.length;
    const item = reelTracks[reelIndex];
    if (item) onplay(item);
  }

  const tabs: { id: Section; label: string }[] = [
    { id: 'explore', label: '探索概览' },
    { id: 'reels', label: '刷歌流' },
    { id: 'charts', label: '排行榜 Charts' },
    { id: 'moods', label: '心情与流派' },
    { id: 'releases', label: '新歌发行' },
  ];

  async function loadSection(target: Section, force = false) {
    if (target === 'reels') {
      if (!cache.charts?.length || force) await loadSection('charts', force);
      if (!cache.explore?.length) await loadSection('explore', false);
      if (reelTracks.length && reelIndex >= reelTracks.length) reelIndex = 0;
      return;
    }
    if (!force && cache[target]?.length) return;
    loading = true;
    error = '';
    try {
      const rows = await invoke<Shelf[]>('browse_explore_section', { section: target });
      cache = { ...cache, [target]: rows };
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  function handleCardClick(item: Card) {
    if (item.kind === 'artist' || item.id.startsWith('UC')) {
      onopenartist?.(item.artistId || item.id, true);
      return;
    }
    if (item.id.startsWith('VL') || item.id.startsWith('MPRE') || item.kind === 'album' || item.kind === 'playlist') {
      onopencollection?.(item);
      return;
    }
    if (/^[\w-]{11}$/.test(item.id)) {
      onplay(item);
      return;
    }
    onopencollection?.(item);
  }

  onMount(() => {
    void loadSection('explore');
  });
</script>

<div class="explore-page">
  <header class="explore-head">
    <div class="explore-title">
      <Compass size={22} />
      <div>
        <h2>{t('探索与榜单')}</h2>
        <p>{t('浏览 YouTube Music 排行榜、心情流派与最新发行')}</p>
      </div>
    </div>
    <div class="explore-tabs" role="tablist" aria-label={t('探索与榜单')}>
      {#each tabs as tab (tab.id)}
        <button
          role="tab"
          aria-selected={section === tab.id}
          class="pill"
          class:active={section === tab.id}
          onclick={() => {
            section = tab.id;
            void loadSection(tab.id);
          }}
        >
          {#if tab.id === 'charts'}<Flame size={14} />{:else if tab.id === 'moods'}<Sparkles size={14} />{:else if tab.id === 'releases'}<Disc3 size={14} />{:else}<Compass size={14} />{/if}
          {t(tab.label)}
        </button>
      {/each}
      <button
        class="icon"
        title={t('刷新')}
        aria-label={t('刷新')}
        disabled={loading}
        onclick={() => void loadSection(section, true)}
      >
        <RefreshCw size={15} />
      </button>
    </div>
  </header>

  {#if section === 'reels'}
    {#if loading && !reelTracks.length}
      <p class="explore-status">{t('正在加载探索内容...')}</p>
    {:else if !reelTracks.length}
      <p class="explore-status">{t('暂无可刷的推荐歌曲，请点击刷新重试。')}</p>
    {:else}
      {@const currentReel = reelTracks[Math.min(reelIndex, reelTracks.length - 1)]}
      <div
        class="reels-stage"
        onwheel={e => {
          if (Math.abs(e.deltaY) < 28) return;
          e.preventDefault();
          stepReel(e.deltaY > 0 ? 1 : -1);
        }}
      >
        <div class="reel-card">
          <div class="reel-bg" style={currentReel.cover ? `background-image:url(${currentReel.cover})` : ''}></div>
          <div class="reel-content">
            <div class="reel-art"><Artwork item={currentReel} /></div>
            <div class="reel-meta">
              <span class="reel-counter">{reelIndex + 1} / {reelTracks.length}</span>
              <h3>{currentReel.title}</h3>
              <p>{currentReel.detail}</p>
              <div class="reel-actions">
                <button class="pill primary" disabled={busy} onclick={() => onplay(currentReel)}>
                  <Play size={15} fill="currentColor" /> {t('立即试听')}
                </button>
                {#if currentReel.detail}
                  <button class="pill" onclick={() => onopenartist?.(currentReel.detail, false, currentReel.id)}>
                    {t('打开歌手页面')}
                  </button>
                {/if}
              </div>
            </div>
          </div>
          <div class="reel-nav">
            <button class="icon" title={t('上一首推荐')} aria-label={t('上一首推荐')} onclick={() => stepReel(-1)}>
              <ChevronUp size={20} />
            </button>
            <button class="icon" title={t('下一首推荐')} aria-label={t('下一首推荐')} onclick={() => stepReel(1)}>
              <ChevronDown size={20} />
            </button>
          </div>
        </div>
      </div>
    {/if}
  {:else if loading && !shelves.length}
    <p class="explore-status">{t('正在加载探索内容...')}</p>
  {:else if error}
    <p class="explore-status error">{error}</p>
  {:else if !shelves.length}
    <p class="explore-status">{t('暂无可展示的探索栏目，请稍后重试。')}</p>
  {:else}
    {#each shelves as shelf, sIdx (`${section}-${sIdx}-${shelf.title}`)}
      <section class="explore-shelf">
        <h3>{shelf.title}</h3>
        <div class="explore-grid">
          {#each shelf.items as item, iIdx (`${item.id}-${iIdx}`)}
            <button
              class="explore-card"
              disabled={busy}
              use:contextTrigger={() => coords => {
                if (item.kind && item.kind !== 'song' && item.kind !== 'video') {
                  showCollectionContextMenu(coords, item, { onOpen: () => handleCardClick(item) });
                } else {
                  showTrackContextMenu(coords, item);
                }
              }}
              onclick={() => handleCardClick(item)}
            >
              <div class="explore-art">
                <Artwork {item} />
                {#if /^[\w-]{11}$/.test(item.id)}
                  <span class="explore-play"><Play size={15} fill="currentColor" /></span>
                {/if}
              </div>
              <strong title={item.title}>{t(item.title)}</strong>
              <small title={item.detail}>{item.detail ? t(item.detail) : (item.kind === 'artist' ? t('艺人') : '')}</small>
            </button>
          {/each}
        </div>
      </section>
    {/each}
  {/if}
</div>

<style>
  .explore-page { height: 100%; overflow: auto; padding: 18px var(--pad) 34px; display: flex; flex-direction: column; gap: 20px; }
  .explore-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 12px; }
  .explore-title { display: flex; align-items: center; gap: 12px; }
  .explore-title h2 { margin: 0; font-size: 20px; }
  .explore-title p { margin: 2px 0 0; font-size: 12px; color: var(--muted); }
  .explore-tabs { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .explore-tabs .pill.active { background: var(--accent); color: var(--on-accent); border-color: transparent; }
  .explore-status { color: var(--muted); font-size: 13px; padding: 24px 0; }
  .explore-status.error { color: #ff8a8a; }
  .explore-shelf h3 { margin: 0 0 10px; font-size: 15px; }
  .explore-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 12px; }
  .explore-card {
    display: flex; flex-direction: column; gap: 6px; padding: 10px; border-radius: var(--card-corner);
    background: color-mix(in srgb, var(--surface) 78%, transparent); border: 1px solid var(--border);
    text-align: left; cursor: pointer; transition: background .15s ease, transform .15s ease;
  }
  .explore-card:hover { background: var(--hover); transform: translateY(-2px); }
  .explore-art { position: relative; width: 100%; aspect-ratio: 1; border-radius: calc(var(--card-corner) * .8); overflow: hidden; }
  .explore-play {
    position: absolute; right: 8px; bottom: 8px; width: 32px; height: 32px; border-radius: 50%;
    background: var(--accent); color: var(--on-accent); display: grid; place-items: center;
    opacity: 0; transition: opacity .15s ease;
  }
  .explore-card:hover .explore-play { opacity: 1; }
  .explore-card strong { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .explore-card small { font-size: 11px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .reels-stage {
    display: grid;
    place-items: center;
    padding: 8px 0 24px;
  }
  .reel-card {
    position: relative;
    width: min(760px, 100%);
    min-height: 360px;
    border-radius: 22px;
    overflow: hidden;
    border: 1px solid var(--border);
    background: var(--card);
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 28px;
    gap: 24px;
  }
  .reel-bg {
    position: absolute;
    inset: -24px;
    background-size: cover;
    background-position: center;
    filter: blur(36px) saturate(1.4) brightness(0.42);
    transform: scale(1.1);
    pointer-events: none;
  }
  .reel-content {
    position: relative;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: 24px;
    min-width: 0;
    flex: 1;
  }
  .reel-art {
    width: 210px;
    height: 210px;
    border-radius: 16px;
    overflow: hidden;
    flex: 0 0 auto;
    box-shadow: 0 18px 42px rgba(0, 0, 0, 0.45);
  }
  .reel-meta {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .reel-counter {
    font-size: 12px;
    font-weight: 600;
    color: var(--accent);
    letter-spacing: 0.04em;
  }
  .reel-meta h3 {
    margin: 0;
    font-size: 24px;
    line-height: 1.25;
  }
  .reel-meta p {
    margin: 0;
    color: var(--muted);
    font-size: 14px;
  }
  .reel-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 8px;
  }
  .reel-nav {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
</style>
