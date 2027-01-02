<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import {
    ArrowLeft,
    Clock,
    Flame,
    History,
    Music2,
    PictureInPicture2,
    Play,
    RefreshCw,
    Search,
    ShieldCheck,
    ThumbsDown,
    ThumbsUp,
    Tv,
    X,
  } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  type VideoItem = {
    id: string;
    title: string;
    channel: string;
    views: string;
    published: string;
    duration: string;
    thumbnail: string;
  };

  type VideoStream = {
    label: string;
    url: string;
    mime: string;
    height: number;
  };

  type SponsorSegment = {
    start: number;
    end: number;
    category: string;
  };

  type VideoDetails = {
    id: string;
    title: string;
    channel: string;
    views: string;
    description: string;
    durationSec: number;
    thumbnail: string;
    streams: VideoStream[];
    hlsUrl?: string | null;
    fallbackEmbedUrl: string;
    likes?: number | null;
    dislikes?: number | null;
    sponsorSegments: SponsorSegment[];
    related: VideoItem[];
  };

  type MusicSong = { id: string; title: string; detail: string; cover: string };

  let {
    accountSignedIn = false,
    guestMode = false,
    translate: t = (s: string) => s,
    onBackToMusic,
    onOpenInMusic,
    onVideoPlay,
    onToast,
  }: {
    accountSignedIn?: boolean;
    guestMode?: boolean;
    translate?: Translate;
    onBackToMusic: () => void;
    onOpenInMusic: (song: MusicSong) => void;
    onVideoPlay?: () => void;
    onToast?: (msg: string) => void;
  } = $props();

  const HISTORY_KEY = 'ytm-video-history-v1';
  type Category = 'for_you' | 'subscriptions' | 'mv' | 'trending' | 'live' | 'anime' | 'gaming' | 'tech' | 'history';

  const canUseAccountFeed = $derived(accountSignedIn && !guestMode);

  const categories = $derived<{ id: Category; label: string }[]>([
    ...(canUseAccountFeed
      ? [
          { id: 'for_you' as Category, label: '为你推荐' },
          { id: 'subscriptions' as Category, label: '我的订阅' },
        ]
      : []),
    { id: 'mv', label: '推荐 MV' },
    { id: 'trending', label: '热门视频' },
    { id: 'live', label: 'Live 现场' },
    { id: 'anime', label: 'ACG / 动漫' },
    { id: 'gaming', label: '游戏音乐' },
    { id: 'tech', label: '科技 4K' },
    { id: 'history', label: '观看历史' },
  ]);

  let category = $state<Category>('mv');
  let accountFeedActive = $state(false);
  let searchQuery = $state('');
  let feed = $state<VideoItem[]>([]);
  let watchHistory = $state<VideoItem[]>(loadHistory());
  let loadingFeed = $state(false);
  let feedError = $state('');

  let active = $state<VideoDetails | null>(null);
  let loadingVideo = $state(false);
  let videoError = $state('');
  let selectedStreamIdx = $state(0);
  let useEmbedFallback = $state(false);
  let sponsorSkipEnabled = $state(true);
  let playbackRate = $state(1);
  let bestPartBusy = $state(false);
  let lastSkippedKey = '';
  let videoEl = $state<HTMLVideoElement | null>(null);

  function loadHistory(): VideoItem[] {
    try {
      const raw = JSON.parse(localStorage.getItem(HISTORY_KEY) ?? '[]');
      return Array.isArray(raw) ? raw.slice(0, 80) : [];
    } catch {
      return [];
    }
  }

  function recordVideoHistory(item: VideoItem) {
    watchHistory = [item, ...watchHistory.filter(x => x.id !== item.id)].slice(0, 80);
    try {
      localStorage.setItem(HISTORY_KEY, JSON.stringify(watchHistory));
    } catch {}
  }

  function formatCount(n: number | null | undefined): string {
    if (typeof n !== 'number' || !Number.isFinite(n)) return '—';
    if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
    if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
    return String(n);
  }

  function formatTime(sec: number): string {
    if (!Number.isFinite(sec) || sec < 0) return '0:00';
    const total = Math.floor(sec);
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${m}:${String(s).padStart(2, '0')}`;
  }

  async function loadFeed(targetCat: Category = category, customQuery?: string) {
    if (targetCat === 'history' && !customQuery) {
      accountFeedActive = false;
      feed = watchHistory;
      feedError = '';
      return;
    }
    loadingFeed = true;
    feedError = '';
    try {
      if (!customQuery?.trim() && (targetCat === 'for_you' || targetCat === 'subscriptions')) {
        const rows = await invoke<VideoItem[]>('video_account_feed', {
          tab: targetCat === 'subscriptions' ? 'subscriptions' : 'home',
        });
        if (rows.length > 0) {
          accountFeedActive = true;
          feed = rows;
          return;
        }
        accountFeedActive = false;
        if (targetCat === 'for_you') {
          category = 'mv';
          feed = await invoke<VideoItem[]>('video_feed', { category: 'mv', query: null });
          return;
        }
        feed = [];
        return;
      }
      accountFeedActive = false;
      const rows = await invoke<VideoItem[]>('video_feed', {
        category: targetCat,
        query: customQuery?.trim() ? customQuery.trim() : null,
      });
      feed = rows;
    } catch (e) {
      accountFeedActive = false;
      feedError = String(e);
    } finally {
      loadingFeed = false;
    }
  }

  async function openVideo(item: VideoItem) {
    onVideoPlay?.();
    loadingVideo = true;
    videoError = '';
    lastSkippedKey = '';
    selectedStreamIdx = 0;
    useEmbedFallback = false;
    recordVideoHistory(item);
    try {
      const details = await invoke<VideoDetails>('video_details', { videoId: item.id });
      active = details;
      if (!details.streams.length) {
        useEmbedFallback = true;
      }
    } catch (e) {
      videoError = String(e);
      active = {
        id: item.id,
        title: item.title,
        channel: item.channel,
        views: item.views,
        description: '',
        durationSec: 0,
        thumbnail: item.thumbnail,
        streams: [],
        hlsUrl: null,
        fallbackEmbedUrl: `https://www.youtube-nocookie.com/embed/${item.id}?autoplay=1&rel=0`,
        likes: null,
        dislikes: null,
        sponsorSegments: [],
        related: [],
      };
      useEmbedFallback = true;
    } finally {
      loadingVideo = false;
    }
  }

  function handleVideoTimeUpdate() {
    if (!sponsorSkipEnabled || !videoEl || !active?.sponsorSegments.length) return;
    const now = videoEl.currentTime;
    for (const seg of active.sponsorSegments) {
      if (now >= seg.start && now < seg.end - 0.35) {
        const key = `${active.id}:${seg.start}:${seg.end}`;
        if (lastSkippedKey !== key) {
          lastSkippedKey = key;
          videoEl.currentTime = seg.end;
          onToast?.(t('SponsorBlock 已跳过片段 (%s)').replace('%s', seg.category));
        }
        break;
      }
    }
  }

  async function jumpToBestPart() {
    if (!active || bestPartBusy) return;
    bestPartBusy = true;
    try {
      const sec = await invoke<number | null>('track_best_part', { videoId: active.id }).catch(() => null);
      const total = videoEl?.duration || active.durationSec || 0;
      const target = sec !== null && sec > 2 && (!total || sec < total - 5)
        ? sec
        : total > 20 ? Math.round(total * 0.32) : 0;
      if (videoEl && target > 0) {
        videoEl.currentTime = target;
        onToast?.(t('已跳至高潮片段 %s').replace('%s', formatTime(target)));
      } else {
        onToast?.(t('暂未检测到高潮片段'));
      }
    } finally {
      bestPartBusy = false;
    }
  }

  async function togglePiP() {
    if (!videoEl) return;
    try {
      if (document.pictureInPictureElement) {
        await document.exitPictureInPicture();
      } else if (videoEl.requestPictureInPicture) {
        await videoEl.requestPictureInPicture();
      }
    } catch {}
  }

  function openCurrentInMusicMode() {
    if (!active) return;
    if (videoEl && !videoEl.paused) videoEl.pause();
    onOpenInMusic({
      id: active.id,
      title: active.title,
      detail: active.channel,
      cover: active.thumbnail,
    });
  }

  $effect(() => {
    if (videoEl) {
      videoEl.playbackRate = playbackRate;
    }
  });

  onMount(() => {
    const initial: Category = canUseAccountFeed ? 'for_you' : 'mv';
    category = initial;
    void loadFeed(initial);
  });
</script>

<div class="video-mode">
  <header class="vm-header">
    <div class="vm-brand">
      <Tv size={20} />
      <div>
        <h2>{t('视频模式')} <span class="vm-badge">Prototype</span></h2>
        <small>{t('无广告直连播放 · SponsorBlock 自动跳过 · Return YouTube Dislike · 一键切音乐模式')}</small>
      </div>
    </div>
    <div class="vm-header-actions">
      <form
        class="vm-search"
        onsubmit={e => {
          e.preventDefault();
          active = null;
          void loadFeed(category, searchQuery);
        }}
      >
        <Search size={15} />
        <input
          type="search"
          bind:value={searchQuery}
          placeholder={t('搜索 YouTube 视频、MV 或 Live 现场…')}
          aria-label={t('搜索 YouTube 视频')}
        />
        {#if searchQuery}
          <button type="button" class="vm-clear" onclick={() => { searchQuery = ''; void loadFeed(category); }}><X size={14} /></button>
        {/if}
      </form>
      <button class="pill" onclick={onBackToMusic}>
        <Music2 size={15} /> {t('切回音乐模式')}
      </button>
    </div>
  </header>

  {#if active}
    <div class="vm-watch-layout">
      <div class="vm-watch-main">
        <div class="vm-watch-top">
          <button class="pill" onclick={() => { active = null; }}>
            <ArrowLeft size={15} /> {t('返回视频列表')}
          </button>
          <div class="vm-watch-controls">
            {#if active.streams.length && !useEmbedFallback}
              <select
                class="vm-select"
                aria-label={t('画质')}
                value={selectedStreamIdx}
                onchange={e => {
                  const tPos = videoEl?.currentTime ?? 0;
                  selectedStreamIdx = Number(e.currentTarget.value);
                  setTimeout(() => {
                    if (videoEl && tPos > 0) {
                      videoEl.currentTime = tPos;
                      void videoEl.play().catch(() => {});
                    }
                  }, 150);
                }}
              >
                {#each active.streams as s, idx (s.label)}
                  <option value={idx}>{s.label}</option>
                {/each}
              </select>
              <select
                class="vm-select"
                aria-label={t('倍速')}
                value={playbackRate}
                onchange={e => { playbackRate = Number(e.currentTarget.value); }}
              >
                {#each [0.5, 0.75, 1, 1.25, 1.5, 2] as r}
                  <option value={r}>{r}x</option>
                {/each}
              </select>
              <button class="pill" onclick={() => void togglePiP()} title={t('画中画')}>
                <PictureInPicture2 size={14} /> PiP
              </button>
            {/if}
            <button
              class="pill"
              onclick={() => { useEmbedFallback = !useEmbedFallback; }}
              title={t('在直连无广告流与内嵌播放器之间切换')}
            >
              {t(useEmbedFallback ? '尝试直连流' : '切内嵌播放')}
            </button>
          </div>
        </div>

        <div class="vm-player-box">
          {#if loadingVideo}
            <div class="vm-player-loading">{t('正在解析无广告视频流…')}</div>
          {:else if !useEmbedFallback && active.streams[selectedStreamIdx]}
            <!-- svelte-ignore a11y_media_has_caption -->
            <video
              bind:this={videoEl}
              class="vm-video"
              src={active.streams[selectedStreamIdx].url}
              poster={active.thumbnail}
              controls
              autoplay
              playsinline
              ontimeupdate={handleVideoTimeUpdate}
              onplay={() => onVideoPlay?.()}
              onerror={() => {
                useEmbedFallback = true;
                onToast?.(t('直连流受限，已自动切换为无 Cookie 内嵌播放器'));
              }}
            ></video>
          {:else}
            <iframe
              class="vm-iframe"
              src={active.fallbackEmbedUrl}
              title={active.title}
              allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; fullscreen"
              allowfullscreen
            ></iframe>
          {/if}
        </div>

        <div class="vm-meta-card">
          <h3>{active.title}</h3>
          <div class="vm-meta-row">
            <span class="vm-channel">{active.channel}</span>
            {#if active.views}<span class="vm-muted">{active.views}</span>{/if}
            <div class="vm-votes">
              <span class="vm-vote-pill"><ThumbsUp size={14} /> {formatCount(active.likes)}</span>
              <span class="vm-vote-pill dislike" title="Return YouTube Dislike"><ThumbsDown size={14} /> {formatCount(active.dislikes)}</span>
            </div>
          </div>

          <div class="vm-action-bar">
            <button class="pill primary" onclick={openCurrentInMusicMode}>
              <Music2 size={15} /> {t('切到音乐模式听这首')}
            </button>
            {#if !useEmbedFallback}
              <button class="pill" disabled={bestPartBusy} onclick={() => void jumpToBestPart()}>
                <Flame size={15} /> {t(bestPartBusy ? '定位中…' : '跳到高潮')}
              </button>
            {/if}
            <button
              class="pill"
              aria-pressed={sponsorSkipEnabled}
              onclick={() => { sponsorSkipEnabled = !sponsorSkipEnabled; }}
            >
              <ShieldCheck size={15} />
              SponsorBlock {active.sponsorSegments.length ? `(${active.sponsorSegments.length})` : ''}
            </button>
          </div>

          {#if videoError}
            <p class="vm-error">{videoError}</p>
          {/if}
          {#if active.description}
            <p class="vm-desc">{active.description}</p>
          {/if}
        </div>
      </div>

      <aside class="vm-related">
        <h4>{t('接下来播放')}</h4>
        <div class="vm-related-list">
          {#each active.related as rel (rel.id)}
            <button class="vm-rel-card" onclick={() => void openVideo(rel)}>
              <div class="vm-rel-thumb">
                <img src={rel.thumbnail} alt="" loading="lazy" />
                {#if rel.duration}<span>{rel.duration}</span>{/if}
              </div>
              <div class="vm-rel-meta">
                <strong>{rel.title}</strong>
                <small>{rel.channel}</small>
                {#if rel.views}<small>{rel.views}</small>{/if}
              </div>
            </button>
          {/each}
        </div>
      </aside>
    </div>
  {:else}
    <div class="vm-chips">
      {#each categories as cat (cat.id)}
        <button
          class="pill"
          class:active={category === cat.id}
          onclick={() => {
            category = cat.id;
            searchQuery = '';
            void loadFeed(cat.id);
          }}
        >
          {#if cat.id === 'history'}<History size={14} />{/if}
          {t(cat.label)}
        </button>
      {/each}
      <button class="icon" title={t('刷新')} aria-label={t('刷新')} disabled={loadingFeed} onclick={() => void loadFeed(category, searchQuery)}>
        <RefreshCw size={15} />
      </button>
    </div>

    {#if loadingFeed && !feed.length}
      <p class="vm-status">{t(category === 'for_you' || category === 'subscriptions' ? '正在读取你的 YouTube 账号推荐…' : '正在加载 YouTube 视频…')}</p>
    {:else if feedError}
      <p class="vm-status error">{feedError}</p>
    {:else if !feed.length}
      <p class="vm-status">{t(category === 'history' ? '还没有视频观看历史。' : category === 'subscriptions' ? '暂未读取到订阅频道视频，请确认已登录 YouTube 账号。' : '暂无视频结果，试试搜索关键词。')}</p>
    {:else}
      {#if !canUseAccountFeed && category !== 'history' && !searchQuery}
        <p class="vm-hint">{t('当前为公共推荐 · 登录 YouTube 账号（非游客模式）后可自动显示你的专属首页推荐与订阅。')}</p>
      {:else if accountFeedActive}
        <p class="vm-hint ok">{t(category === 'subscriptions' ? '已同步你的 YouTube 账号订阅流' : '已同步你的 YouTube 账号个性化推荐')}</p>
      {/if}
      <div class="vm-grid">
        {#each feed as item (item.id)}
          <button class="vm-card" onclick={() => void openVideo(item)}>
            <div class="vm-thumb">
              <img src={item.thumbnail} alt="" loading="lazy" />
              {#if item.duration}<span class="vm-dur"><Clock size={11} /> {item.duration}</span>{/if}
              <span class="vm-play-badge"><Play size={16} fill="currentColor" /></span>
            </div>
            <strong>{item.title}</strong>
            <small>{item.channel}</small>
            {#if item.views || item.published}
              <small class="vm-sub">{[item.views, item.published].filter(Boolean).join(' · ')}</small>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .video-mode {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 4px 8px 28px;
  }
  .vm-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
  }
  .vm-brand {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .vm-brand h2 {
    margin: 0;
    font-size: 20px;
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .vm-badge {
    font-size: 11px;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
    border: 1px solid color-mix(in srgb, var(--accent) 40%, transparent);
  }
  .vm-brand small {
    display: block;
    color: var(--muted);
    font-size: 12px;
    margin-top: 2px;
  }
  .vm-header-actions {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .vm-search {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    height: 36px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    min-width: 240px;
  }
  .vm-search input {
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    width: 210px;
  }
  .vm-clear {
    background: transparent;
    border: 0;
    color: var(--muted);
    cursor: pointer;
    display: inline-flex;
    padding: 2px;
  }
  .vm-chips {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .vm-chips .pill.active {
    background: var(--accent);
    color: var(--on-accent);
    border-color: transparent;
  }
  .vm-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(248px, 1fr));
    gap: 16px;
  }
  .vm-card {
    display: flex;
    flex-direction: column;
    gap: 6px;
    text-align: left;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 10px;
    color: var(--ink);
    cursor: pointer;
    transition: transform 0.14s ease, border-color 0.14s ease;
  }
  .vm-card:hover {
    transform: translateY(-2px);
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
  }
  .vm-thumb {
    position: relative;
    width: 100%;
    aspect-ratio: 16 / 9;
    border-radius: 10px;
    overflow: hidden;
    background: #0e0e12;
  }
  .vm-thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .vm-dur {
    position: absolute;
    right: 6px;
    bottom: 6px;
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 2px 6px;
    border-radius: 6px;
    background: rgba(0, 0, 0, 0.78);
    color: #fff;
    font-size: 11px;
    font-weight: 600;
  }
  .vm-play-badge {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.28);
    color: #fff;
    opacity: 0;
    transition: opacity 0.14s ease;
  }
  .vm-card:hover .vm-play-badge {
    opacity: 1;
  }
  .vm-card strong {
    font-size: 13.5px;
    line-height: 1.35;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .vm-card small {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vm-sub {
    opacity: 0.8;
  }
  .vm-watch-layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 320px;
    gap: 18px;
    align-items: start;
  }
  @media (max-width: 1040px) {
    .vm-watch-layout {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .vm-watch-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    margin-bottom: 10px;
  }
  .vm-watch-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .vm-select {
    height: 32px;
    padding: 0 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font: inherit;
    font-size: 12.5px;
  }
  .vm-player-box {
    width: 100%;
    aspect-ratio: 16 / 9;
    border-radius: 16px;
    overflow: hidden;
    background: #000;
    border: 1px solid var(--border);
    display: grid;
    place-items: center;
  }
  .vm-video,
  .vm-iframe {
    width: 100%;
    height: 100%;
    border: 0;
    display: block;
    background: #000;
  }
  .vm-player-loading {
    color: #fff;
    font-size: 14px;
    opacity: 0.8;
  }
  .vm-meta-card {
    margin-top: 14px;
    padding: 16px;
    border-radius: 16px;
    border: 1px solid var(--border);
    background: var(--card);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .vm-meta-card h3 {
    margin: 0;
    font-size: 18px;
    line-height: 1.35;
  }
  .vm-meta-row {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    font-size: 13px;
  }
  .vm-channel {
    font-weight: 600;
  }
  .vm-muted {
    color: var(--muted);
  }
  .vm-votes {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin-left: auto;
  }
  .vm-vote-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--selected);
    font-size: 12px;
    font-weight: 600;
  }
  .vm-vote-pill.dislike {
    color: #f87171;
  }
  .vm-action-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .vm-desc {
    margin: 4px 0 0;
    font-size: 12.5px;
    color: var(--muted);
    white-space: pre-wrap;
    line-height: 1.5;
    max-height: 140px;
    overflow-y: auto;
  }
  .vm-related h4 {
    margin: 0 0 10px;
    font-size: 14px;
    color: var(--muted);
  }
  .vm-related-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .vm-rel-card {
    display: flex;
    gap: 10px;
    text-align: left;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 8px;
    color: var(--ink);
    cursor: pointer;
  }
  .vm-rel-card:hover {
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
  }
  .vm-rel-thumb {
    position: relative;
    width: 120px;
    aspect-ratio: 16 / 9;
    border-radius: 8px;
    overflow: hidden;
    flex: 0 0 auto;
    background: #000;
  }
  .vm-rel-thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .vm-rel-thumb span {
    position: absolute;
    right: 4px;
    bottom: 4px;
    padding: 1px 5px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.78);
    color: #fff;
    font-size: 10px;
  }
  .vm-rel-meta {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .vm-rel-meta strong {
    font-size: 12.5px;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .vm-rel-meta small {
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vm-status {
    color: var(--muted);
    font-size: 14px;
    padding: 18px 4px;
  }
  .vm-hint {
    margin: -4px 0 2px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .vm-hint.ok {
    color: var(--accent);
  }
  .vm-status.error,
  .vm-error {
    color: #f87171;
  }
</style>
