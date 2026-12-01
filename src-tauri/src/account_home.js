(() => {
  if (location.origin !== 'https://music.youtube.com' || !(location.pathname === '/' || location.pathname === '/playlist' || location.pathname.startsWith('/browse/') || location.pathname.startsWith('/library/'))) return null;
  if (window.ytcfg?.get?.('LOGGED_IN') !== true) return null;

  const isGenericLabel = value => !value || /(?:settings|account|profile|avatar|menu|设置|設定|菜单|選單|头像|頭像|个人资料|個人資料|打开|開啟)/i.test(value);

  if (!window.__ytmAccountFetchStarted) {
    window.__ytmAccountFetchStarted = true;
    (async () => {
      try {
        const sapisid = (document.cookie.match(/(?:^|;\s*)(?:__Secure-3PAPISID|SAPISID)=([^;]+)/) || [])[1];
        const ctx = window.ytcfg?.get?.('INNERTUBE_CONTEXT');
        if (!sapisid || !ctx) return;
        const ts = Math.floor(Date.now() / 1000);
        const input = new TextEncoder().encode(`${ts} ${sapisid} https://music.youtube.com`);
        const digest = await crypto.subtle.digest('SHA-1', input);
        const hash = [...new Uint8Array(digest)].map(b => b.toString(16).padStart(2, '0')).join('');
        const headers = {
          'Content-Type': 'application/json',
          'Authorization': `SAPISIDHASH ${ts}_${hash}`,
          'X-Goog-AuthUser': String(window.ytcfg?.get?.('SESSION_INDEX') ?? '0'),
        };
        const pageId = window.ytcfg?.get?.('DELEGATED_SESSION_ID');
        if (pageId) headers['X-Goog-PageId'] = pageId;
        const res = await fetch('/youtubei/v1/account/account_menu?prettyPrint=false', {
          method: 'POST',
          credentials: 'include',
          headers,
          body: JSON.stringify({ context: ctx }),
        });
        if (!res.ok) return;
        const json = await res.json();
        const actions = Array.isArray(json?.actions) ? json.actions : [];
        for (const a of actions) {
          const header = a?.openPopupAction?.popup?.multiPageMenuRenderer?.header?.activeAccountHeaderRenderer;
          if (!header) continue;
          const accName = (header.accountName?.simpleText || (header.accountName?.runs || []).map(r => r.text).join('') || '').trim();
          const thumbs = header.accountPhoto?.thumbnails;
          const accAvatar = Array.isArray(thumbs) && thumbs.length ? (thumbs[thumbs.length - 1]?.url || '') : '';
          if (accName || accAvatar) {
            window.__ytmResolvedProfile = {
              name: isGenericLabel(accName) ? '' : accName,
              avatar: /^https:\/\//i.test(accAvatar) ? accAvatar : '',
            };
          }
          break;
        }
      } catch {}
    })();
  }

  const avatarImg = document.querySelector('ytmusic-nav-bar ytmusic-settings-button img#img, ytmusic-masthead ytmusic-settings-button img, #avatar-btn img#img, ytmusic-settings-button img');
  const domAvatar = avatarImg?.src && /^https:\/\//i.test(avatarImg.src) ? avatarImg.src : '';
  const acctBtn = document.querySelector('ytmusic-nav-bar ytmusic-settings-button button, #avatar-btn');
  const label = (acctBtn?.getAttribute('aria-label') || '').trim();
  const cfgName = (window.ytcfg?.get?.('ACCOUNT_NAME') || '').trim();
  const resolved = window.__ytmResolvedProfile || {};
  const name = (resolved.name || (!isGenericLabel(cfgName) ? cfgName : '') || (!isGenericLabel(label) ? label : '') || '').trim();
  const avatar = resolved.avatar || domAvatar;
  const profile = avatar || name ? { name, avatar } : null;

  // The Music page fetched this payload with its own signed-in browser session.
  // Keep the account cookies inside WebView2.
  const rendered = [...document.querySelectorAll('ytmusic-carousel-shelf-renderer,ytmusic-immersive-carousel-shelf-renderer,ytmusic-shelf-renderer,ytmusic-playlist-shelf-renderer,grid-renderer,ytmusic-grid-renderer')]
    .filter(node => !node.closest('[hidden]'))
    .map(node => {
      const type = {'ytmusic-carousel-shelf-renderer':'musicCarouselShelfRenderer','ytmusic-shelf-renderer':'musicShelfRenderer','ytmusic-immersive-carousel-shelf-renderer':'musicImmersiveCarouselShelfRenderer','ytmusic-playlist-shelf-renderer':'musicPlaylistShelfRenderer'}[node.localName] ?? 'gridRenderer';
      return node.data?.contents || node.data?.items ? {[type]:node.data} : null;
    }).filter(Boolean);
  if (rendered.length >= 6) return { shelves: rendered, profile };
  const response = document.querySelector('ytmusic-browse-response')?.data;
  if (response?.contents) return { shelves: { contents: response.contents }, profile };
  const appResponse = document.querySelector('ytmusic-app')?.data?.response;
  if (appResponse?.contents) return { shelves: { contents: appResponse.contents }, profile };
  const initial = window.ytInitialData;
  if (initial?.contents) return { shelves: { contents: initial.contents }, profile };
  if (rendered.length) return { shelves: rendered, profile };

  for (const script of document.scripts) {
    const text = script.textContent;
    if (!text.includes('ytInitialData') && !text.includes('ytInitialDataCallback')) continue;
    const match = text.match(/(?:var\s+ytInitialData\s*=|ytInitialDataCallback\s*\()\s*(\{.*\})\s*[);]/s);
    if (!match) continue;
    try {
      const data = JSON.parse(match[1]);
      if (data.contents) return { shelves: { contents: data.contents }, profile };
    } catch {
      // The page can have multiple bootstrap scripts.
    }
  }
  return null;
})()
