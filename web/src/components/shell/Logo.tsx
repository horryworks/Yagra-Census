// SPDX-License-Identifier: AGPL-3.0-only
// The Census seal: the indigo tile with the off-white "C" mark. Brand colours are the one
// hardcode exemption (a physical brand surface, the same in both themes), as in Yagra.
import { BRAND, MARK, MARK_ARC, MARK_NODES, MARK_VIEWBOX, MARK_WEIGHTS, SEAL_TILE } from './brandMark';

interface Props {
  size?: number;
}

export function Logo({ size = 28 }: Props) {
  const weight = MARK_WEIGHTS.logo;
  return (
    <svg
      width={size}
      height={size}
      viewBox={MARK_VIEWBOX}
      role="img"
      aria-label="Yagra Census"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
    >
      <rect
        x={SEAL_TILE.x}
        y={SEAL_TILE.y}
        width={SEAL_TILE.size}
        height={SEAL_TILE.size}
        rx={SEAL_TILE.rx}
        fill={BRAND}
      />
      <path d={MARK_ARC} stroke={MARK} strokeWidth={weight.stroke} strokeLinecap="round" />
      <g fill={MARK}>
        {MARK_NODES.map((n) => (
          <circle key={`${n.cx},${n.cy}`} cx={n.cx} cy={n.cy} r={weight.node} />
        ))}
      </g>
    </svg>
  );
}
