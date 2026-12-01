(function () {
  const byId = id => document.getElementById(id);
  const invoke = (cmd, args) => {
    const fn =
      (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) ||
      (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke);
    return fn ? fn(cmd, args || {}) : Promise.resolve();
  };

  const cardEl = byId('card');
  const trackEl = document.querySelector('.track');
  const coverEl = byId('cover');
  const titleEl = byId('title');
  const artistEl = byId('artist');
  const statusEl = byId('status');
  const timeEl = byId('time');
  const progTrack = byId('prog-track');
  const progFill = byId('prog-fill');
  const toolsEl = byId('tools');
  const widthInput = byId('width');
  const widthOut = byId('width-value');
  const scaleInput = byId('scale');
  const scaleOut = byId('scale-value');
  const opacityInput = byId('opacity');
  const opacityOut = byId('opacity-value');
  const bgOpacityInput = byId('bg-opacity');
  const bgOpacityOut = byId('bg-opacity-out') || byId('bg-opacity-value');
  const colorPick = byId('color-pick');
  const coverToggle = byId('cover-toggle');
  const progToggle = byId('prog-toggle');
  const swatches = [...document.querySelectorAll('.swatch')];

  let lastCover = '';
  let stateEditing = false;
  let lastFitHeight = 0;

  const i18nWidget = {
    'zh-CN': {
      idle: '等待播放', width: '宽度', widthLess: '缩窄悬浮窗', widthMore: '加宽悬浮窗',
      opacity: '卡片透明度', scale: '字体与尺寸', bg: '背景底色',
      cover: '封面', prog: '进度', lock: '锁定穿透', close: '关闭',
    },
    'zh-TW': {
      idle: '等待播放', width: '寬度', widthLess: '縮窄懸浮窗', widthMore: '加寬懸浮窗',
      opacity: '卡片透明度', scale: '字體與尺寸', bg: '背景底色',
      cover: '封面', prog: '進度', lock: '鎖定穿透', close: '關閉',
    },
    'en': {
      idle: 'Idle', width: 'Width', widthLess: 'Decrease width', widthMore: 'Increase width',
      opacity: 'Card opacity', scale: 'Text & size', bg: 'Background',
      cover: 'Cover', prog: 'Progress', lock: 'Lock', close: 'Close',
    },
    'ja': {
      idle: '待機中', width: '幅', widthLess: '幅を狭くする', widthMore: '幅を広くする',
      opacity: 'カード不透明度', scale: '文字とサイズ', bg: '背景濃度',
      cover: 'カバー', prog: '進捗', lock: '固定', close: '閉じる',
    },
    'ko': {
      idle: '대기 중', width: '너비', widthLess: '너비 줄이기', widthMore: '너비 늘리기',
      opacity: '카드 투명도', scale: '글자 및 크기', bg: '배경 농도',
      cover: '커버', prog: '진행률', lock: '잠금', close: '닫기',
    },
    'ms': {
      idle: 'Melahu', width: 'Lebar', widthLess: 'Kurangkan lebar', widthMore: 'Tambah lebar',
      opacity: 'Kelegapan kad', scale: 'Teks & saiz', bg: 'Latar belakang',
      cover: 'Kulit', prog: 'Kemajuan', lock: 'Kunci', close: 'Tutup',
    },
  };
  let curLocaleDict = i18nWidget['zh-CN'];
  function applyNowWidgetI18n() {
    let loc = 'zh-CN';
    try { loc = localStorage.getItem('next-language') || 'zh-CN'; } catch {}
    const d = i18nWidget[loc] || i18nWidget['zh-CN'];
    curLocaleDict = d;
    const wHead = document.querySelector('.ctrl-head span');
    if (wHead) wHead.textContent = d.width;
    byId('width-less')?.setAttribute('aria-label', d.widthLess);
    byId('width-more')?.setAttribute('aria-label', d.widthMore);
    const inlines = document.querySelectorAll('.ctrl-inline span');
    if (inlines[0]) inlines[0].textContent = d.opacity;
    if (inlines[1]) inlines[1].textContent = d.scale;
    if (inlines[2]) inlines[2].textContent = d.bg;
    const chks = document.querySelectorAll('.actions .chk');
    if (chks[0] && chks[0].lastChild) chks[0].lastChild.textContent = ' ' + d.cover;
    if (chks[1] && chks[1].lastChild) chks[1].lastChild.textContent = ' ' + d.prog;
    const lockBtn = byId('lock');
    if (lockBtn) lockBtn.textContent = d.lock;
    const closeBtn = byId('close');
    if (closeBtn) closeBtn.textContent = d.close;
  }
  applyNowWidgetI18n();
  window.addEventListener('storage', e => { if (e.key === 'next-language') applyNowWidgetI18n(); });
  let configTimer = null;
  let currentCfg = {
    width: 340,
    opacity: 100,
    fontScale: 100,
    bgOpacity: 92,
    color: '#ffffff',
    cover: true,
    showProgress: true,
  };

  function fmtTime(sec) {
    const s = Math.max(0, Math.floor(Number(sec) || 0));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const r = s % 60;
    const mm = h > 0 ? String(m).padStart(2, '0') : String(m);
    const ss = String(r).padStart(2, '0');
    return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
  }

  function setSliderTrack(input) {
    if (!input) return;
    const min = Number(input.min || 0);
    const max = Number(input.max || 100);
    const val = Number(input.value || min);
    const pct = max > min ? ((val - min) / (max - min)) * 100 : 0;
    input.style.setProperty('--pct', Math.max(0, Math.min(100, pct)).toFixed(1) + '%');
  }

  function applyVisualVars(cfg, editing) {
    const scaleVal = (cfg.fontScale ?? 100) / 100;
    const bgAlpha = ((cfg.bgOpacity ?? 92) / 100).toFixed(2);
    const col = String(cfg.color || '#ffffff').toLowerCase();
    document.documentElement.style.setProperty('--widget-scale', String(scaleVal));
    document.documentElement.style.setProperty('--widget-bg-alpha', bgAlpha);
    document.documentElement.style.setProperty('--widget-ink', col);
    const op = String((cfg.opacity ?? 100) / 100);
    cardEl.style.opacity = editing ? '1' : op;
    trackEl.style.opacity = editing ? op : '1';
  }

  function fitWindowHeight() {
    if (!cardEl) return;
    const needed = Math.ceil(cardEl.getBoundingClientRect().height) + 8;
    if (needed >= 76 && Math.abs(needed - lastFitHeight) >= 4) {
      lastFitHeight = needed;
      void invoke('now_widget_fit', { height: needed }).catch(() => {});
    }
  }

  function patchConfig(patch, debounceMs) {
    currentCfg = { ...currentCfg, ...patch };
    applyVisualVars(currentCfg, stateEditing);
    if (configTimer) {
      clearTimeout(configTimer);
      configTimer = null;
    }
    const payload = {
      width: Number(currentCfg.width),
      opacity: Number(currentCfg.opacity),
      fontScale: Number(currentCfg.fontScale),
      bgOpacity: Number(currentCfg.bgOpacity),
      color: String(currentCfg.color || '#ffffff'),
      cover: currentCfg.cover !== false,
      showProgress: currentCfg.showProgress !== false,
    };
    if (debounceMs > 0) {
      configTimer = setTimeout(() => {
        configTimer = null;
        void invoke('now_widget_config', payload).catch(() => {});
      }, debounceMs);
    } else {
      void invoke('now_widget_config', payload).catch(() => {});
    }
  }

  window.__ytmNowWidgetSetState = function (next) {
    if (!next) return;
    const cfg = next.settings || currentCfg;
    const editing = !!next.editing;
    const modeChanged = stateEditing !== editing;
    stateEditing = editing;
    currentCfg = { ...currentCfg, ...cfg };
    document.body.classList.toggle('editing', editing);

    applyVisualVars(currentCfg, editing);
    toolsEl.hidden = !editing;

    titleEl.textContent = next.title || curLocaleDict.idle;
    artistEl.textContent = next.artist || '';
    statusEl.textContent = next.playing ? '♪' : '';

    const showProg = currentCfg.showProgress !== false;
    progTrack.hidden = !showProg;
    const dur = Number(next.duration || 0);
    const pos = Number(next.position || 0);
    if (timeEl) {
      timeEl.textContent = dur > 0 ? `${fmtTime(pos)} / ${fmtTime(dur)}` : (pos > 0 ? fmtTime(pos) : '');
    }
    const pct = dur > 0 ? Math.max(0, Math.min(100, (pos / dur) * 100)) : 0;
    progFill.style.width = pct.toFixed(1) + '%';

    const src = currentCfg.cover !== false ? (next.cover || '') : '';
    if (src !== lastCover) {
      lastCover = src;
      coverEl.hidden = true;
      if (src) coverEl.src = src;
      else coverEl.removeAttribute('src');
    }

    const active = document.activeElement;
    if (active !== widthInput) {
      widthInput.value = String(currentCfg.width || 340);
      widthOut.textContent = (currentCfg.width || 340) + ' px';
      setSliderTrack(widthInput);
    }
    if (active !== scaleInput) {
      scaleInput.value = String(currentCfg.fontScale || 100);
      scaleOut.textContent = (currentCfg.fontScale || 100) + '%';
      setSliderTrack(scaleInput);
    }
    if (active !== opacityInput) {
      opacityInput.value = String(currentCfg.opacity ?? 100);
      opacityOut.textContent = (currentCfg.opacity ?? 100) + '%';
      setSliderTrack(opacityInput);
    }
    if (active !== bgOpacityInput) {
      bgOpacityInput.value = String(currentCfg.bgOpacity ?? 92);
      bgOpacityOut.textContent = (currentCfg.bgOpacity ?? 92) + '%';
      setSliderTrack(bgOpacityInput);
    }
    const col = String(currentCfg.color || '#ffffff').toLowerCase();
    colorPick.value = col;
    for (const s of swatches) {
      s.classList.toggle('active', (s.dataset.color || '').toLowerCase() === col);
    }
    coverToggle.checked = currentCfg.cover !== false;
    progToggle.checked = showProg;

    if (modeChanged) {
      lastFitHeight = 0;
      requestAnimationFrame(fitWindowHeight);
    }
  };

  coverEl.onload = () => { coverEl.hidden = !lastCover; };
  coverEl.onerror = () => { coverEl.hidden = true; };

  // Explicit native OS drag ONLY on non-interactive surfaces (never intercepts sliders/buttons/checkboxes)
  document.addEventListener('mousedown', e => {
    if (e.button !== 0 || !stateEditing) return;
    if (e.target && e.target.closest('button, input, select, option, label, summary, a')) return;
    e.preventDefault();
    void invoke('now_widget_start_drag').catch(() => {});
  });

  document.addEventListener('keydown', e => {
    if (!stateEditing) return;
    if (e.target && /^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      void invoke('now_widget_lock');
      return;
    }
    const step = e.shiftKey ? 10 : 1;
    const map = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const delta = map[e.key];
    if (delta) {
      e.preventDefault();
      void invoke('now_widget_nudge', { dx: delta[0], dy: delta[1] });
    }
  });

  widthInput.oninput = () => {
    widthOut.textContent = widthInput.value + ' px';
    setSliderTrack(widthInput);
  };
  widthInput.onchange = () => patchConfig({ width: Number(widthInput.value) }, 0);
  byId('width-less').onclick = () => {
    const v = Math.max(260, Number(widthInput.value) - 20);
    widthInput.value = String(v);
    widthOut.textContent = v + ' px';
    setSliderTrack(widthInput);
    patchConfig({ width: v }, 0);
  };
  byId('width-more').onclick = () => {
    const v = Math.min(620, Number(widthInput.value) + 20);
    widthInput.value = String(v);
    widthOut.textContent = v + ' px';
    setSliderTrack(widthInput);
    patchConfig({ width: v }, 0);
  };

  opacityInput.oninput = () => {
    opacityOut.textContent = opacityInput.value + '%';
    setSliderTrack(opacityInput);
    patchConfig({ opacity: Number(opacityInput.value) }, 60);
  };
  opacityInput.onchange = () => patchConfig({ opacity: Number(opacityInput.value) }, 0);

  scaleInput.oninput = () => {
    scaleOut.textContent = scaleInput.value + '%';
    setSliderTrack(scaleInput);
    patchConfig({ fontScale: Number(scaleInput.value) }, 80);
  };
  scaleInput.onchange = () => patchConfig({ fontScale: Number(scaleInput.value) }, 0);

  bgOpacityInput.oninput = () => {
    bgOpacityOut.textContent = bgOpacityInput.value + '%';
    setSliderTrack(bgOpacityInput);
    patchConfig({ bgOpacity: Number(bgOpacityInput.value) }, 60);
  };
  bgOpacityInput.onchange = () => patchConfig({ bgOpacity: Number(bgOpacityInput.value) }, 0);

  colorPick.oninput = () => patchConfig({ color: colorPick.value }, 50);
  colorPick.onchange = () => patchConfig({ color: colorPick.value }, 0);
  for (const s of swatches) {
    s.onclick = () => patchConfig({ color: s.dataset.color || '#ffffff' }, 0);
  }

  coverToggle.onchange = () => patchConfig({ cover: coverToggle.checked }, 0);
  progToggle.onchange = () => patchConfig({ showProgress: progToggle.checked }, 0);

  byId('lock').onclick = () => void invoke('now_widget_lock');
  byId('close').onclick = () => void invoke('now_widget_close');

  if (typeof ResizeObserver !== 'undefined' && cardEl) {
    new ResizeObserver(() => requestAnimationFrame(fitWindowHeight)).observe(cardEl);
  }

  void invoke('now_widget_ready').then(payload => {
    if (payload) window.__ytmNowWidgetSetState(payload);
  }).catch(() => {});
})();
