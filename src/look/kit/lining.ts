// The inside of envelopes. Every account has its own pattern, as the ones that come from a bank, from the town hall and
// from an aunt have. It says to whom something came, and it stands for what one doesn't see: what is shut shows its
// lining. The same patterns are in the shader of the window (liquid.ts) and here as tiles for the stylesheet.
const tile = (w: number, h: number, d: string, width = 1) => `url("data:image/svg+xml,${encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' width='${w}' height='${h}' fill='none' stroke='#000' stroke-width='${width}'>${d}</svg>`)}")`;
export const LININGS = ['look.lining.flaps', 'look.lining.lattice', 'look.lining.scales', 'look.lining.crosses', 'look.lining.weave'] as const;
export const TILES = [
  tile(22, 7, "<path d='M-1 11.300 11 2l12 9.300M-1 4.300 11-5l12 9.300M-1 18.300 11 9l12 9.300'/>"),
  tile(13, 13, "<path d='M0 6.500 6.500 0 13 6.500 6.500 13Z'/><circle cx='6.500' cy='6.500' r='.8' fill='#000' stroke='none'/><circle cx='0' cy='0' r='.8' fill='#000' stroke='none'/><circle cx='13' cy='0' r='.8' fill='#000' stroke='none'/><circle cx='0' cy='13' r='.8' fill='#000' stroke='none'/><circle cx='13' cy='13' r='.8' fill='#000' stroke='none'/>"),
  tile(18, 18, "<path d='M0 9a9 9 0 0 1 18 0M4 9a5 5 0 0 1 10 0M-9 18a9 9 0 0 1 18 0M9 18a9 9 0 0 1 18 0M-5 18a5 5 0 0 1 10 0M13 18a5 5 0 0 1 10 0'/>"),
  tile(18, 18, "<path d='M4.500 1.800v5.400M1.800 4.500h5.400M13.500 10.800v5.400M10.800 13.500h5.400'/>"),
  tile(28, 28, "<path d='M2 3.500h10M2 7h10M2 10.500h10M16 17.500h10M16 21h10M16 24.500h10M17.500 2v10M21 2v10M24.500 2v10M3.500 16v10M7 16v10M10.500 16v10'/>"),
];
export function lay() {
  TILES.forEach((t, i) => document.documentElement.style.setProperty(`--lining-${i}`, t));
}
