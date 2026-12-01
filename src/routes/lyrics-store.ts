import { invoke } from '@tauri-apps/api/core';

export type TimedWord = { text: string; start: number; end: number };
export type LyricLine = { time: number; text: string; translation?: string; romanization?: string; words?: TimedWord[]; romanizationWords?: TimedWord[]; background?: boolean; voice?: string };
export type LyricVersion = { id: string; name: string; synced: boolean; lines: LyricLine[] };

export type LyricSourceKind = 'syllable' | 'word' | 'line' | 'text' | 'local';

export interface LyricSourceDef {
  id: string;
  name: string;
  kind: LyricSourceKind;
  kindLabel: '音节' | '逐字' | '逐行' | '文本' | '本地';
  provider: string;
}

export const lyricSources: Record<string, LyricSourceDef> = {
  better_syllable: { id: 'better_syllable', name: 'Better Lyrics', kind: 'syllable', kindLabel: '音节', provider: 'better' },
  lyricsplus_syllable: { id: 'lyricsplus_syllable', name: 'LyricsPlus', kind: 'syllable', kindLabel: '音节', provider: 'lyricsplus' },
  unison_syllable: { id: 'unison_syllable', name: 'Unison', kind: 'syllable', kindLabel: '音节', provider: 'unison' },
  binilyrics_syllable: { id: 'binilyrics_syllable', name: 'BiniLyrics', kind: 'syllable', kindLabel: '音节', provider: 'binilyrics' },
  unison_word: { id: 'unison_word', name: 'Unison', kind: 'word', kindLabel: '逐字', provider: 'unison' },
  better_portato_word: { id: 'better_portato_word', name: 'Better Lyrics Portato', kind: 'word', kindLabel: '逐字', provider: 'better_portato' },
  musixmatch_word: { id: 'musixmatch_word', name: 'Musixmatch', kind: 'word', kindLabel: '逐字', provider: 'musixmatch' },
  better_line: { id: 'better_line', name: 'Better Lyrics', kind: 'line', kindLabel: '逐行', provider: 'better' },
  lyricsplus_line: { id: 'lyricsplus_line', name: 'LyricsPlus', kind: 'line', kindLabel: '逐行', provider: 'lyricsplus' },
  unison_line: { id: 'unison_line', name: 'Unison', kind: 'line', kindLabel: '逐行', provider: 'unison' },
  youtube_captions_line: { id: 'youtube_captions_line', name: 'YouTube Captions', kind: 'line', kindLabel: '逐行', provider: 'captions' },
  binilyrics_line: { id: 'binilyrics_line', name: 'BiniLyrics', kind: 'line', kindLabel: '逐行', provider: 'binilyrics' },
  kugou_line: { id: 'kugou_line', name: 'KuGou', kind: 'line', kindLabel: '逐行', provider: 'kugou' },
  zemer_line: { id: 'zemer_line', name: 'Zemer', kind: 'line', kindLabel: '逐行', provider: 'zemer' },
  lrclib_line: { id: 'lrclib_line', name: 'LRCLIB', kind: 'line', kindLabel: '逐行', provider: 'lrclib' },
  better_legato_line: { id: 'better_legato_line', name: 'Better Lyrics Legato', kind: 'line', kindLabel: '逐行', provider: 'better_legato' },
  musixmatch_line: { id: 'musixmatch_line', name: 'Musixmatch', kind: 'line', kindLabel: '逐行', provider: 'musixmatch' },
  youtube_music_text: { id: 'youtube_music_text', name: 'YouTube Music', kind: 'text', kindLabel: '文本', provider: 'youtube' },
  unison_text: { id: 'unison_text', name: 'Unison', kind: 'text', kindLabel: '文本', provider: 'unison' },
  lrclib_text: { id: 'lrclib_text', name: 'LRCLIB', kind: 'text', kindLabel: '文本', provider: 'lrclib' },
  legacy: { id: 'legacy', name: '缓存歌词 / 已保存版本', kind: 'local', kindLabel: '缓存' as any, provider: 'legacy' },
};

export const defaultSourceOrder: string[] = [
  'legacy',
  'better_syllable',
  'lyricsplus_syllable',
  'unison_syllable',
  'binilyrics_syllable',
  'unison_word',
  'better_portato_word',
  'musixmatch_word',
  'better_line',
  'lyricsplus_line',
  'unison_line',
  'youtube_captions_line',
  'binilyrics_line',
  'kugou_line',
  'zemer_line',
  'lrclib_line',
  'better_legato_line',
  'musixmatch_line',
  'youtube_music_text',
  'unison_text',
  'lrclib_text',
];

export const lyricProviders: Record<string, string> = {
  legacy: '已保存的版本',
  lrclib: 'LRCLIB',
  youtube: 'YouTube Music',
  ...Object.fromEntries(Object.values(lyricSources).map(s => [s.id, s.name])),
};

export type LyricProvider = string;

export type LyricSettings = {
  order: string[];
  disabled: string[];
  preferTimed: boolean;
  preferWord: boolean;
  enhancedLyrics: boolean;
  translation: boolean;
  romanization: boolean;
};

export const defaultLyricSettings: LyricSettings = {
  order: [...defaultSourceOrder],
  disabled: [],
  preferTimed: true,
  preferWord: true,
  enhancedLyrics: true,
  translation: true,
  romanization: true,
};

type Cached = { saved: number; rows: LyricVersion[]; queried?: string[] };
type Preferences = { source?: string; offset?: number };
const cacheKey = 'next-lyrics-cache';
const preferenceKey = 'next-lyrics-preferences';
const settingsKey = 'next-lyrics-settings';
const pending = new Map<string, Promise<LyricVersion[]>>();
let cacheEpoch = 0;

export function readLyricSettings(): LyricSettings {
  const value = (load<unknown>(settingsKey) as Partial<LyricSettings>) ?? {};
  const savedOrder = Array.isArray(value.order) ? value.order : [];
  const mappedSavedOrder = savedOrder.map(k => {
    if (k === 'lrclib') return 'lrclib_line';
    if (k === 'youtube') return 'youtube_music_text';
    return k;
  });
  const order = [...new Set([...mappedSavedOrder.filter(k => Object.hasOwn(lyricSources, k)), ...defaultSourceOrder])];
  const disabled = Array.isArray(value.disabled)
    ? value.disabled.map(k => (k === 'lrclib' ? 'lrclib_line' : k === 'youtube' ? 'youtube_music_text' : k))
        .filter(k => Object.hasOwn(lyricSources, k))
    : [];
  return {
    order,
    disabled,
    preferTimed: value.preferTimed !== false,
    preferWord: value.preferWord !== false,
    enhancedLyrics: value.enhancedLyrics !== false,
    translation: value.translation !== false,
    romanization: value.romanization !== false,
  };
}

export function storeLyricSettings(settings: LyricSettings) {
  localStorage.setItem(settingsKey, JSON.stringify(settings));
}

export function enabledOnlineProviders(settings: LyricSettings): string[] {
  return settings.order.filter(id => id !== 'legacy' && !settings.disabled.includes(id));
}

export function lyricProvider(row: LyricVersion): string {
  if (row.id.startsWith('legacy:')) return 'legacy';
  if (row.id === 'better:syllable') return 'better_syllable';
  if (row.id === 'lyricsplus:syllable') return 'lyricsplus_syllable';
  if (row.id === 'unison:syllable') return 'unison_syllable';
  if (row.id === 'binilyrics:syllable') return 'binilyrics_syllable';
  if (row.id === 'unison:word') return 'unison_word';
  if (row.id === 'better_portato:word' || row.id.startsWith('qq:')) return 'better_portato_word';
  if (row.id === 'musixmatch:word') return 'musixmatch_word';
  if (row.id === 'better:line') return 'better_line';
  if (row.id === 'lyricsplus:line') return 'lyricsplus_line';
  if (row.id === 'unison:line') return 'unison_line';
  if (row.id === 'captions:line' || row.id.startsWith('captions')) return 'youtube_captions_line';
  if (row.id === 'binilyrics:line' || row.id.startsWith('binimum:')) return 'binilyrics_line';
  if (row.id === 'kugou:line') return 'kugou_line';
  if (row.id === 'zemer:line' || row.id === 'zemer:text') return 'zemer_line';
  if (row.id === 'lrclib-synced' || row.id === 'lrclib:line') return 'lrclib_line';
  if (row.id === 'better_legato:line' || row.id.startsWith('kugou:')) return 'better_legato_line';
  if (row.id === 'musixmatch:line') return 'musixmatch_line';
  if (row.id === 'youtube' || row.id === 'youtube:text') return 'youtube_music_text';
  if (row.id === 'unison:text') return 'unison_text';
  if (row.id === 'lrclib-text' || row.id === 'lrclib:text') return 'lrclib_text';

  // Fallbacks by content type
  if (row.lines.some(l => l.words && l.words.length > 0)) {
    if (row.name.toLowerCase().includes('unison')) return 'unison_word';
    if (row.name.toLowerCase().includes('musixmatch')) return 'musixmatch_word';
    return 'better_portato_word';
  }
  if (row.synced) {
    if (row.name.toLowerCase().includes('unison')) return 'unison_line';
    if (row.name.toLowerCase().includes('caption')) return 'youtube_captions_line';
    return 'lrclib_line';
  }
  if (row.name.toLowerCase().includes('lrclib')) return 'lrclib_text';
  return 'youtube_music_text';
}

export function sortLyrics(rows: LyricVersion[], settings: LyricSettings) {
  const hasWords = (row: LyricVersion) => row.lines.some(line => line.words && line.words.length > 0);
  const rank = (row: LyricVersion) => {
    if (hasWords(row)) return 3; // Word/syllable
    if (row.synced) return 2;    // Line synced
    return 1;                    // Plain text
  };

  return rows
    .filter(row => !settings.disabled.includes(lyricProvider(row)))
    .sort((a, b) => {
      const provA = lyricProvider(a);
      const provB = lyricProvider(b);
      const idxA = settings.order.indexOf(provA);
      const idxB = settings.order.indexOf(provB);
      const orderA = idxA === -1 ? 999 : idxA;
      const orderB = idxB === -1 ? 999 : idxB;

      // Cached/saved lyrics always keep highest priority when placed at top / enabled.
      if (provA === 'legacy' && provB !== 'legacy' && orderA <= orderB) return -1;
      if (provB === 'legacy' && provA !== 'legacy' && orderB <= orderA) return 1;

      if (settings.preferWord) {
        const rankDiff = rank(b) - rank(a);
        if (rankDiff !== 0) return rankDiff;
        return orderA - orderB;
      }
      if (settings.preferTimed) {
        const timedA = a.synced ? 1 : 0;
        const timedB = b.synced ? 1 : 0;
        if (timedB !== timedA) return timedB - timedA;
      }
      return orderA - orderB;
    });
}

function load<T>(key: string): Record<string, T> {
  try { return JSON.parse(localStorage.getItem(key) ?? '{}') ?? {}; }
  catch { return {}; }
}

function save<T>(key: string, id: string, value: T, limit: number) {
  try {
    const entries = Object.entries(load<T>(key)).filter(([track]) => track !== id);
    localStorage.setItem(key, JSON.stringify(Object.fromEntries([[id, value], ...entries.slice(0, limit - 1)])));
  } catch { /* Keep the active track usable if the profile storage is full. */ }
}

export function cachedLyrics(id: string) { return load<Cached>(cacheKey)[id]; }

export function lyricsCacheStats() {
  const content = localStorage.getItem(cacheKey);
  return {tracks: Object.keys(load<Cached>(cacheKey)).length, bytes: new TextEncoder().encode(content ?? '').length};
}

export function clearLyricsCache() {
  localStorage.removeItem(cacheKey);
  cacheEpoch++;
  pending.clear();
}

function saveLyrics(id: string, rows: LyricVersion[], queried: string[]) {
  if (rows.length && JSON.stringify(rows).length <= 480_000) save(cacheKey, id, { saved: Date.now(), rows, queried }, 150);
}

export function freshLyrics(entry: Cached | undefined, providers: string[]) {
  return Boolean(
    entry &&
    Array.isArray(entry.rows) &&
    entry.rows.length > 0 &&
    Date.now() - entry.saved < 7 * 86400_000 &&
    providers.every(provider => (entry.queried ?? []).includes(provider))
  );
}

export function fetchLyrics(song: {id: string; title: string; detail: string; cover: string}, duration: number | null, providers: string[], forceRefresh = false) {
  const key = `${song.id}:${providers.join(',')}:${forceRefresh ? '1' : '0'}`;
  const inflight = pending.get(key);
  if (inflight) return inflight;
  const epoch = cacheEpoch;
  const task = invoke<LyricVersion[]>('song_lyrics', {song, duration, providers, forceRefresh})
    .then(rows => { if (epoch === cacheEpoch) saveLyrics(song.id, rows, providers); return rows; })
    .finally(() => { if (pending.get(key) === task) pending.delete(key); });
  pending.set(key, task);
  return task;
}

export function prefetchLyrics(song: Parameters<typeof fetchLyrics>[0], providers: string[]) {
  if (providers.length && !freshLyrics(cachedLyrics(song.id), providers)) void fetchLyrics(song, null, providers).catch(() => {});
}

export function lyricPreferences(id: string) { return load<Preferences>(preferenceKey)[id] ?? {}; }

export function saveLyricPreferences(id: string, source: string, offset: number) {
  if (id) save(preferenceKey, id, {source, offset}, 1500);
}
