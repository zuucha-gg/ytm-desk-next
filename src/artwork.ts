const cdnRoots = ['googleusercontent.com', 'ggpht.com', 'ytimg.com'];
const exactImageHosts = new Set(['music.youtube.com', 'www.gstatic.com', 'music.gstatic.com']);

export type Cover = {
  id?: string;
  cover?: string;
  coverAlternatives?: string[];
};

export function safeArtwork(raw?: string): string | undefined {
  if (!raw || raw.length > 4096) return undefined;
  try {
    const url = new URL(raw.startsWith('//') ? `https:${raw}` : raw);
    if (url.protocol !== 'https:' || url.port || url.username || url.password) return undefined;
    if (exactImageHosts.has(url.hostname) || cdnRoots.some(root =>
      url.hostname === root || url.hostname.endsWith(`.${root}`))) return url.href;
  } catch {
    return undefined;
  }
  return undefined;
}

export function upgradeArtworkUrl(raw: string, size = 1200): string {
  try {
    const u = new URL(raw);
    const host = u.hostname.toLowerCase();
    if (host.endsWith('googleusercontent.com') || host.endsWith('ggpht.com')) {
      let href = u.href;
      if (/=w\d+-h\d+/i.test(href)) {
        href = href.replace(/=w\d+-h\d+[^/?#\s]*/i, `=w${size}-h${size}-l90-rj`);
        return href;
      }
      if (/=s\d+/i.test(href)) {
        href = href.replace(/=s\d+[^/?#\s]*/i, `=s${size}-c-no`);
        return href;
      }
    }
    if (host === 'i.ytimg.com' || host.endsWith('.ytimg.com')) {
      const m = u.pathname.match(/^\/vi(_webp)?\/([\w-]{11})\/(default|mqdefault|hqdefault|sddefault)\.(jpg|webp)$/i);
      if (m) {
        return `https://i.ytimg.com/vi/${m[2]}/maxresdefault.jpg`;
      }
    }
  } catch {
    return raw;
  }
  return raw;
}

export function artworkSources(item?: Cover | null, other?: Cover | null): string[] {
  const candidates = [item?.cover, ...(item?.coverAlternatives ?? []), other?.cover, ...(other?.coverAlternatives ?? [])];
  const values: string[] = [];
  for (const raw of candidates) {
    const clean = safeArtwork(raw);
    if (!clean) continue;
    const upgraded = safeArtwork(upgradeArtworkUrl(clean));
    if (upgraded && upgraded !== clean) values.push(upgraded);
    values.push(clean);
  }
  if (item?.id && /^[\w-]{11}$/.test(item.id)) {
    values.push(
      `https://i.ytimg.com/vi/${item.id}/maxresdefault.jpg`,
      `https://i.ytimg.com/vi/${item.id}/sddefault.jpg`,
      `https://i.ytimg.com/vi/${item.id}/hqdefault.jpg`
    );
  }
  return [...new Set(values.map(safeArtwork).filter((url): url is string => !!url))].slice(0, 6);
}
