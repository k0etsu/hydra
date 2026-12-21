import type { TileState } from "./types";

// A quality is a cap on the picture's height in lines; 0 is no cap. The host
// picks the same way when it loads a stream (src-tauri/src/quality.rs).

/** The best height within the cap, or the smallest there is. */
export function pickHeight(heights: number[], cap: number): number | undefined {
  const within = heights.filter((h) => cap === 0 || h <= cap);
  return within.length ? Math.max(...within) : heights.length ? Math.min(...heights) : undefined;
}

export interface QualityChoice {
  label: string;
  /** null: follow the default from Settings. */
  value: number | null;
  chosen: boolean;
}

/** What a tile's Quality menu offers. */
export function qualityChoices(tile: Pick<TileState, "quality" | "qualities">, defaultCap: number): QualityChoice[] {
  const heights = tile.qualities ?? [];
  const playing = pickHeight(heights, tile.quality ?? defaultCap);
  const own = tile.quality;
  return [
    { label: `Default (${pickHeight(heights, defaultCap)}p)`, value: null, chosen: own === null },
    { label: `Best (${pickHeight(heights, 0)}p)`, value: 0, chosen: own === 0 },
    ...heights.map((h) => ({ label: `${h}p`, value: h, chosen: own !== null && own !== 0 && h === playing })),
  ];
}
