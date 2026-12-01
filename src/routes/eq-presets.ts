export type EqPreset = {
  id: string;
  label: string;
  preamp: number;
  gains: number[];
};

export const flatGains = () => Array<number>(10).fill(0);

// 10-band frequencies: 31.25, 62.5, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz
export const eqPresets: EqPreset[] = [
  { id: 'flat', label: '平直', preamp: 0, gains: flatGains() },
  { id: 'acg', label: 'ACG 二次元', preamp: -3, gains: [3, 2, 0.5, -1, 1, 2, 3, 4, 3, 2] },
  { id: 'female_vocal', label: '日系女声', preamp: -3, gains: [-1, -1, 0, 1, 3, 4.5, 4, 2.5, 1.5, 1] },
  { id: 'live', label: 'Live 现场', preamp: -3, gains: [3.5, 2.5, 1, -1, 0, 1.5, 2, 3.5, 4, 3] },
  { id: 'hifi', label: '纯净 Hi-Fi', preamp: -2, gains: [1.5, 1, 0, 0, 0.5, 1, 1.5, 2, 2.5, 2] },
  { id: 'warm_night', label: '深夜护耳', preamp: -2, gains: [2, 2, 1.5, 1, 0.5, 0, -1, -2, -3, -4] },
  { id: 'bass', label: '低音增强', preamp: -4, gains: [6, 5, 4, 2, 0, 0, 0, 0, 0, 0] },
  { id: 'deepbass', label: '重低音', preamp: -5, gains: [7, 6, 3, 1, 0, 0, 0, 0, 0, 0] },
  { id: 'vocal', label: '凸显人声', preamp: -3, gains: [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1] },
  { id: 'treble', label: '清晰高音', preamp: -4, gains: [-1, 0, 0, 0, 0, 1, 2, 4, 5, 6] },
  { id: 'pop', label: '流行', preamp: -3, gains: [-1, 1, 3, 4, 3, 1, -1, 1, 3, 4] },
  { id: 'rock', label: '摇滚', preamp: -4, gains: [5, 4, 2, -1, -2, 0, 2, 4, 5, 5] },
  { id: 'electronic', label: '电子', preamp: -4, gains: [5, 4, 1, 0, -1, 1, 0, 2, 4, 5] },
  { id: 'jazz', label: '爵士', preamp: -3, gains: [3, 2, 1, 1.5, -1, -1, 0, 1.5, 2.5, 3] },
  { id: 'rnb', label: 'R&B 说唱', preamp: -4, gains: [5, 4.5, 3, 1, -1, 0, 1.5, 2, 2.5, 2] },
  { id: 'club', label: '夜店动感', preamp: -4, gains: [4.5, 4, 2, 0.5, 0, 1, 2, 2.5, 3, 3.5] },
  { id: 'classical', label: '古典', preamp: -3, gains: [4, 3, 2, 1, -1, -1, 0, 2, 3, 4] },
  { id: 'acoustic', label: '原声', preamp: -3, gains: [3, 2, 1, 1, 2, 2, 2, 3, 3, 2] },
];
