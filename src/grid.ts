/** The grid's shape (TileGrid.vue): about square, filled row by row. */
export function gridColumns(count: number): number {
  return Math.max(1, Math.ceil(Math.sqrt(count)));
}

export type Direction = "left" | "right" | "up" | "down";

/** The tile next to tile `index` in the grid, or null at the edge. Left and
 * right go on to the row before or after; down from a column that's empty
 * in the last row goes to that row's last tile. */
export function neighbor(index: number, count: number, direction: Direction): number | null {
  const cols = gridColumns(count);
  const next = { left: index - 1, right: index + 1, up: index - cols, down: index + cols }[direction];
  if (next >= 0 && next < count) return next;
  const lastRow = Math.floor((count - 1) / cols);
  if (direction === "down" && Math.floor(index / cols) < lastRow) return count - 1;
  return null;
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

// Of a tile's width and height.
const MIDDLE = 0.4;

/** The middle of a tile, where a link dropped replaces its stream (App.vue). */
export function middleOf(tile: Box): Box {
  const width = tile.width * MIDDLE;
  const height = tile.height * MIDDLE;
  return { left: tile.left + (tile.width - width) / 2, top: tile.top + (tile.height - height) / 2, width, height };
}

export function inside(box: Box, x: number, y: number): boolean {
  return x >= box.left && x <= box.left + box.width && y >= box.top && y <= box.top + box.height;
}
