<script lang="ts">
  import { artworkSources, type Cover } from './artwork';

  let { item, src = '' }: { item?: Cover | null; src?: string } = $props();

  const candidates = $derived(src ? [src] : artworkSources(item));
  let failures = $state<Record<string, boolean>>({});
  const candidateKey = $derived(candidates.join('\n'));
  $effect(() => {
    void candidateKey;
    failures = {};
  });
  const target = $derived(candidates.find(u => !failures[u]) ?? '');

  let baseSrc = $state('');
  let nextSrc = $state('');
  let nextVisible = $state(false);
  let commitTimer: ReturnType<typeof setTimeout> | null = null;

  function clearTimer() {
    if (commitTimer) {
      clearTimeout(commitTimer);
      commitTimer = null;
    }
  }

  $effect(() => {
    const next = target;
    if (!next) return;
    if (!baseSrc) {
      baseSrc = next;
      nextSrc = '';
      nextVisible = false;
      return;
    }
    if (next === baseSrc || next === nextSrc) return;
    clearTimer();
    nextVisible = false;
    nextSrc = next;
  });

  function onNextLoad(event: Event) {
    const img = event.currentTarget as HTMLImageElement;
    if (img.naturalWidth === 120 && img.naturalHeight === 90 && candidates.length > 1) {
      const failed = img.getAttribute('src');
      if (failed) failures[failed] = true;
      return;
    }
    const loadedUrl = nextSrc;
    requestAnimationFrame(() => {
      if (nextSrc !== loadedUrl) return;
      nextVisible = true;
      clearTimer();
      commitTimer = setTimeout(() => {
        if (nextSrc === loadedUrl) {
          baseSrc = loadedUrl;
          nextSrc = '';
          nextVisible = false;
        }
      }, 900);
    });
  }

  function onNextError(event: Event) {
    const failed = (event.currentTarget as HTMLImageElement).getAttribute('src');
    if (failed) failures[failed] = true;
  }
</script>

<div class="smooth-bg" aria-hidden="true">
  {#if baseSrc}
    <img class="smooth-bg-img base" src={baseSrc} alt="" decoding="async" loading="eager" referrerpolicy="no-referrer" />
  {/if}
  {#if nextSrc}
    {#key nextSrc}
      <img
        class="smooth-bg-img incoming"
        class:visible={nextVisible}
        src={nextSrc}
        alt=""
        decoding="async"
        loading="eager"
        referrerpolicy="no-referrer"
        onload={onNextLoad}
        onerror={onNextError}
      />
    {/key}
  {/if}
</div>

<style>
  .smooth-bg {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
  }
  .smooth-bg-img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .smooth-bg-img.base {
    opacity: 1;
  }
  .smooth-bg-img.incoming {
    opacity: 0;
    transition: opacity 850ms cubic-bezier(0.22, 1, 0.36, 1);
    will-change: opacity;
  }
  .smooth-bg-img.incoming.visible {
    opacity: 1;
  }
</style>
