import { trackArtist } from './recommendation';

type Count = { title: string; artist: string; count: number };
export type Day = { date: string; seconds: number; starts: number; tracks: Record<string, Count> };

const key = 'next-listening-stats-v1';
const retention = 366;
const empty = (date: string): Day => ({ date, seconds: 0, starts: 0, tracks: {} });

function dayKey(date: Date) {
  return [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((value, index) => String(value).padStart(index ? 2 : 4, '0')).join('-');
}

export function readStats(): Day[] {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    if (Array.isArray(data)) return data.filter(row => /^\d{4}-\d{2}-\d{2}$/.test(row?.date) && typeof row.seconds === 'number' && typeof row.starts === 'number' && row.tracks && typeof row.tracks === 'object').slice(0, retention);
  } catch {}
  return [];
}

export function createListeningStats() {
  let days: Day[] | null = null;
  let pending = false;
  let lastSave = 0;
  function today() {
    days ??= readStats();
    const date = dayKey(new Date());
    let row = days.find(item => item.date === date);
    if (!row) {
      row = empty(date);
      days = [row, ...days].sort((a, b) => b.date.localeCompare(a.date)).slice(0, retention);
    }
    return row;
  }
  function flush() {
    if (!pending || !days) return;
    try {
      localStorage.setItem(key, JSON.stringify(days));
      pending = false;
    } catch {}
    lastSave = Date.now();
  }
  return {
    start(song: { id: string; title: string; detail: string }) {
      const day = today();
      const id = 'song-' + song.id;
      const track = day.tracks[id];
      day.starts++;
      if (track) track.count++;
      else if (Object.keys(day.tracks).length < 60) {
        day.tracks[id] = { title: song.title.slice(0, 150), artist: trackArtist(song.detail).slice(0, 120), count: 1 };
      }
      pending = true;
      if (Date.now() - lastSave >= 15000) flush();
    },
    listen(seconds: number) {
      if (seconds <= 0 || seconds > 2) return;
      today().seconds += seconds;
      pending = true;
      if (Date.now() - lastSave >= 15000) flush();
    },
    flush,
  };
}

export function periodStats(days: Day[], length: number) {
  const now = new Date();
  const cutoff = new Date(now.getFullYear(), now.getMonth(), now.getDate() - length + 1);
  const dates = days.filter(day => day.date >= dayKey(cutoff) && day.date <= dayKey(now));
  const tracks = new Map<string, Count>();
  const artists = new Map<string, number>();
  let starts = 0;
  let seconds = 0;
  const activity = new Set<string>();
  for (const day of dates) {
    starts += day.starts;
    seconds += day.seconds;
    if (day.starts || day.seconds) activity.add(day.date);
    for (const [id, track] of Object.entries(day.tracks)) {
      tracks.set(id, { ...track, count: track.count + (tracks.get(id)?.count ?? 0) });
      if (track.artist) artists.set(track.artist, (artists.get(track.artist) ?? 0) + track.count);
    }
  }
  return {
    starts,
    seconds,
    days: activity.size,
    songs: [...tracks.values()].sort((a, b) => b.count - a.count).slice(0, 10),
    artists: [...artists].sort((a, b) => b[1] - a[1]).slice(0, 10),
    activity: Array.from({ length: Math.min(length, 30) }, (_, index) => {
      const date = dayKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - Math.min(length, 30) + index + 1));
      const day = dates.find(row => row.date === date);
      return { date, seconds: day?.seconds ?? 0 };
    }),
  };
}

export function yearlyRecap(days: Day[], year = new Date().getFullYear()) {
  const prefix = `${year}-`;
  const dates = days.filter(day => day.date.startsWith(prefix));
  const tracks = new Map<string, Count & { id: string }>();
  const artists = new Map<string, number>();
  const monthSeconds = Array.from({ length: 12 }, (_, idx) => ({
    month: `${idx + 1}月`,
    seconds: 0,
    starts: 0,
  }));
  let starts = 0;
  let seconds = 0;
  let activeDays = 0;

  for (const day of dates) {
    starts += day.starts;
    seconds += day.seconds;
    if (day.starts || day.seconds) activeDays++;
    const mIdx = Number(day.date.slice(5, 7)) - 1;
    if (mIdx >= 0 && mIdx < 12) {
      monthSeconds[mIdx].seconds += day.seconds;
      monthSeconds[mIdx].starts += day.starts;
    }
    for (const [key, track] of Object.entries(day.tracks)) {
      const id = key.startsWith('song-') ? key.slice(5) : key;
      const prev = tracks.get(id);
      tracks.set(id, {
        id,
        title: track.title,
        artist: track.artist,
        count: track.count + (prev?.count ?? 0),
      });
      if (track.artist) {
        artists.set(track.artist, (artists.get(track.artist) ?? 0) + track.count);
      }
    }
  }

  return {
    year,
    starts,
    seconds,
    days: activeDays,
    songs: [...tracks.values()].sort((a, b) => b.count - a.count).slice(0, 25),
    artists: [...artists.entries()].sort((a, b) => b[1] - a[1]).slice(0, 15),
    months: monthSeconds,
  };
}

