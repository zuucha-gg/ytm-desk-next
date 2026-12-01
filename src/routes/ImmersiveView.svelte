<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import {
    Disc3,
    Languages,
    Mic2,
    Minimize2,
    Pause,
    Play,
    SkipBack,
    SkipForward,
    Sparkles,
    Type,
    Waves,
  } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  type TimedWord = { text: string; start: number; end: number };
  type ImmersiveLine = {
    time: number;
    text: string;
    translation?: string;
    romanization?: string;
    words?: TimedWord[];
    romanizationWords?: TimedWord[];
  };

  let {
    title,
    artist,
    artwork = '',
    playing = false,
    position = 0,
    duration = 0,
    lyricFrame = 0,
    lyricOffset = 0,
    lines = [],
    activeLineIndex = -1,
    showRomanization = true,
    showTranslation = true,
    enhancedLyrics = true,
    aiKaraokeActive = false,
    vocalMix = 0,
    songId = '',
    pitchShift = 0,
    initialPitchStudio = false,
    hasTitlebar = false,
    translate: t = (s: string) => s,
    ontoggle,
    onprev,
    onnext,
    onseek,
    ontoggleromanization,
    ontoggletranslation,
    ontogglekaraoke,
    onvocalmix,
    onclose,
  }: {
    title: string;
    artist: string;
    artwork?: string;
    playing: boolean;
    position: number;
    duration: number;
    lyricFrame?: number;
    lyricOffset?: number;
    lines: ImmersiveLine[];
    activeLineIndex: number;
    showRomanization?: boolean;
    showTranslation?: boolean;
    enhancedLyrics?: boolean;
    aiKaraokeActive?: boolean;
    vocalMix?: number;
    songId?: string;
    pitchShift?: number;
    initialPitchStudio?: boolean;
    hasTitlebar?: boolean;
    translate?: Translate;
    ontoggle: () => void;
    onprev: () => void;
    onnext: () => void;
    onseek: (sec: number) => void;
    ontoggleromanization?: () => void;
    ontoggletranslation?: () => void;
    ontogglekaraoke?: () => void;
    onvocalmix?: (ratio: number) => void;
    onclose: () => void;
  } = $props();

  type VizMode = 'bars' | 'wave' | 'ring';
  let vizMode = $state<VizMode>('bars');
  let vinylMode = $state(true);
  let pitchStudioOpen = $state(false);
  $effect(() => {
    if (initialPitchStudio) pitchStudioOpen = true;
  });
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let lyricBoxEl = $state<HTMLDivElement | null>(null);
  let bassPulse = $state(0);
  let rafId = 0;
  let pollTimer = 0;
  let pollingBusy = false;
  const barCount = 48;
  const targetBands = new Float32Array(barCount);
  const smooth = new Float32Array(barCount);

  function fmt(sec: number): string {
    const s = Math.max(0, Math.floor(sec || 0));
    const m = Math.floor(s / 60);
    const r = s % 60;
    return `${m}:${String(r).padStart(2, '0')}`;
  }

  function effectiveWordEnd(word: TimedWord, words: TimedWord[], wi: number, lineEnd?: number): number {
    if (Number.isFinite(word.end) && word.end > word.start) return word.end;
    const nextStart = words[wi + 1]?.start;
    if (Number.isFinite(nextStart) && nextStart > word.start) return nextStart;
    if (Number.isFinite(lineEnd) && lineEnd! > word.start) return lineEnd!;
    return word.start + 0.45;
  }

  function wordFill(word: TimedWord, words: TimedWord[], wi: number, lineEnd?: number): string {
    const end = effectiveWordEnd(word, words, wi, lineEnd);
    const ratio = Math.max(0, Math.min(1, (lyricFrame - word.start) / Math.max(0.05, end - word.start)));
    return (ratio * 100).toFixed(1) + '%';
  }

  function wordSinging(word: TimedWord, words: TimedWord[], wi: number, lineEnd?: number): boolean {
    const end = effectiveWordEnd(word, words, wi, lineEnd);
    return lyricFrame >= word.start && lyricFrame <= end;
  }

  function hasValidWords(text: string, words?: TimedWord[]): words is TimedWord[] {
    if (!words || words.length < 2) return false;
    const joined = words.map(w => w.text).join('').replace(/\s+/g, '');
    return joined.length > 0 && joined === text.replace(/\s+/g, '');
  }

  function lineSweep(index: number): string {
    const line = lines[index];
    if (!line) return '0%';
    const nextTime = lines[index + 1]?.time ?? line.time + 3.2;
    const frac = Math.min(1, Math.max(0, (lyricFrame - line.time) / Math.max(0.25, nextTime - line.time)));
    return (frac * 100).toFixed(1) + '%';
  }

  async function pollRealSpectrum() {
    if (pollingBusy || document.hidden || !isTauri()) return;
    pollingBusy = true;
    try {
      const bands = await invoke<number[]>('spectrum_bands');
      if (Array.isArray(bands) && bands.length) {
        for (let i = 0; i < barCount; i++) {
          targetBands[i] = Math.max(0, Math.min(1, Number(bands[i] ?? 0)));
        }
      }
    } catch {
      targetBands.fill(0);
    } finally {
      pollingBusy = false;
    }
  }

  function stepSpectrum() {
    rafId = 0;
    if (document.hidden) return;
    const canvas = canvasEl;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = canvas.clientWidth || 480;
    const h = canvas.clientHeight || 110;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    let energy = 0;
    let bassSum = 0;
    for (let i = 0; i < barCount; i++) {
      const tVal = playing ? targetBands[i] : 0;
      const alpha = tVal > smooth[i] ? 0.42 : 0.16;
      smooth[i] += (tVal - smooth[i]) * alpha;
      if (smooth[i] < 0.003) smooth[i] = 0;
      energy += smooth[i];
      if (i < 8) bassSum += smooth[i];
    }
    bassPulse = bassSum / 8;

    const accent = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() || '#1ed760';
    if (vizMode === 'bars') {
      const gap = 4;
      const bw = Math.max(3, (w - gap * (barCount - 1)) / barCount);
      for (let i = 0; i < barCount; i++) {
        const bh = Math.max(3, smooth[i] * (h - 8));
        const x = i * (bw + gap);
        const y = h - bh;
        ctx.fillStyle = i < 12 || i % 3 === 0 ? accent : 'rgba(255,255,255,0.78)';
        ctx.globalAlpha = 0.35 + smooth[i] * 0.65;
        ctx.beginPath();
        ctx.roundRect(x, y, bw, bh, 999);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
    } else if (vizMode === 'wave') {
      // Mirrored real-time frequency ribbon wave
      ctx.beginPath();
      ctx.lineWidth = 3;
      ctx.strokeStyle = accent;
      for (let i = 0; i < barCount; i++) {
        const x = (i / (barCount - 1)) * w;
        const amp = smooth[i] * (h * 0.44);
        const sign = i % 2 === 0 ? -1 : 1;
        const y = h * 0.5 + sign * amp;
        if (i === 0) ctx.moveTo(x, y);
        else {
          const prevX = ((i - 1) / (barCount - 1)) * w;
          const midX = (prevX + x) * 0.5;
          ctx.quadraticCurveTo(prevX, h * 0.5 + ((i - 1) % 2 === 0 ? -1 : 1) * smooth[i - 1] * (h * 0.44), midX, (h * 0.5 + y) * 0.5);
        }
      }
      ctx.stroke();
      ctx.beginPath();
      ctx.lineWidth = 2;
      ctx.strokeStyle = 'rgba(255,255,255,0.62)';
      for (let i = 0; i < barCount; i++) {
        const x = (i / (barCount - 1)) * w;
        const y = h * 0.5 - smooth[i] * (h * 0.42);
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.stroke();
    } else {
      const cx = w * 0.5;
      const cy = h * 0.5;
      const baseR = Math.min(w, h) * 0.24;
      ctx.strokeStyle = accent;
      ctx.lineWidth = 2.5;
      ctx.beginPath();
      for (let i = 0; i <= barCount; i++) {
        const idx = i % barCount;
        const ang = (idx / barCount) * Math.PI * 2 - Math.PI * 0.5;
        const r = baseR + smooth[idx] * (Math.min(w, h) * 0.25);
        const x = cx + Math.cos(ang) * r;
        const y = cy + Math.sin(ang) * r;
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.closePath();
      ctx.stroke();
    }

    if (playing || energy > 0.08) {
      rafId = requestAnimationFrame(stepSpectrum);
    }
  }

  $effect(() => {
    void playing;
    void vizMode;
    if (!rafId && !document.hidden) {
      rafId = requestAnimationFrame(stepSpectrum);
    }
  });

  $effect(() => {
    const idx = activeLineIndex;
    const box = lyricBoxEl;
    if (!box || idx < 0) return;
    const el = box.querySelector(`[data-imm-line="${idx}"]`) as HTMLElement | null;
    if (el) {
      const targetTop = Math.max(0, el.offsetTop - box.clientHeight / 2 + el.clientHeight / 2);
      box.scrollTo({ top: targetTop, behavior: 'smooth' });
    }
  });

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      onclose();
    }
  }

  function onVis() {
    if (!document.hidden && playing && !rafId) {
      rafId = requestAnimationFrame(stepSpectrum);
    } else if (document.hidden && rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
  }

  onMount(() => {
    window.scrollTo(0, 0);
    window.addEventListener('keydown', onKey);
    document.addEventListener('visibilitychange', onVis);
    void pollRealSpectrum();
    pollTimer = window.setInterval(() => {
      if (playing && !document.hidden) void pollRealSpectrum();
    }, 25);
    rafId = requestAnimationFrame(stepSpectrum);
  });

  onDestroy(() => {
    window.removeEventListener('keydown', onKey);
    document.removeEventListener('visibilitychange', onVis);
    if (pollTimer) clearInterval(pollTimer);
    if (rafId) cancelAnimationFrame(rafId);
    if (isTauri()) void invoke('spectrum_stop').catch(() => {});
  });
</script>

<div class="imm-root" class:under-titlebar={hasTitlebar} class:has-pitch={pitchStudioOpen && !!songId} role="dialog" aria-modal="true" aria-label={t('全屏沉浸模式')}>
  <div class="imm-bg" style:background-image={artwork ? `url("${artwork}")` : 'none'}></div>
  <div class="imm-scrim"></div>

  <header class="imm-top">
    <div class="imm-brand">
      <Sparkles size={15} />
      <span>{t('沉浸流体模式')}</span>
    </div>
    <div class="imm-top-actions">
      {#if ontoggleromanization}
        <button type="button" class="imm-pill" class:active={showRomanization} onclick={ontoggleromanization}>
          <Type size={14} />
          <span>{t('罗马音')}</span>
        </button>
      {/if}
      {#if ontoggletranslation}
        <button type="button" class="imm-pill" class:active={showTranslation} onclick={ontoggletranslation}>
          <Languages size={14} />
          <span>{t('译文')}</span>
        </button>
      {/if}
      <button type="button" class="imm-pill" onclick={() => (vinylMode = !vinylMode)}>
        <Disc3 size={14} />
        <span>{vinylMode ? t('黑胶唱片') : t('专辑封面')}</span>
      </button>
      <button
        type="button"
        class="imm-pill"
        onclick={() => (vizMode = vizMode === 'bars' ? 'wave' : vizMode === 'wave' ? 'ring' : 'bars')}
      >
        <Waves size={14} />
        <span>{vizMode === 'bars' ? t('柱状频谱') : vizMode === 'wave' ? t('流光波形') : t('环形律动')}</span>
      </button>
      {#if songId}
        <button type="button" class="imm-pill" class:active={pitchStudioOpen} onclick={() => (pitchStudioOpen = !pitchStudioOpen)}>
          <Mic2 size={14} />
          <span>{t('K歌音准评分')}</span>
        </button>
      {/if}
      <button type="button" class="imm-pill close" onclick={onclose}>
        <Minimize2 size={14} />
        <span>{t('退出沉浸')}</span>
      </button>
    </div>
  </header>

  {#if pitchStudioOpen && songId}
    <div class="imm-pitch-wrap">
      {#await import('./KaraokeStudio.svelte') then { default: KaraokeStudio }}
      <KaraokeStudio
        {songId}
        {title}
        {playing}
        {lyricFrame}
        {duration}
        {pitchShift}
        translate={t}
        onrestart={() => onseek(0)}
        onclose={() => (pitchStudioOpen = false)}
      />
      {/await}
    </div>
  {/if}

  <div class="imm-stage">
    <div class="imm-left">
      {#key songId || title}
        <div
          class="imm-art-wrap imm-track-in"
          class:vinyl={vinylMode}
          class:spinning={vinylMode && playing}
          style:transform={`scale(${(1 + bassPulse * 0.055).toFixed(3)})`}
        >
          {#if artwork}
            <img src={artwork} alt={title} class="imm-art" referrerpolicy="no-referrer" />
          {:else}
            <div class="imm-art fallback">♪</div>
          {/if}
          {#if vinylMode}
            <div class="imm-spindle"></div>
          {/if}
        </div>
        <div class="imm-meta imm-track-in">
          <h1>{title || t('等待播放')}</h1>
          <p>{artist}</p>
        </div>
      {/key}
      <canvas bind:this={canvasEl} class="imm-spectrum"></canvas>
    </div>

    <div class="imm-lyrics" bind:this={lyricBoxEl}>
      {#if lines.length}
        {#each lines as ln, idx (idx)}
          {@const isActive = idx === activeLineIndex}
          {@const nextTime = lines[idx + 1]?.time}
          {@const wordTimed = hasValidWords(ln.text, ln.words)}
          <button
            type="button"
            data-imm-line={idx}
            class="imm-line"
            class:active={isActive}
            class:past={activeLineIndex >= 0 && idx < activeLineIndex}
            onclick={() => onseek(Math.max(0, ln.time + lyricOffset))}
          >
            {#if isActive && wordTimed}
              <span class="imm-line-main lyric-words-line">
                {#each ln.words! as word, wi (`${wi}:${word.start}`)}
                  <span
                    class="imm-word"
                    class:enhanced={enhancedLyrics}
                    data-singing={enhancedLyrics && wordSinging(word, ln.words!, wi, nextTime)}
                    style:--wfill={wordFill(word, ln.words!, wi, nextTime)}
                  >{word.text}</span>
                {/each}
              </span>
            {:else}
              <span class="imm-line-main">{ln.text}</span>
            {/if}

            {#if showRomanization && ln.romanization?.trim()}
              {#if isActive && ln.romanizationWords && ln.romanizationWords.length >= 2}
                <span class="imm-line-rom lyric-words-line">
                  {#each ln.romanizationWords as rword, ri (`r:${ri}:${rword.start}`)}
                    {#if ri > 0}{' '}{/if}<span
                      class="imm-word"
                      class:enhanced={enhancedLyrics}
                      data-singing={enhancedLyrics && wordSinging(rword, ln.romanizationWords, ri, nextTime)}
                      style:--wfill={wordFill(rword, ln.romanizationWords, ri, nextTime)}
                    >{rword.text}</span>
                  {/each}
                </span>
              {:else}
                <span class="imm-line-rom">{ln.romanization}</span>
              {/if}
            {/if}

            {#if showTranslation && ln.translation?.trim()}
              <span class="imm-line-sub">{ln.translation}</span>
            {/if}
          </button>
        {/each}
      {:else}
        <div class="imm-no-lyric">{t('暂无同步歌词 · 静享旋律')}</div>
      {/if}
    </div>
  </div>

  <footer class="imm-controls">
    <div class="imm-progress">
      <span>{fmt(position)}</span>
      <input
        type="range"
        min="0"
        max={Math.max(1, duration)}
        step="0.2"
        value={Math.min(position, Math.max(1, duration))}
        oninput={e => onseek(Number(e.currentTarget.value))}
      />
      <span>{fmt(duration)}</span>
    </div>

    <div class="imm-bar-row">
      <div class="imm-transport">
        <button type="button" class="imm-ctl" onclick={onprev} aria-label={t('上一首')}>
          <SkipBack size={20} />
        </button>
        <button type="button" class="imm-ctl play" onclick={ontoggle} aria-label={playing ? t('暂停') : t('播放')}>
          {#if playing}<Pause size={24} />{:else}<Play size={24} />{/if}
        </button>
        <button type="button" class="imm-ctl" onclick={onnext} aria-label={t('下一首')}>
          <SkipForward size={20} />
        </button>
      </div>

      {#if ontogglekaraoke}
        <div class="imm-karaoke">
          <button
            type="button"
            class="imm-pill"
            class:active={aiKaraokeActive}
            onclick={ontogglekaraoke}
          >
            <Mic2 size={14} />
            <span>{aiKaraokeActive ? t('伴奏中') : t('AI 伴奏')}</span>
          </button>
          {#if aiKaraokeActive && onvocalmix}
            <label class="imm-mix">
              <span>{t('导唱')} {Math.round(vocalMix * 100)}%</span>
              <input
                type="range"
                min="0"
                max="100"
                step="5"
                value={Math.round(vocalMix * 100)}
                onchange={e => onvocalmix(Number(e.currentTarget.value) / 100)}
              />
            </label>
          {/if}
        </div>
      {/if}
    </div>
  </footer>
</div>

<style>
  .imm-root {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    width: 100vw;
    height: 100dvh;
    max-height: 100dvh;
    z-index: 1150;
    color: #fff;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    overscroll-behavior: contain;
    background: #0a0c12;
  }
  .imm-root.under-titlebar {
    top: 34px;
    height: calc(100dvh - 34px);
    max-height: calc(100dvh - 34px);
  }
  .imm-bg {
    position: absolute;
    inset: -12%;
    background-size: cover;
    background-position: center;
    filter: blur(78px) saturate(1.75) brightness(0.55);
    transform: scale(1.1);
    animation: immFloat 22s ease-in-out infinite alternate;
    pointer-events: none;
  }
  @keyframes immFloat {
    0% { transform: scale(1.1) translate(0, 0); }
    100% { transform: scale(1.2) translate(-2%, 2%); }
  }
  .imm-scrim {
    position: absolute;
    inset: 0;
    background: radial-gradient(circle at 25% 40%, rgba(0, 0, 0, 0.2), rgba(7, 9, 14, 0.78));
    pointer-events: none;
  }
  .imm-top, .imm-stage, .imm-controls {
    position: relative;
    z-index: 2;
  }
  .imm-top {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 24px 8px;
  }
  .imm-pitch-wrap {
    flex: none;
    position: relative;
    z-index: 3;
    padding: 0 32px 6px;
  }
  .imm-brand {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    font-weight: 700;
    opacity: 0.85;
  }
  .imm-top-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .imm-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 14px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.16);
    background: rgba(255, 255, 255, 0.08);
    color: #fff;
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
    backdrop-filter: blur(12px);
  }
  .imm-pill.active, .imm-pill:hover {
    background: rgba(255, 255, 255, 0.22);
    border-color: var(--accent, #1ed760);
  }
  .imm-stage {
    flex: 1 1 0;
    min-height: 0;
    overflow: hidden;
    display: grid;
    grid-template-columns: minmax(280px, 42%) 1fr;
    gap: 36px;
    padding: 6px 44px;
    align-items: center;
  }
  .imm-left {
    min-height: 0;
    max-height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
  }
  .imm-art-wrap {
    position: relative;
    width: min(300px, 30vw, 35vh);
    aspect-ratio: 1;
    border-radius: 24px;
    overflow: hidden;
    box-shadow: 0 28px 72px rgba(0, 0, 0, 0.55);
    transition: border-radius 0.4s ease, transform 0.09s ease-out, width 0.25s ease;
    flex: none;
  }
  .imm-root.has-pitch .imm-left {
    gap: 8px;
  }
  .imm-root.has-pitch .imm-art-wrap {
    width: min(176px, 21vh);
  }
  .imm-root.has-pitch .imm-meta h1 {
    font-size: clamp(16px, 1.7vw, 22px);
  }
  .imm-root.has-pitch .imm-meta p {
    font-size: 12.5px;
    margin-top: 3px;
  }
  .imm-root.has-pitch .imm-spectrum {
    height: 46px;
  }
  .imm-art-wrap.vinyl {
    border-radius: 50%;
    border: 10px solid rgba(15, 15, 18, 0.88);
  }
  .imm-art-wrap.spinning .imm-art {
    animation: immSpin 26s linear infinite;
  }
  @keyframes immSpin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }
  @keyframes immTrackIn {
    0% { opacity: 0; transform: scale(0.93) translateY(12px); }
    100% { opacity: 1; transform: scale(1) translateY(0); }
  }
  .imm-track-in {
    animation: immTrackIn 0.4s cubic-bezier(0.22, 1, 0.36, 1) both;
    will-change: transform, opacity;
  }
  .imm-art {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .imm-art.fallback {
    display: grid;
    place-items: center;
    font-size: 72px;
    background: rgba(255, 255, 255, 0.08);
  }
  .imm-spindle {
    position: absolute;
    inset: 50% auto auto 50%;
    width: 44px;
    height: 44px;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    background: #121318;
    border: 4px solid rgba(255, 255, 255, 0.25);
  }
  .imm-meta {
    text-align: center;
    max-width: 100%;
    flex: none;
  }
  .imm-meta h1 {
    margin: 0;
    font-size: clamp(20px, 2.2vw, 30px);
    font-weight: 800;
    line-height: 1.2;
  }
  .imm-meta p {
    margin: 5px 0 0;
    font-size: 14px;
    opacity: 0.74;
  }
  .imm-spectrum {
    width: min(440px, 100%);
    height: 78px;
    display: block;
    flex: none;
  }
  .imm-lyrics {
    position: relative;
    height: 100%;
    max-height: 100%;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 18% 8px;
    scrollbar-width: none;
    -webkit-mask-image: linear-gradient(to bottom, transparent 0%, #000 12%, #000 88%, transparent 100%);
    mask-image: linear-gradient(to bottom, transparent 0%, #000 12%, #000 88%, transparent 100%);
  }
  .imm-lyrics::-webkit-scrollbar { display: none; }
  .imm-line {
    text-align: left;
    border: 0;
    background: transparent;
    color: rgba(255, 255, 255, 0.38);
    cursor: pointer;
    padding: 4px 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
    transition: transform 0.25s ease, color 0.25s ease, opacity 0.25s ease;
    transform-origin: left center;
  }
  .imm-line.past { opacity: 0.52; }
  .imm-line.active {
    color: #fff;
    opacity: 1;
    transform: scale(1.05);
  }
  .imm-line-main {
    font-size: clamp(20px, 2.1vw, 32px);
    font-weight: 800;
    line-height: 1.28;
  }
  .imm-line-rom {
    font-size: clamp(13px, 1.25vw, 18px);
    font-weight: 600;
    color: rgba(255, 255, 255, 0.68);
    line-height: 1.35;
  }
  .imm-line-sub {
    font-size: clamp(13px, 1.2vw, 17px);
    opacity: 0.72;
    font-weight: 500;
  }
  .imm-sweep {
    color: transparent !important;
    background: linear-gradient(
      to right,
      var(--accent, #1ed760) max(0%, calc(var(--sweep, 0%) - 2%)),
      rgba(255, 255, 255, 0.42) min(100%, calc(var(--sweep, 0%) + 2%))
    );
    -webkit-background-clip: text;
    background-clip: text;
  }
  .imm-word {
    color: transparent;
    background: linear-gradient(
      to right,
      var(--accent, #1ed760) var(--wfill, 0%),
      rgba(255, 255, 255, 0.42) var(--wfill, 0%)
    );
    -webkit-background-clip: text;
    background-clip: text;
    transition: filter 0.14s ease;
  }
  .imm-word.enhanced[data-singing="true"] {
    filter: drop-shadow(0 0 10px color-mix(in srgb, var(--accent, #1ed760) 65%, transparent));
  }
  .imm-no-lyric {
    font-size: 20px;
    opacity: 0.55;
    text-align: center;
  }
  .imm-controls {
    flex: none;
    padding: 10px 44px 18px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: linear-gradient(to top, rgba(7, 9, 14, 0.85) 60%, transparent 100%);
  }
  .imm-progress {
    display: grid;
    grid-template-columns: 44px 1fr 44px;
    align-items: center;
    gap: 12px;
    font-size: 12px;
    opacity: 0.8;
    font-variant-numeric: tabular-nums;
  }
  .imm-progress input {
    width: 100%;
    accent-color: var(--accent, #1ed760);
    cursor: pointer;
  }
  .imm-bar-row {
    display: flex;
    align-items: center;
    justify-content: center;
    position: relative;
  }
  .imm-transport {
    display: flex;
    align-items: center;
    gap: 18px;
  }
  .imm-ctl {
    width: 42px;
    height: 42px;
    border-radius: 50%;
    border: 0;
    background: rgba(255, 255, 255, 0.12);
    color: #fff;
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  .imm-ctl.play {
    width: 54px;
    height: 54px;
    background: #fff;
    color: #0e1015;
  }
  .imm-karaoke {
    position: absolute;
    right: 0;
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .imm-mix {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    background: rgba(255, 255, 255, 0.08);
    padding: 5px 12px;
    border-radius: 999px;
  }
  .imm-mix input {
    width: 84px;
    accent-color: var(--accent, #1ed760);
  }
  @media (max-width: 820px) {
    .imm-stage {
      grid-template-columns: 1fr;
      padding: 12px 24px;
    }
    .imm-lyrics { max-height: 36vh; padding: 12vh 0; }
  }
</style>
