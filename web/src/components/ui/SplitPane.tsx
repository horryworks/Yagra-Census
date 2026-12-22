// SPDX-License-Identifier: AGPL-3.0-only
// A tree on the left and the selected node on the right, with a handle between them that a person
// drags (or moves with the arrow keys) to share the width. Double-click puts it back. The width is
// remembered per screen in this browser. The arithmetic is in `paneWidth.ts`.

import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { localStore } from '../../lib/browserStorage';
import {
  LEFT_MIN_PX,
  maxLeftWidth,
  readStoredWidth,
  resolveLeftWidth,
  widthFromDrag,
  widthFromKey,
  writeStoredWidth,
} from './paneWidth';
import './SplitPane.css';

const storage = localStore();

export function SplitPane({
  storageKey,
  handleLabel,
  left,
  right,
}: {
  /** Where this screen's width is remembered, e.g. `census.sites.treeWidth`. */
  storageKey: string;
  handleLabel: string;
  left: ReactNode;
  right: ReactNode;
}) {
  const [stored, setStored] = useState(() => readStoredWidth(storage, storageKey));
  // The width while a drag is in flight; the store gets one write on release.
  const [live, setLive] = useState<number | null>(null);
  const [el, setEl] = useState<HTMLDivElement | null>(null);
  const [containerPx, setContainerPx] = useState(0);
  const drag = useRef<{ x: number; w: number } | null>(null);
  const width = resolveLeftWidth(live ?? stored, containerPx);

  useEffect(() => {
    if (!el) return;
    const measure = () => setContainerPx(el.clientWidth);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [el]);

  const remember = useCallback(
    (px: number | null) => {
      setStored(px);
      writeStoredWidth(storage, storageKey, px);
    },
    [storageKey],
  );

  const onDown = (e: React.PointerEvent) => {
    (e.target as Element).setPointerCapture?.(e.pointerId);
    e.preventDefault(); // no text selection across the tree while dragging
    drag.current = { x: e.clientX, w: width };
    setLive(width);
  };

  const onMove = (e: React.PointerEvent) => {
    const d = drag.current;
    if (d) setLive(widthFromDrag(d.w, d.x, e.clientX, containerPx));
  };

  const onUp = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    (e.target as Element).releasePointerCapture?.(e.pointerId);
    drag.current = null;
    setLive(null);
    remember(widthFromDrag(d.w, d.x, e.clientX, containerPx));
  };

  const onKey = (e: React.KeyboardEvent) => {
    const next = widthFromKey(width, e.key, containerPx);
    if (next == null) return;
    e.preventDefault();
    remember(next);
  };

  return (
    <div ref={setEl} className="split" style={{ ['--split-left-w' as string]: `${width}px` }}>
      <div className="split-left">{left}</div>
      {/* A slider, as in Yagra: focusable, announced, arrow-key operable. */}
      <div
        className="split-handle"
        role="slider"
        tabIndex={0}
        aria-label={handleLabel}
        aria-orientation="horizontal"
        aria-valuenow={width}
        aria-valuemin={LEFT_MIN_PX}
        aria-valuemax={maxLeftWidth(containerPx)}
        title={handleLabel}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onKeyDown={onKey}
        onDoubleClick={() => remember(null)}
      >
        <span className="split-grip" aria-hidden="true" />
      </div>
      <div className="split-right">{right}</div>
    </div>
  );
}
