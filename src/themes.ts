type Look = 'plain' | 'gradient' | 'spotlight' | 'artwork' | 'motion' | 'glass' | 'terminal';
type Group = 'featured' | 'desk';
type Theme = {
  id: string;
  name: string;
  colors: readonly [base: string, surface: string, accent: string, glow?: string];
  look?: Look;
  light?: boolean;
  group?: Group;
};

export const themes: readonly Theme[] = [
  { id: 'default', name: '默认', colors: ['#16151a', '#24232b', '#a3efd8'] },
  { id: 'hdr', name: 'HDR', colors: ['#080911', '#242345', '#dce7ff', '#454485'], look: 'spotlight' },
  { id: 'aurora', name: '极光', colors: ['#111a33', '#19544e', '#b3ffe6', '#3855a4'], look: 'gradient' },
  { id: 'sunset', name: '暮色', colors: ['#301c32', '#713b52', '#ffd3ae', '#a75856'], look: 'gradient' },
  { id: 'midnight', name: '午夜蓝', colors: ['#11172b', '#263c72', '#c9dbff'], look: 'gradient' },
  { id: 'better-ytm', name: 'Better-YTM', colors: ['#09090c', '#25232c', '#f7efff'], look: 'artwork' },
  { id: 'apple-music', name: 'Apple Music · 浅色', colors: ['#f5f5f7', '#fdfcfd', '#a91134', '#f4d8e0'], light: true },
  { id: 'apple-music-dark', name: 'Apple Music · 深色', colors: ['#121013', '#211c22', '#ff5276', '#553147'], look: 'artwork' },
  { id: 'spotlight', name: 'Spotlight', colors: ['#101016', '#31283b', '#fff4d7', '#4e4160'], look: 'spotlight' },
  { id: 'minimal', name: 'Minimal', colors: ['#111114', '#212126', '#f2f2f5'] },
  { id: 'dynamic-background', name: 'Dynamic Background', colors: ['#102124', '#24464a', '#cefff2', '#458e85'], look: 'motion' },
  { id: 'lucid', name: 'Lucid', colors: ['#151c2d', '#363455', '#e9e2ff', '#556088'], look: 'glass' },
  { id: 'even-better', name: 'Even Better Lyrics Plus', colors: ['#271827', '#53394b', '#ffe6cb', '#754857'], look: 'motion' },
  { id: 'liquid-glass-light', name: '液态玻璃 · 浅色', colors: ['#dce8f6', '#f3f8ff', '#2456a8', '#d3bcf3'], light: true, look: 'glass' },
  { id: 'liquid-glass-dark', name: '液态玻璃 · 深色', colors: ['#101826', '#192639', '#a2caff', '#505d94'], look: 'glass' },
  { id: 'air-glass', name: '空气玻璃 · 浅色', colors: ['#edf0f4', '#ffffff', '#0c0c0f', '#dfe8f2'], light: true, look: 'glass' },
  { id: 'air-glass-dark', name: '空气玻璃 · 深色', colors: ['#0e1014', '#1a1c22', '#f5f6f8', '#1d2633'], look: 'glass' },
  { id: 'warm-ivory', name: '象牙陶土 · 浅色', colors: ['#f6f4ee', '#ffffff', '#141413', '#c25937'], light: true },
  { id: 'warm-ivory-dark', name: '象牙陶土 · 深色', colors: ['#191816', '#24221f', '#f5f2eb', '#e28566'] },
  { id: 'neon', name: 'Neon Arcade', colors: ['#130c23', '#372157', '#ff9cec', '#22556d'], look: 'gradient', group: 'desk' },
  { id: 'jade', name: 'Jade Garden', colors: ['#101e19', '#263e30', '#d4e7ab', '#497054'], look: 'gradient', group: 'desk' },
  { id: 'amber', name: 'Amber Vinyl', colors: ['#211611', '#422a1c', '#ffc285', '#563323'], look: 'gradient', group: 'desk' },
  { id: 'glacier', name: '冰川', colors: ['#0d1a24', '#254151', '#b5edff', '#3a697e'], look: 'gradient', group: 'desk' },
  { id: 'sakura-ink', name: '樱墨', colors: ['#251521', '#51334a', '#ffc7e1', '#71374e'], look: 'gradient', group: 'desk' },
  { id: 'deep-ocean', name: '深海', colors: ['#0a2027', '#16464b', '#9df5dd', '#27645d'], look: 'gradient', group: 'desk' },
  { id: 'studio', name: '黑胶工作室', colors: ['#1b1b1d', '#363438', '#f2e9d7'], look: 'gradient', group: 'desk' },
  { id: 'moonstone', name: '月光石', colors: ['#171729', '#383d5d', '#d2d5ff', '#646e9d'], look: 'gradient', group: 'desk' },
  { id: 'terracotta', name: '赤陶', colors: ['#2c1918', '#573529', '#ffb9a1', '#975039'], look: 'gradient', group: 'desk' },
  { id: 'blackberry', name: '黑莓', colors: ['#1b1229', '#4c2c50', '#f5bee8', '#75446f'], look: 'gradient', group: 'desk' },
  { id: 'mint-glass', name: '薄荷玻璃', colors: ['#102521', '#245249', '#bcf9d8', '#49856e'], look: 'glass', group: 'desk' },
  { id: 'terminal', name: 'Green Terminal', colors: ['#090f0b', '#18251c', '#9ef7a6'], look: 'terminal', group: 'desk' },
  { id: 'pure-black', name: 'Pure Black · 纯黑 OLED', colors: ['#000000', '#0a0a0c', '#a3efd8'], group: 'desk' },
  { id: 'spotify-dark', name: 'Spotify · 深色', colors: ['#080808', '#121212', '#1ed760', '#153523'], look: 'gradient', group: 'desk' },
  { id: 'spotify-light', name: 'Spotify · 浅色', colors: ['#fafafa', '#f0f0f0', '#146c36', '#d0f3db'], light: true, group: 'desk' },
  { id: 'material-you', name: 'Material You · 动态', colors: ['#141218', '#211f26', '#d0bcff', '#4f378b'], look: 'artwork', group: 'desk' },
];

const storageKey = 'desk-theme';
export function initialTheme() {
  try {
    const stored = localStorage.getItem(storageKey);
    return themes.find(theme => theme.id === stored)?.id ?? 'default';
  } catch {
    return 'default';
  }
}

export function applyTheme(id: string) {
  const theme = themes.find(item => item.id === id) ?? themes[0];
  const [base, surface, accent, glow = surface] = theme.colors;
  const root = document.documentElement;
  root.dataset.theme = theme.id;
  root.dataset.look = theme.look ?? 'plain';
  root.dataset.scheme = theme.light ? 'light' : 'dark';
  root.style.setProperty('--theme-base', base);
  root.style.setProperty('--theme-panel', surface);
  root.style.setProperty('--theme-accent', accent);
  root.style.setProperty('--theme-glow', glow);
  return theme;
}

export function storeTheme(id: string) {
  const theme = applyTheme(id);
  try { localStorage.setItem(storageKey, theme.id); } catch { /* Current session still keeps the theme. */ }
  return theme;
}
