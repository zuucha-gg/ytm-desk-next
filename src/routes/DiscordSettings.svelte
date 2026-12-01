<script module lang="ts">
  export type StatusDisplayMode = 'state' | 'details' | 'name';
  export type Line1Mode = 'title' | 'artist' | 'album' | 'none';
  export type Line2Mode = 'artist' | 'title' | 'album' | 'statusArtist' | 'none';
  export type Line3Mode = 'album' | 'title' | 'artist' | 'none';
  export type ButtonMode = 'ytm' | 'youtube' | 'app' | 'none';

  export type DiscordOptions = {
    hideDetails: boolean;
    statusDisplay: StatusDisplayMode;
    customAppName: string;
    line1: Line1Mode;
    line2: Line2Mode;
    showCover: boolean;
    providerBadge: boolean;
    line3: Line3Mode;
    showProgress: boolean;
    titleLink: boolean;
    statusLink: boolean;
    coverLink: boolean;
    button1: ButtonMode;
    button2: ButtonMode;
  };

  export const discordDefaults: DiscordOptions = {
    hideDetails: false,
    statusDisplay: 'state',
    customAppName: '',
    line1: 'title',
    line2: 'artist',
    showCover: true,
    providerBadge: true,
    line3: 'album',
    showProgress: true,
    titleLink: false,
    statusLink: false,
    coverLink: false,
    button1: 'ytm',
    button2: 'none',
  };

  const validStatusDisplay = new Set<StatusDisplayMode>(['state', 'details', 'name']);
  const validLine1 = new Set<Line1Mode>(['title', 'artist', 'album', 'none']);
  const validLine2 = new Set<Line2Mode>(['artist', 'title', 'album', 'statusArtist', 'none']);
  const validLine3 = new Set<Line3Mode>(['album', 'title', 'artist', 'none']);
  const validButton = new Set<ButtonMode>(['ytm', 'youtube', 'app', 'none']);

  export function normalizeDiscordOptions(raw: unknown): DiscordOptions {
    const saved = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
    const legacyWatch = typeof saved.watchButton === 'boolean' ? saved.watchButton : undefined;
    return {
      hideDetails: typeof saved.hideDetails === 'boolean' ? saved.hideDetails : discordDefaults.hideDetails,
      statusDisplay: validStatusDisplay.has(saved.statusDisplay as StatusDisplayMode)
        ? (saved.statusDisplay as StatusDisplayMode)
        : discordDefaults.statusDisplay,
      customAppName: typeof saved.customAppName === 'string' ? saved.customAppName.slice(0, 64) : discordDefaults.customAppName,
      line1: validLine1.has(saved.line1 as Line1Mode) ? (saved.line1 as Line1Mode) : discordDefaults.line1,
      line2: validLine2.has(saved.line2 as Line2Mode) ? (saved.line2 as Line2Mode) : discordDefaults.line2,
      showCover: typeof saved.showCover === 'boolean' ? saved.showCover : discordDefaults.showCover,
      providerBadge: typeof saved.providerBadge === 'boolean' ? saved.providerBadge : discordDefaults.providerBadge,
      line3: validLine3.has(saved.line3 as Line3Mode) ? (saved.line3 as Line3Mode) : discordDefaults.line3,
      showProgress: typeof saved.showProgress === 'boolean' ? saved.showProgress : discordDefaults.showProgress,
      titleLink: typeof saved.titleLink === 'boolean' ? saved.titleLink : discordDefaults.titleLink,
      statusLink: typeof saved.statusLink === 'boolean' ? saved.statusLink : discordDefaults.statusLink,
      coverLink: typeof saved.coverLink === 'boolean' ? saved.coverLink : discordDefaults.coverLink,
      button1: validButton.has(saved.button1 as ButtonMode)
        ? (saved.button1 as ButtonMode)
        : legacyWatch === false
          ? 'none'
          : discordDefaults.button1,
      button2: validButton.has(saved.button2 as ButtonMode)
        ? (saved.button2 as ButtonMode)
        : discordDefaults.button2,
    };
  }
</script>

<script lang="ts">
  import { ExternalLink, Music2, RotateCcw } from '@lucide/svelte';
  import Artwork from '../Artwork.svelte';
  import type { Translate } from '../i18n';

  let {
    enabled,
    showPaused,
    options,
    busy,
    song,
    playing,
    position,
    duration,
    change,
    translate: t = (s: string) => s,
  }: {
    enabled: boolean;
    showPaused: boolean;
    options: DiscordOptions;
    busy: boolean;
    song?: { id: string; title: string; detail: string; cover: string } | null;
    playing: boolean;
    position: number;
    duration: number;
    change: (enabled: boolean, showPaused: boolean, options: DiscordOptions) => Promise<void>;
    translate?: Translate;
  } = $props();

  const detailParts = $derived(
    (song?.detail ?? '')
      .split(/[•·]/)
      .map(part => part.trim())
      .filter(part => part && !['Song', 'Video', '歌曲', '音乐视频', '影片'].includes(part))
  );
  const artistText = $derived(detailParts[0] || 'cinnamons 和 evening cinema');
  const titleText = $derived(song?.title || 'summertime');
  const albumText = $derived(
    detailParts.slice(1).find(part => !/^\d+:\d+$/.test(part) && !/(plays|次播放|次观看)$/.test(part)) ||
      titleText
  );
  const playStatus = $derived(song && !playing ? t('已暂停') : t('正在听'));
  const statusArtistText = $derived(`${playStatus} · ${artistText}`);
  const appName = $derived(options.customAppName.trim() || 'YTM Desk Next');

  function pickField(kind: string): string {
    switch (kind) {
      case 'title':
        return titleText;
      case 'artist':
        return artistText;
      case 'album':
        return albumText;
      case 'statusArtist':
        return statusArtistText;
      case 'none':
        return '';
      default:
        return titleText;
    }
  }

  const line1Preview = $derived(options.hideDetails ? t('正在播放音乐') : pickField(options.line1));
  const line2Preview = $derived(options.hideDetails ? '' : pickField(options.line2));
  const line3Preview = $derived(options.hideDetails || !options.showCover ? '' : pickField(options.line3));

  const memberListText = $derived.by(() => {
    if (options.hideDetails) return appName;
    if (options.statusDisplay === 'name') return appName;
    if (options.statusDisplay === 'details') return line1Preview || appName;
    return line2Preview || line1Preview || appName;
  });

  const isPausedHidden = $derived(Boolean(song && !playing && !showPaused));
  const totalSeconds = $derived(song && duration > 0 ? duration : 252);
  const currentSeconds = $derived(song ? Math.max(0, Math.min(totalSeconds, position)) : 1);
  const progress = $derived(Math.max(0, Math.min(100, (100 * currentSeconds) / (totalSeconds || 1))));

  function formatClock(sec: number): string {
    const s = Math.max(0, Math.floor(sec));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  }

  const buttonLabel = $derived<Record<ButtonMode, string>>({
    ytm: 'Listen on YouTube Music',
    youtube: 'Watch on YouTube',
    app: `Get ${appName}`,
    none: '',
  });

  const previewButtons = $derived(
    options.hideDetails
      ? []
      : [options.button1, options.button2].filter((btn): btn is Exclude<ButtonMode, 'none'> => btn !== 'none')
  );

  function updateOptions(patch: Partial<DiscordOptions>) {
    void change(enabled, showPaused, { ...options, ...patch });
  }
</script>

<div class="discord-layout">
  <!-- Left Column: Controls -->
  <div class="discord-controls">
    <!-- Core Toggles Card -->
    <div class="discord-group">
      <label class="setting-row">
        <span>
          <strong>Rich Presence</strong>
          <small>{t('在您的 Discord 个人档案中向朋友展示正在播放的歌曲。')}</small>
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={enabled}
          disabled={busy}
          onchange={e => change(e.currentTarget.checked, showPaused, options)}
        />
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('暂停时保持显示')}</strong>
          <small>{t('当曲目暂停时仍保持个人资料卡显示。由于 Discord 无暂停状态，进度条会自动隐藏而非持续走动。')}</small>
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={showPaused}
          disabled={busy}
          onchange={e => change(enabled, e.currentTarget.checked, options)}
        />
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('隐藏详细信息')}</strong>
          <small>{t('仅显示正在播放音乐。曲名、演出者、专辑、封面图片、进度条或按钮皆不会传出您的电脑。')}</small>
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={options.hideDetails}
          disabled={busy}
          onchange={e => updateOptions({ hideDetails: e.currentTarget.checked })}
        />
      </label>
    </div>

    <!-- Section: Status Text -->
    <h3 class="settings-group-title">{t('状态文字')}</h3>
    <div class="discord-group" class:section-dim={options.hideDetails}>
      <label class="setting-row">
        <span>
          <strong>{t('状态列文字')}</strong>
          <small>{t('在 Discord 成员清单中显示于您昵称旁边的文字。个人资料卡下方一律会标明应用程序名称。')}</small>
        </span>
        <select
          class="discord-select"
          aria-label={t('状态列文字')}
          value={options.statusDisplay}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ statusDisplay: e.currentTarget.value as StatusDisplayMode })}
        >
          <option value="state">{t('第 2 行 · 演出者')}</option>
          <option value="details">{t('第 1 行 · 歌曲名称')}</option>
          <option value="name">{t('应用程序名称')}</option>
        </select>
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('自订应用程序名称')}</strong>
          <small>{t('替换所有出现「YTM Desk Next」的名称。留空则保持预设名称。')}</small>
        </span>
        <input
          type="text"
          class="discord-input"
          aria-label={t('自订应用程序名称')}
          placeholder="YTM Desk Next"
          maxlength="64"
          value={options.customAppName}
          disabled={busy}
          onchange={e => updateOptions({ customAppName: e.currentTarget.value })}
        />
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('第 1 行文字')}</strong>
          <small>{t('状态卡标题下方的醒目粗体文字。')}</small>
        </span>
        <select
          class="discord-select"
          aria-label={t('第 1 行文字')}
          value={options.line1}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ line1: e.currentTarget.value as Line1Mode })}
        >
          <option value="title">{t('歌曲名称')}</option>
          <option value="artist">{t('演出者')}</option>
          <option value="album">{t('专辑')}</option>
          <option value="none">{t('不显示')}</option>
        </select>
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('第 2 行文字')}</strong>
          <small>{t('第 1 行下方字体较小的辅助文字。')}</small>
        </span>
        <select
          class="discord-select"
          aria-label={t('第 2 行文字')}
          value={options.line2}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ line2: e.currentTarget.value as Line2Mode })}
        >
          <option value="artist">{t('演出者')}</option>
          <option value="title">{t('歌曲名称')}</option>
          <option value="album">{t('专辑')}</option>
          <option value="statusArtist">{t('播放状态 · 演出者')}</option>
          <option value="none">{t('不显示')}</option>
        </select>
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('显示专辑封面')}</strong>
          <small>{t('在曲目文字旁显示封面图片。')}</small>
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={options.showCover}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ showCover: e.currentTarget.checked })}
        />
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('提供者徽章图示')}</strong>
          <small>{t('在封面右下角加入应用小图示，类似 Spotify 与 Apple Music 的展示样式。')}</small>
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={options.providerBadge}
          disabled={busy || options.hideDetails || !options.showCover}
          onchange={e => updateOptions({ providerBadge: e.currentTarget.checked })}
        />
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('第 3 行悬停提示文字')}</strong>
          <small>{t('最后一行文字。Discord 会在游标悬停在专辑封面上时显示此文字，需开启封面才会生效。')}</small>
        </span>
        <select
          class="discord-select"
          aria-label={t('第 3 行悬停提示文字')}
          value={options.line3}
          disabled={busy || options.hideDetails || !options.showCover}
          onchange={e => updateOptions({ line3: e.currentTarget.value as Line3Mode })}
        >
          <option value="album">{t('专辑')}</option>
          <option value="title">{t('歌曲名称')}</option>
          <option value="artist">{t('演出者')}</option>
          <option value="none">{t('不显示')}</option>
        </select>
      </label>

      <label class="setting-row">
        <span>
          <strong>{t('播放进度条')}</strong>
          <small>{t('在曲目下方显示已播放时间与剩余时间进度条。')}</small>
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={options.showProgress}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ showProgress: e.currentTarget.checked })}
        />
      </label>
    </div>

    <!-- Section: Hyperlinks -->
    <div class="section-intro">
      <h3 class="settings-group-title">{t('超链接设定')}</h3>
      <p class="section-sub">{t('将状态卡文字转为可点击超链接。点击会在 YouTube Music 开启该项目（例如点击专辑行会开启该专辑）。')}</p>
    </div>
    <div class="discord-group" class:section-dim={options.hideDetails}>
      <label class="setting-row">
        <span><strong>{t('第 1 行启用超链接')}</strong></span>
        <input
          type="checkbox"
          role="switch"
          checked={options.titleLink}
          disabled={busy || options.hideDetails || options.line1 === 'none'}
          onchange={e => updateOptions({ titleLink: e.currentTarget.checked })}
        />
      </label>

      <label class="setting-row">
        <span><strong>{t('第 2 行启用超链接')}</strong></span>
        <input
          type="checkbox"
          role="switch"
          checked={options.statusLink}
          disabled={busy || options.hideDetails || options.line2 === 'none'}
          onchange={e => updateOptions({ statusLink: e.currentTarget.checked })}
        />
      </label>

      <label class="setting-row">
        <span><strong>{t('封面启用超链接')}</strong></span>
        <input
          type="checkbox"
          role="switch"
          checked={options.coverLink}
          disabled={busy || options.hideDetails || !options.showCover}
          onchange={e => updateOptions({ coverLink: e.currentTarget.checked })}
        />
      </label>
    </div>

    <!-- Section: Action Buttons -->
    <div class="section-intro">
      <h3 class="settings-group-title">{t('操作按钮')}</h3>
      <p class="section-sub">{t('Discord 最多可显示两个按钮，且仅对其他人可见（您自己的个人档案不会看到按钮）。若歌曲无对应连结将自动略过。')}</p>
    </div>
    <div class="discord-group" class:section-dim={options.hideDetails}>
      <label class="setting-row">
        <span><strong>{t('按钮一')}</strong></span>
        <select
          class="discord-select"
          aria-label={t('按钮一')}
          value={options.button1}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ button1: e.currentTarget.value as ButtonMode })}
        >
          <option value="ytm">{t('在 YouTube Music 上收听')}</option>
          <option value="youtube">{t('在 YouTube 上观看')}</option>
          <option value="app">{t(`取得 ${appName}`)}</option>
          <option value="none">{t('关闭')}</option>
        </select>
      </label>

      <label class="setting-row">
        <span><strong>{t('按钮二')}</strong></span>
        <select
          class="discord-select"
          aria-label={t('按钮二')}
          value={options.button2}
          disabled={busy || options.hideDetails}
          onchange={e => updateOptions({ button2: e.currentTarget.value as ButtonMode })}
        >
          <option value="none">{t('关闭')}</option>
          <option value="app">{t(`取得 ${appName}`)}</option>
          <option value="ytm">{t('在 YouTube Music 上收听')}</option>
          <option value="youtube">{t('在 YouTube 上观看')}</option>
        </select>
      </label>
    </div>
  </div>

  <!-- Right Column: Sticky Live Preview -->
  <aside class="discord-preview-pane" aria-label={t('Discord 状态预览')}>
    <div class="preview-header">
      <strong>{t('效果预览')}</strong>
      <span class="preview-badge" class:badge-off={!enabled || isPausedHidden}>
        {t(!song ? '示例曲目' : playing ? '现正播放' : '已暂停')}
      </span>
    </div>

    <div class="preview-caption">{t('个人档案卡检视')}</div>
    <div class="profile-card">
      <div class="profile-card-top">
        <span>Listening to {appName}</span>
        <span class="dots">•••</span>
      </div>

      <div class="profile-track">
        {#if options.showCover && !options.hideDetails}
          <div
            class="profile-cover"
            class:cover-linked={options.coverLink}
            title={line3Preview || undefined}
          >
            {#if song}
              <Artwork item={song} />
            {:else}
              <div class="sample-art"><Music2 size={24} /></div>
            {/if}
            {#if options.providerBadge}
              <span class="provider-badge" title={appName}>
                <Music2 size={10} />
              </span>
            {/if}
          </div>
        {:else if options.hideDetails}
          <div class="profile-cover">
            <div class="sample-art"><Music2 size={24} /></div>
          </div>
        {/if}

        <div class="profile-meta">
          {#if line1Preview}
            <strong class:linked={options.titleLink && !options.hideDetails}>
              {line1Preview}
              {#if options.titleLink && !options.hideDetails}
                <ExternalLink size={11} />
              {/if}
            </strong>
          {/if}
          {#if line2Preview}
            <span class="meta-line" class:linked={options.statusLink}>
              {line2Preview}
              {#if options.statusLink}
                <ExternalLink size={10} />
              {/if}
            </span>
          {/if}
          {#if line3Preview}
            <span class="meta-line subtle">{line3Preview}</span>
          {/if}
        </div>
      </div>

      {#if options.showProgress && !options.hideDetails && (!song || (playing && duration > 0))}
        <div class="profile-progress">
          <span>{formatClock(currentSeconds)}</span>
          <div class="progress-bar"><div class="progress-fill" style:width="{progress}%"></div></div>
          <span>{formatClock(totalSeconds)}</span>
        </div>
      {/if}

      {#if previewButtons.length > 0}
        <div class="profile-buttons">
          {#each previewButtons as btn}
            <div class="discord-btn">{btn === 'app' ? `Get ${appName}` : buttonLabel[btn]}</div>
          {/each}
        </div>
      {/if}
    </div>

    <div class="preview-caption">{t('成员名单检视')}</div>
    <div class="member-card">
      <div class="member-avatar"></div>
      <div class="member-text">
        <strong>{t('您')}</strong>
        <small>♫ {memberListText}</small>
      </div>
    </div>

    {#if !enabled || isPausedHidden}
      <p class="preview-notice">
        {t(enabled
          ? '已设为暂停时不发布状态。上方的预览仍会即时反映设定变更。'
          : 'Rich Presence 目前处于关闭状态，不会显示于个人档案中。上方的预览仍会即时反映设定变更。')}
      </p>
    {/if}

    <button
      class="reset-btn"
      disabled={busy}
      onclick={() => change(enabled, true, { ...discordDefaults })}
    >
      <RotateCcw size={14} />
      <span>{t('重设为预设值')}</span>
    </button>
  </aside>
</div>

<style>
  .discord-layout {
    display: grid;
    grid-template-columns: minmax(0, 1.35fr) minmax(280px, 0.95fr);
    gap: 20px;
    align-items: start;
  }
  @media (max-width: 820px) {
    .discord-layout {
      grid-template-columns: 1fr;
    }
  }
  .discord-controls {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .discord-group {
    display: flex;
    flex-direction: column;
    gap: 8px;
    transition: opacity 0.15s ease;
  }
  .discord-group.section-dim {
    opacity: 0.55;
  }
  .section-intro {
    margin-top: 8px;
  }
  .section-intro .settings-group-title {
    margin: 4px 0;
  }
  .section-sub {
    margin: 0 0 6px;
    font-size: 12px;
    color: var(--muted);
    line-height: 1.45;
  }
  .discord-select,
  .discord-input {
    min-width: 156px;
    max-width: 210px;
    padding: 7px 10px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font: inherit;
    font-size: 13px;
  }
  .discord-input {
    outline: none;
  }
  .discord-input:focus {
    border-color: var(--accent);
  }

  /* Right Preview Column */
  .discord-preview-pane {
    position: sticky;
    top: 4px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
    border-radius: var(--card-corner, 14px);
    border: 1px solid var(--border);
    background: var(--surface);
  }
  .preview-header {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
  }
  .preview-badge {
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    color: var(--accent);
  }
  .preview-badge.badge-off {
    background: color-mix(in srgb, var(--muted) 20%, transparent);
    color: var(--muted);
  }
  .preview-caption {
    font-size: 12px;
    font-weight: 600;
    color: var(--accent);
    margin-top: 2px;
  }

  .profile-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--theme-base, #111) 70%, var(--card));
  }
  .profile-card-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  .dots {
    letter-spacing: 1px;
  }
  .profile-track {
    display: flex;
    align-items: center;
    gap: 11px;
  }
  .profile-cover {
    position: relative;
    width: 60px;
    height: 60px;
    flex: none;
    border-radius: 8px;
    overflow: hidden;
    background: var(--card);
  }
  .profile-cover.cover-linked {
    outline: 1.5px solid var(--accent);
  }
  .sample-art {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, var(--card));
  }
  .provider-badge {
    position: absolute;
    right: -2px;
    bottom: -2px;
    width: 20px;
    height: 20px;
    border-radius: 999px;
    background: #ff0033;
    color: #fff;
    border: 2px solid var(--card);
    display: grid;
    place-items: center;
  }
  .profile-meta {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .profile-meta strong {
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
    display: inline-flex;
    align-items: center;
    gap: 4px;
    overflow-wrap: anywhere;
  }
  .meta-line {
    font-size: 12px;
    color: var(--ink);
    opacity: 0.88;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    overflow-wrap: anywhere;
  }
  .meta-line.subtle {
    color: var(--muted);
    opacity: 1;
  }
  .linked {
    color: var(--accent) !important;
  }

  .profile-progress {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
    font-family: monospace;
    color: var(--muted);
  }
  .progress-bar {
    flex: 1;
    height: 4px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.14);
    overflow: hidden;
  }
  .progress-fill {
    height: 100%;
    background: var(--ink);
    border-radius: 999px;
  }

  .profile-buttons {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .discord-btn {
    padding: 7px 10px;
    border-radius: 6px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--ink);
    font-size: 12px;
    font-weight: 500;
    text-align: center;
  }

  .member-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--theme-base, #111) 70%, var(--card));
  }
  .member-avatar {
    width: 34px;
    height: 34px;
    border-radius: 999px;
    flex: none;
    background: linear-gradient(135deg, var(--accent, #8b5cf6), #ec4899);
  }
  .member-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .member-text strong {
    font-size: 13px;
    color: var(--ink);
  }
  .member-text small {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .preview-notice {
    margin: 2px 0 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--muted);
  }
  .reset-btn {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: 8px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--muted);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  .reset-btn:hover:not(:disabled) {
    color: var(--ink);
    background: var(--hover);
  }
</style>
