export const artistKey = (artist: string) => artist.normalize('NFKC').trim().toLocaleLowerCase('en');
export function trackArtist(detail: string) {
  return detail.split(/[•·]/u).map(part => part.trim())
    .find(part => part && !/^(song|video|album|artist|歌曲|影片|音乐视频|音樂影片|专辑|專輯|艺人|藝人)$/iu.test(part)) ?? '';
}

export function recommendationAllowed(detail: string, blocked: ReadonlySet<string>) {
  return !blocked.has(artistKey(trackArtist(detail)));
}

