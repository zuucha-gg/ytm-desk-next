<script lang="ts">
  import Artwork from '../Artwork.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { Compass, Disc3, Flame, Play, RefreshCw, Sparkles } from '@lucide/svelte';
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
  type Section = 'explore' | 'charts' | 'moods' | 'releases';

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
  const shelves = $derived(cache[section] ?? []);

  const tabs: { id: Section; label: string }[] = [
    { id: 'explore', label: '探索概览' },
    { id: 'charts', label: '排行榜 Charts' },
    { id: 'moods', label: '心情与流派' },
    { id: 'releases', label: '新歌发行' },
  ];

  async function loadSection(target: Section, force = false) {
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

  {#if loading && !shelves.length}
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
</style>
