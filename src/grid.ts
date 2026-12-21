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
