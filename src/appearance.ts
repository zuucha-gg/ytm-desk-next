import { themes } from './themes';

export const fonts = {
  system: '"Segoe UI Variable", "Segoe UI", "Microsoft YaHei UI", sans-serif',
  sans: 'Arial, "Microsoft YaHei UI", "Yu Gothic UI", sans-serif',
  serif: 'Georgia, "Noto Serif CJK SC", "Songti SC", SimSun, serif',
  pingfang: '"PingFang SC", "Noto Sans CJK SC", "Source Han Sans SC", "Microsoft YaHei UI", sans-serif',
  songti: '"Songti SC", "STSong", "SimSun", "Yu Mincho", "Noto Serif CJK SC", serif',
  kaiti: '"KaiTi", "STKaiti", "BiauKai", "DFKai-SB", serif',
  rounded: '"YouYuan", "Yuanti SC", "Segoe UI Rounded", "Microsoft YaHei UI", sans-serif',
  mono: '"JetBrains Mono", "Cascadia Mono", Consolas, "Microsoft YaHei UI", monospace',
  magazine: '"Playfair Display", "Times New Roman", Georgia, "Noto Serif CJK SC", serif',
} as const;

export type Appearance = {
  bodyFont:string;headingFont:string;bodyFontName:string;headingFontName:string;
  mode:'theme'|'system'|'light'|'dark';accent:string;hue:number|null;radius:number|null;
  artworkAccent:boolean;wallpaper:boolean;blurPlaylist:boolean;jumpToPlaying:boolean;
  classicPlayer:boolean;coverLyric:boolean;coverLyricRomanized:boolean;
  coverBackground:'theme'|'on'|'off';expandOnPlay:boolean;emptyClick:boolean;tabbedPlayer:boolean;
  theaterClock:boolean;clockSide:'left'|'right';clockFormat:'system'|'12'|'24';
  pureBlack:boolean;
  playerBackground:'default'|'gradient'|'blur';
  miniPlayerStyle:'default'|'transparent'|'blur'|'gradient'|'pure-black';
  sliderStyle:'default'|'wavy'|'slim';
  playerButtonsStyle:'default'|'primary'|'tertiary';
  lyricsAnimation:'none'|'fade'|'glow'|'slide'|'karaoke'|'apple';
  ambientGlow:boolean;
  performanceMode:boolean;
};
export const appearanceDefaults: Appearance = {
  bodyFont:'system',headingFont:'system',bodyFontName:'',headingFontName:'',
  mode:'theme',accent:'',hue:null,radius:null,artworkAccent:false,wallpaper:false,
  blurPlaylist:false,jumpToPlaying:true,classicPlayer:false,coverLyric:false,coverLyricRomanized:false,
  coverBackground:'theme',expandOnPlay:false,emptyClick:false,tabbedPlayer:true,
  theaterClock:false,clockSide:'right',clockFormat:'system',
  pureBlack:false,
  playerBackground:'default',
  miniPlayerStyle:'default',
  sliderStyle:'default',
  playerButtonsStyle:'default',
  lyricsAnimation:'glow',
  ambientGlow:true,
  performanceMode:false,
};

export const hexColor = (value:unknown):value is string => typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value);
const fontChoice = (value:unknown):value is string => typeof value==='string' && (/^local-[0-9a-f-]{36}$/i.test(value) || ['system','sans','serif','pingfang','songti','kaiti','rounded','mono','magazine','custom'].includes(value));
const storageKey='next-appearance';

export function readAppearance():Appearance {
  try {
    const value=JSON.parse(localStorage.getItem(storageKey) ?? '{}') ?? {};
    const output={...appearanceDefaults};
    const keys=Object.keys(output) as (keyof Appearance)[];
    for (const key of keys) {
      if (typeof output[key]==='boolean' && typeof value[key]==='boolean') Object.assign(output,{[key]:value[key]});
    }
    for (const key of ['bodyFont','headingFont'] as const) if (fontChoice(value[key])) output[key]=value[key];
    for (const key of ['bodyFontName','headingFontName'] as const) if (typeof value[key]==='string') output[key]=value[key].slice(0,100);
    if (hexColor(value.accent)) output.accent=value.accent;
    if (Number.isFinite(value.hue)) output.hue=Math.max(0,Math.min(360,value.hue));
    if (Number.isFinite(value.radius)) output.radius=Math.max(0,Math.min(30,value.radius));
    if (['theme','system','light','dark'].includes(value.mode)) output.mode=value.mode;
    if (['theme','on','off'].includes(value.coverBackground)) output.coverBackground=value.coverBackground;
    if (['left','right'].includes(value.clockSide)) output.clockSide=value.clockSide;
    if (['system','12','24'].includes(value.clockFormat)) output.clockFormat=value.clockFormat;
    if (['default','gradient','blur'].includes(value.playerBackground)) output.playerBackground=value.playerBackground;
    if (['default','transparent','blur','gradient','pure-black'].includes(value.miniPlayerStyle)) output.miniPlayerStyle=value.miniPlayerStyle;
    if (['default','wavy','slim'].includes(value.sliderStyle)) output.sliderStyle=value.sliderStyle;
    if (['default','primary','tertiary'].includes(value.playerButtonsStyle)) output.playerButtonsStyle=value.playerButtonsStyle;
    if (['none','fade','glow','slide','karaoke','apple'].includes(value.lyricsAnimation)) output.lyricsAnimation=value.lyricsAnimation;
    return output;
  } catch { return {...appearanceDefaults}; }
}
export function storeAppearance(value:Appearance) { localStorage.setItem(storageKey,JSON.stringify(value)); }

export function fontFamily(choice:string, custom:string) {
  if (Object.hasOwn(fonts,choice)) return fonts[choice as keyof typeof fonts];
  const name=choice==='custom' ? custom.replace(/["\\\u0000-\u001f]/g,'').trim() : choice;
  return name ? `"${name}", ${fonts.system}` : fonts.system;
}
type Palette = {base:string;surface:string;accent:string;glow:string;light:boolean;onAccent:string};

function accentInk(color:string, light:boolean) {
  if (!hexColor(color)) return light ? '#fff' : '#12131a';
  const rgb=color.slice(1).match(/../g)!.map(channel=>parseInt(channel,16)/255)
    .map(c=>c<=.04045 ? c/12.92 : ((c+.055)/1.055)**2.4);
  const luminance=.2126*rgb[0]+.7152*rgb[1]+.0722*rgb[2];
  return luminance>.179 ? '#12131a' : '#fff';
}

function wallpaperTokens(css:string, light:boolean) {
  const properties=new Map<string,string>();
  const blocks=Array.from(css.matchAll(/([^{}]+)\{([^{}]+)\}/g));
  for (const [,selector,body] of blocks) {
    if (light && /\.dark|data-scheme\s*=\s*['"]dark/i.test(selector)) continue;
    for (const [,key,value] of body.matchAll(/--([\w-]+)\s*:\s*(#[\da-f]{6})(?![\da-f])/gi)) properties.set(key,value);
  }
  const pick=(...keys:string[])=>keys.map(key=>properties.get(key)).find(Boolean);
  return {base:pick('background','surface'),surface:pick('card','surface-container','surface'),accent:pick('primary','accent'),glow:pick('surface-container-high','secondary')};
}

export function currentPalette(id:string, appearance:Appearance, systemLight:boolean, cover:string, wallpaper:string):Palette {
  const theme=themes.find(item=>item.id===id) ?? themes[0];
  const themeLight=Boolean(theme.light);
  const light=appearance.mode==='theme'?themeLight:appearance.mode==='system'?systemLight:appearance.mode==='light';
  let [base,surface,accent,glow=surface]=theme.colors;
  if (themeLight!==light) {
    base=`color-mix(in oklab, ${base} 20%, ${light?'#ffffff':'#0b0b0e'})`;
    surface=`color-mix(in oklab, ${surface} 19%, ${light?'#f4f4f6':'#181920'})`;
    accent=`color-mix(in oklab, ${accent} 64%, ${light?'#142441':'#ffffff'})`;
    glow=surface;
  }
  if (appearance.hue!==null) {
    const tint=`hsl(${appearance.hue} 57% ${light?78:32}%)`;
    base=`color-mix(in oklab, ${base} 74%, ${tint})`;
    surface=`color-mix(in oklab, ${surface} 76%, ${tint})`;
    glow=`color-mix(in oklab, ${glow} 66%, ${tint})`;
  }
  if (appearance.accent) accent=appearance.accent;
  if (appearance.artworkAccent && hexColor(cover)) {
    accent=cover;
    if (light) {
      base=`color-mix(in oklab, #ffffff 82%, ${cover})`;
      surface=`color-mix(in oklab, #f4f4f6 78%, ${cover})`;
      glow=`color-mix(in oklab, #ffffff 62%, ${cover})`;
    } else {
      base=`color-mix(in oklab, ${base} 74%, ${cover})`;
      surface=`color-mix(in oklab, ${surface} 70%, ${cover})`;
      glow=`color-mix(in oklab, ${glow} 54%, ${cover})`;
    }
  }
  if (appearance.wallpaper && wallpaper) {
    const palette=wallpaperTokens(wallpaper,light);
    base=palette.base??base;surface=palette.surface??surface;accent=palette.accent??accent;glow=palette.glow??glow;
  }
  if (!light && appearance.pureBlack) {
    base='#000000';
    surface='#08080a';
  }
  return {base,surface,accent,glow,light,onAccent:accentInk(accent,light)};
}

export function applyPalette(palette:Palette, radius:number|null) {
  const root=document.documentElement;
  root.dataset.scheme=palette.light?'light':'dark';
  root.style.setProperty('--theme-base',palette.base);
  root.style.setProperty('--theme-panel',palette.surface);
  root.style.setProperty('--theme-accent',palette.accent);
  root.style.setProperty('--theme-glow',palette.glow);
  root.style.setProperty('--custom-on-accent',palette.onAccent);
  root.style.setProperty('--corner',radius===null?'19px':`${radius}px`);
  root.style.setProperty('--card-corner',radius===null?'12px':`${Math.round(radius*.65)}px`);
}

export function applyMobileThemeAttributes(appearance:Appearance) {
  const root=document.documentElement;
  root.dataset.pureBlack=appearance.pureBlack?'on':'off';
  root.dataset.playerBg=appearance.playerBackground;
  root.dataset.miniPlayer=appearance.miniPlayerStyle;
  root.dataset.sliderStyle=appearance.sliderStyle;
  root.dataset.playerButtons=appearance.playerButtonsStyle;
  root.dataset.lyricAnim=appearance.lyricsAnimation;
  root.dataset.ambientGlow=appearance.ambientGlow?'on':'off';
}
