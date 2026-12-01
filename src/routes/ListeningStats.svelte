<script lang="ts">
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import { onMount } from 'svelte';
  import { periodStats, readStats } from './listening-stats';

  let days = $state(readStats());
  let range = $state(30);
  const stats = $derived(periodStats(days, range));
  const max = $derived(Math.max(60, ...stats.activity.map(day => day.seconds)));
  const minutes = (seconds: number) => new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(seconds / 60);

  onMount(() => {
    const timer = setInterval(() => { if (!document.hidden) days = readStats(); }, 15000);
    return () => clearInterval(timer);
  });
</script>

<section>
  <nav aria-label={t('统计时间范围')}>
    {#each [7, 30, 90] as days}
      <button aria-pressed={range === days} onclick={() => range = days}>{t('最近')} {days} {t('天')}</button>
    {/each}
  </nav>
  <div class="summary">
    <div><strong>{minutes(stats.seconds)}</strong><span>{t('播放分钟')}</span></div>
    <div><strong>{stats.starts}</strong><span>{t('歌曲播放次数')}</span></div>
    <div><strong>{stats.days}</strong><span>{t('活跃天数')}</span></div>
  </div>
  {#if stats.days}
    <div class="card">
      <h2>{t('每日播放时长')}{range > 30 ? t(' · 最近 30 天') : ''}</h2>
      <div class="chart" role="list" aria-label={t('按日期排列的播放时长')}>
        {#each stats.activity as day (day.date)}
          <span role="listitem" aria-label={day.date + ' · ' + minutes(day.seconds) + ' 分钟'} title={day.date + ' · ' + minutes(day.seconds) + ' 分钟'}>
            <i style:height={Math.max(2, day.seconds / max * 100) + '%'}></i>
          </span>
        {/each}
      </div>
      <div class="dates"><span>{stats.activity[0]?.date}</span><span>{stats.activity.at(-1)?.date}</span></div>
    </div>
    <div class="leaders">
      {#if stats.songs.length}<div class="card"><h2>{t('最常听的歌曲')}</h2><ol>
        {#each stats.songs as song}
          <li><span>{song.title}{#if song.artist}<small>{song.artist}</small>{/if}</span><span>{song.count}</span></li>
        {/each}
      </ol></div>{/if}
      {#if stats.artists.length}<div class="card"><h2>{t('最常听的艺人')}</h2><ol>
        {#each stats.artists as [artist, count]}
          <li><span>{artist}</span><span>{count}</span></li>
        {/each}
      </ol></div>{/if}
    </div>
  {:else}
    <p>{t('播放歌曲后，这里会显示听歌数据。统计从启用此版本后的播放开始记录。')}</p>
  {/if}
</section>

<style>
  section { display:grid; gap:12px; }
  nav { display:flex; flex-wrap:wrap; gap:7px; margin:0; }
  button,.card,.summary div { border-radius:12px; background:var(--card); }
  button { padding:8px 13px; }
  button[aria-pressed=true] { background:var(--selected); color:var(--accent); }
  .summary { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:8px; }
  .summary div,.card { padding:12px; min-width:0; }
  .summary strong { display:block; font-size:clamp(18px,3vw,27px); }
  h2,p { margin:0; }
  h2 { font-size:15px; }
  small,.summary span,.dates,p { color:var(--muted); }
  .chart { height:86px; display:flex; gap:2px; margin:10px 0 5px; }
  .chart span { flex:1; display:flex; align-items:end; }
  i { width:100%; border-radius:3px; background:var(--accent); }
  .dates,.leaders { display:flex; justify-content:space-between; gap:9px; }
  .leaders { flex-wrap:wrap; }
  .leaders > div { flex:1 1 200px; }
  ol { list-style:none; margin:8px 0 0; padding:0; }
  li { display:flex; gap:10px; justify-content:space-between; padding-block:6px; }
  li span:first-child { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  li small { display:block; overflow:hidden; text-overflow:ellipsis; }
</style>

