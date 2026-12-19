// SPDX-License-Identifier: AGPL-3.0-only
// How wide the left pane of a SplitPane is, and what a drag or an arrow key does to it. Kept in a
// `.ts` module so the clamping can be tested; the component keeps only the pointer plumbing.
// Ported from Yagra's `pages/nodesPaneWidth.ts` (Yagra ADR-074).

/** Smallest usable tree pane: a level label, a name cut short, a code and a count. */
export const LEFT_MIN_PX = 200;

/** Space the detail pane always keeps: its facts and its add-a-row forms stay readable. */
export const RIGHT_MIN_PX = 360;

/** The handle's own grid column, in px. A second copy of the number in `SplitPane.css`. */
export const HANDLE_PX = 14;

/** Keyboard resize step, so the handle works without a pointer. */
export const STEP_PX = 24;

/** Width for someone who has never moved the handle. */
export const DEFAULT_LEFT_PX = 300;

/**
 * Hold a width inside the usable range for a split `containerPx` wide. The floor is the outer
 * bound on purpose: on a container too narrow for both floors, a squeezed detail pane is
 * recoverable, a tree too narrow to pick from is not.
 */
export function clampLeftWidth(px: number, containerPx: number): number {
  // Before the split is measured (0), invent no ceiling.
  const ceiling = containerPx > 0 ? containerPx - HANDLE_PX - RIGHT_MIN_PX : Number.POSITIVE_INFINITY;
  return Math.max(LEFT_MIN_PX, Math.min(ceiling, Math.round(px)));
}

/** The largest width this container allows, for `aria-valuemax`. */
export function maxLeftWidth(containerPx: number): number {
  return clampLeftWidth(Number.POSITIVE_INFINITY, containerPx);
}

/** The stored preference (`null` = never moved) resolved for this container. */
export function resolveLeftWidth(stored: number | null, containerPx: number): number {
  return clampLeftWidth(stored ?? DEFAULT_LEFT_PX, containerPx);
}

/** The width a drag produces, from the gesture's origin so a dropped move event cannot drift. */
export function widthFromDrag(startWidth: number, startX: number, x: number, containerPx: number): number {
  return clampLeftWidth(startWidth + (x - startX), containerPx);
}

/** One keyboard step, or `null` for a key the handle does not claim. ArrowRight grows. */
export function widthFromKey(current: number, key: string, containerPx: number): number | null {
  const dir = key === 'ArrowRight' ? 1 : key === 'ArrowLeft' ? -1 : 0;
  if (dir === 0) return null;
  return clampLeftWidth(current + dir * STEP_PX, containerPx);
}

/** The width this browser remembers under `key`, or `null`. Anything unreadable counts as none. */
export function readStoredWidth(storage: Pick<Storage, 'getItem'> | undefined, key: string): number | null {
  try {
    const raw = storage?.getItem(key);
    const n = raw == null ? NaN : Number(raw);
    return Number.isFinite(n) && n > 0 ? n : null;
  } catch {
    return null;
  }
}

/** Remember `px` under `key`; `null` forgets it (back to the default). Storage may be refused. */
export function writeStoredWidth(
  storage: Pick<Storage, 'setItem' | 'removeItem'> | undefined,
  key: string,
  px: number | null,
): void {
  try {
    if (px == null) storage?.removeItem(key);
    else storage?.setItem(key, String(px));
  } catch {
    // Private mode or a full quota: the width simply is not remembered.
  }
}
