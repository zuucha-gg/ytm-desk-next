import { hexColor } from './appearance';
import { invoke, isTauri } from '@tauri-apps/api/core';

/**
 * Extracts a dominant representative color from an image URL or image element.
 * Tries client-side HTML5 Canvas first (fast, works offline/cached, handles any image host),
 * then falls back to Tauri Rust native extraction (`artwork_accent`) if canvas fails.
 */
export async function extractArtworkColor(url: string, light: boolean): Promise<string | null> {
  if (!url || typeof url !== 'string') return null;

  // 1. Try in-browser Canvas extraction
  const canvasColor = await extractViaCanvas(url, light);
  if (canvasColor && hexColor(canvasColor)) {
    return canvasColor;
  }

  // 2. Try Tauri Rust backend command if available
  if (isTauri()) {
    try {
      const result = await invoke<string | null>('artwork_accent', { cover: url, light });
      if (result && hexColor(result)) {
        return result;
      }
    } catch {
      // Backend failed or timed out
    }
  }

  return null;
}

function extractViaCanvas(url: string, light: boolean): Promise<string | null> {
  return new Promise((resolve) => {
    try {
      const img = new Image();
      img.crossOrigin = 'anonymous';

      const timer = setTimeout(() => {
        img.onload = null;
        img.onerror = null;
        resolve(null);
      }, 4000);

      img.onload = () => {
        clearTimeout(timer);
        try {
          const canvas = document.createElement('canvas');
          const size = 40;
          canvas.width = size;
          canvas.height = size;
          const ctx = canvas.getContext('2d', { willReadFrequently: true });
          if (!ctx) return resolve(null);

          ctx.drawImage(img, 0, 0, size, size);
          const imgData = ctx.getImageData(0, 0, size, size);
          const data = imgData.data;

          const buckets: [number, number, number, number][] = Array.from({ length: 64 }, () => [0, 0, 0, 0]);
          let avgColor: [number, number, number, number] = [0, 0, 0, 0];

          for (let i = 0; i < data.length; i += 4) {
            const r = data[i];
            const g = data[i + 1];
            const b = data[i + 2];
            const a = data[i + 3];

            if (a < 160) continue;

            avgColor[0] += 1;
            avgColor[1] += r;
            avgColor[2] += g;
            avgColor[3] += b;

            const max = Math.max(r, g, b);
            const min = Math.min(r, g, b);
            if (max < 48 || min > 217 || max - min < 23) continue;

            const bucketIndex = Math.floor(r / 64) * 16 + Math.floor(g / 64) * 4 + Math.floor(b / 64);
            const group = buckets[bucketIndex];
            group[0] += 1;
            group[1] += r;
            group[2] += g;
            group[3] += b;
          }

          let best = buckets[0];
          for (let b = 1; b < buckets.length; b++) {
            if (buckets[b][0] > best[0]) {
              best = buckets[b];
            }
          }

          if (best[0] === 0) {
            if (avgColor[0] > 0) {
              best = avgColor;
            } else {
              return resolve(null);
            }
          }

          const n = best[0];
          const rawR = Math.round(best[1] / n);
          const rawG = Math.round(best[2] / n);
          const rawB = Math.round(best[3] / n);

          const r = light ? Math.round(rawR * 0.66) : Math.round(rawR * 0.64 + 255 * 0.36);
          const g = light ? Math.round(rawG * 0.66) : Math.round(rawG * 0.64 + 255 * 0.36);
          const b = light ? Math.round(rawB * 0.66) : Math.round(rawB * 0.64 + 255 * 0.36);

          const hex = (v: number) => Math.max(0, Math.min(255, v)).toString(16).padStart(2, '0');
          resolve(`#${hex(r)}${hex(g)}${hex(b)}`);
        } catch {
          resolve(null);
        }
      };

      img.onerror = () => {
        clearTimeout(timer);
        resolve(null);
      };

      img.src = url;
    } catch {
      resolve(null);
    }
  });
}
