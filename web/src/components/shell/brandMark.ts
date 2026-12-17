// SPDX-License-Identifier: AGPL-3.0-only
// Brand mark geometry: three nodes joined by an arc that reads as a "C". It follows Yagra's seal
// (a rounded tile with an off-white mark drawn from nodes and edges, where Yagra's fork reads as
// a "Y"), so the two products sit together as one family. Same tile, same mark colour, same
// stroke and node weights as Yagra's brandMark.ts; only the tile colour and the shape differ.
//
// Single source for the two renderings that must agree:
//   - <Logo> (this directory), the in-app seal.
//   - web/public/favicon.svg, a static file that cannot import this one; brandMark.test.ts
//     pins it here.

export const BRAND = '#2b4f86'; // indigo seal tile (Yagra's is vermilion #e95d08)
export const MARK = '#faf7f3'; // off-white mark, shared with Yagra

/** Every coordinate below is in this viewBox. */
export const MARK_VIEWBOX = '0 0 64 64';

/** The rounded seal tile the mark sits on (identical to Yagra's). */
export const SEAL_TILE = { x: 1, y: 1, size: 62, rx: 13 } as const;

/** The three nodes: the two open ends of the "C" and its back. */
export const MARK_NODES = [
  { cx: 42.6, cy: 21.4 },
  { cx: 17, cy: 32 },
  { cx: 42.6, cy: 42.6 },
] as const;

/** The arc through them: radius 15 around the tile's centre, open to the right. */
export const MARK_ARC = 'M42.6 21.4 A15 15 0 1 0 42.6 42.6';

/** Two weights, as in Yagra: the favicon is drawn bolder so it survives 16px. */
export const MARK_WEIGHTS = {
  logo: { stroke: 4.5, node: 5 },
  favicon: { stroke: 5, node: 5.5 },
} as const;
