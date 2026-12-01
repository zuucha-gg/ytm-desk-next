function collect(expected) {
  if (location.origin !== 'https://music.youtube.com') throw Error('请打开 YouTube Music。');
  const playlist = new URL(location.href).searchParams.get('list');
  if (expected ? playlist !== expected : !location.pathname.startsWith('/library')) {
    throw Error('请在桌面端刚打开的音乐库或歌单页同步。');
  }
  const selector = expected ? 'a[href*="watch?"]' : 'a[href*="playlist?"]';
  const root = document.querySelector('ytmusic-browse-response:not([hidden])') || document.querySelector('ytmusic-browse-response');
  if (!root) throw Error('音乐库还在加载，请稍后再试。');
  const found = new Map();
  for (const link of root.querySelectorAll(selector)) {
    const url = new URL(link.href);
    const id = url.searchParams.get(expected ? 'v' : 'list');
    const row = link.closest('ytmusic-two-row-item-renderer,ytmusic-responsive-list-item-renderer,ytmusic-playlist-shelf-renderer > *');
    if (!row || !row.getClientRects().length || !id || found.has(id)) continue;
    const title = link.textContent.trim() || row.querySelector('.title')?.textContent.trim();
    if (!title) continue;
    const covers = [...new Set([...row.querySelectorAll('ytmusic-thumbnail-renderer img,yt-img-shadow img, img')].flatMap(img =>
      [img.currentSrc, img.getAttribute('src'), img.getAttribute('data-src')].flatMap(raw => {
        if (!raw) return [];
        try {
          const image = new URL(raw, location.origin);
          return image.protocol === 'https:' ? [image.href] : [];
        } catch { return []; }
      })
    ))].slice(0, 3);
    found.set(id, {id, title, detail: row.querySelector('.secondary-flex-columns,.subtitle')?.textContent.trim() || '',
      cover: covers[0] || '', coverAlternatives: covers.slice(1)});
    if(found.size >= 2000) break;
  }
  return [...found.values()];
}
