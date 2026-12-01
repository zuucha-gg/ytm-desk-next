<script lang="ts">
  import { Check } from '@lucide/svelte';
  import { themes } from './themes';
  import type { Translate } from './i18n';
  let { selected, change, translate:t=(text:string)=>text }: { selected: string; change: (id: string) => void; translate?:Translate } = $props();
  const groups = [
    { key: 'featured', name: '精选主题' },
    { key: 'desk', name: 'YTM Desk' },
  ] as const;
</script>

<div class="theme-picker">
  {#each groups as group (group.key)}
    <h3>{t(group.name)}</h3>
    <div class="theme-grid" role="group" aria-label={t(group.name)}>
      {#each themes.filter(theme => (theme.group ?? 'featured') === group.key) as theme (theme.id)}
        {@const [, panel, accent] = theme.colors}
        <button class="theme-card" aria-pressed={selected === theme.id} onclick={() => change(theme.id)}
          style:--swatch-panel={panel} style:--swatch-accent={accent}>
          <span class="swatch" aria-hidden="true"></span>
          <span class="theme-label">{t(theme.name)}</span>{#if selected === theme.id}<Check size={14} aria-hidden="true"/>{/if}
        </button>
      {/each}
    </div>
  {/each}
</div>

<style>
  h3 { font-size: 13px; margin: 13px 0 8px; color: var(--muted); }
  .theme-grid {display:flex;flex-wrap:wrap;gap:5px;margin-bottom:10px}
  .theme-card {display:flex;align-items:center;gap:5px;min-width:0;border:1px solid var(--border);border-radius:var(--card-corner);text-align:left;padding:4px 7px;background:var(--card)}
  .theme-card:hover { background:var(--hover); }
  .theme-card[aria-pressed="true"] { border-color:var(--accent); background:var(--selected); }
  .swatch {width:13px;height:13px;flex:none;border-radius:50%;border:1px solid var(--border);background:linear-gradient(135deg,var(--swatch-panel) 50%,var(--swatch-accent) 50%)}
  .theme-label {font-weight:600;font-size:12px}
  .theme-card :global(svg) {color:var(--accent);flex:none}
</style>
