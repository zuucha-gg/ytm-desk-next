export type ContextMenuItem = {
  id: string;
  title: string;
  detail: string;
  cover: string;
  coverAlternatives?: string[];
  kind?: string;
};

export type ContextQueueMeta = {
  queueIndex: number;
  total: number;
  isCurrent: boolean;
};

export type ContextMenuRequest = {
  x: number;
  y: number;
  item: ContextMenuItem;
  isCollection: boolean;
  collectionTracks?: ContextMenuItem[];
  queue?: ContextQueueMeta;
  onOpen?: () => void;
};

type Listener = (req: ContextMenuRequest | null) => void;
let listener: Listener | null = null;

export function registerContextMenuListener(fn: Listener): () => void {
  listener = fn;
  return () => {
    if (listener === fn) listener = null;
  };
}

export function closeContextMenu() {
  listener?.(null);
}

export function showTrackContextMenu(
  coords: { x: number; y: number },
  item: ContextMenuItem,
  queue?: ContextQueueMeta,
) {
  if (!item?.id) return;
  listener?.({
    x: coords.x,
    y: coords.y,
    item,
    isCollection: false,
    queue,
  });
}

export function showCollectionContextMenu(
  coords: { x: number; y: number },
  item: ContextMenuItem,
  opts?: { tracks?: ContextMenuItem[]; onOpen?: () => void },
) {
  if (!item?.id) return;
  listener?.({
    x: coords.x,
    y: coords.y,
    item,
    isCollection: true,
    collectionTracks: opts?.tracks,
    onOpen: opts?.onOpen,
  });
}

export function contextTrigger(
  node: HTMLElement,
  getHandler: (() => ((coords: { x: number; y: number }) => void) | null | undefined) | undefined,
) {
  let current = getHandler;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let startX = 0;
  let startY = 0;
  let suppressNextClick = false;

  function clearTimer() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function onContextMenu(e: MouseEvent) {
    const fn = current?.();
    if (!fn) return;
    e.preventDefault();
    e.stopPropagation();
    fn({ x: e.clientX, y: e.clientY });
  }

  function onPointerDown(e: PointerEvent) {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    if (e.pointerType === 'mouse') return; // Mouse uses native contextmenu right-click
    const fn = current?.();
    if (!fn) return;
    clearTimer();
    startX = e.clientX;
    startY = e.clientY;
    const coords = { x: e.clientX, y: e.clientY };
    timer = setTimeout(() => {
      timer = null;
      suppressNextClick = true;
      fn(coords);
    }, 480);
  }

  function onPointerMove(e: PointerEvent) {
    if (timer === null) return;
    if (Math.hypot(e.clientX - startX, e.clientY - startY) > 10) clearTimer();
  }

  function onPointerCancel() {
    clearTimer();
  }

  function onClickCapture(e: MouseEvent) {
    if (suppressNextClick) {
      suppressNextClick = false;
      e.preventDefault();
      e.stopPropagation();
    }
  }

  node.addEventListener('contextmenu', onContextMenu);
  node.addEventListener('pointerdown', onPointerDown);
  node.addEventListener('pointermove', onPointerMove);
  node.addEventListener('pointerup', onPointerCancel);
  node.addEventListener('pointercancel', onPointerCancel);
  node.addEventListener('click', onClickCapture, true);

  return {
    update(next: (() => ((coords: { x: number; y: number }) => void) | null | undefined) | undefined) {
      current = next;
    },
    destroy() {
      clearTimer();
      node.removeEventListener('contextmenu', onContextMenu);
      node.removeEventListener('pointerdown', onPointerDown);
      node.removeEventListener('pointermove', onPointerMove);
      node.removeEventListener('pointerup', onPointerCancel);
      node.removeEventListener('pointercancel', onPointerCancel);
      node.removeEventListener('click', onClickCapture, true);
    },
  };
}
