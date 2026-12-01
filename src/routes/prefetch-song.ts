import { invoke } from '@tauri-apps/api/core';

export function prefetchSong(node: HTMLButtonElement, songId: string | null) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  function cancel() {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  }
  function schedule() {
    cancel();
    if (!songId || node.disabled) return;
    const id = songId;
    timer = setTimeout(() => {
      if (!node.disabled && document.visibilityState === 'visible') {
        void invoke('prefetch_online_song', { id }).catch(() => {});
      }
    }, 320);
  }
  node.addEventListener('pointerenter', schedule);
  node.addEventListener('focus', schedule);
  node.addEventListener('pointerleave', cancel);
  node.addEventListener('blur', cancel);
  return {
    update(id: string | null) { cancel(); songId = id; },
    destroy() {
      cancel();
      node.removeEventListener('pointerenter', schedule);
      node.removeEventListener('focus', schedule);
      node.removeEventListener('pointerleave', cancel);
      node.removeEventListener('blur', cancel);
    },
  };
}
