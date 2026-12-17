// SPDX-License-Identifier: AGPL-3.0-only
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { BRAND, MARK, MARK_ARC, MARK_NODES, MARK_WEIGHTS, SEAL_TILE } from './brandMark';

const favicon = readFileSync(new URL('../../../public/favicon.svg', import.meta.url), 'utf8');

describe('favicon.svg draws the same seal as brandMark.ts', () => {
  it('uses the tile and its colours', () => {
    const t = SEAL_TILE;
    expect(favicon).toContain(
      `<rect x="${t.x}" y="${t.y}" width="${t.size}" height="${t.size}" rx="${t.rx}" fill="${BRAND}"/>`,
    );
    expect(favicon).toContain(`stroke="${MARK}"`);
    expect(favicon).toContain(`<g fill="${MARK}">`);
  });

  it('draws the arc and every node at the favicon weight', () => {
    const w = MARK_WEIGHTS.favicon;
    expect(favicon).toContain(`d="${MARK_ARC}"`);
    expect(favicon).toContain(`stroke-width="${w.stroke}"`);
    for (const n of MARK_NODES) {
      expect(favicon).toContain(`<circle cx="${n.cx}" cy="${n.cy}" r="${w.node}"/>`);
    }
    expect(favicon.match(/<circle /g)).toHaveLength(MARK_NODES.length);
  });
});

describe('the brand stylesheet agrees with brandMark.ts', () => {
  it('declares the seal colour as --brand-fixed', () => {
    const css = readFileSync(new URL('../../styles/brand.css', import.meta.url), 'utf8');
    expect(css).toContain(`--brand-fixed: ${BRAND};`);
  });
});
