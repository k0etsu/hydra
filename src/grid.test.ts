import { expect, it } from "vitest";
import { gridColumns, inside, middleOf, neighbor } from "./grid";

it("lays tiles out about square", () => {
  expect([1, 2, 4, 5, 9, 10].map(gridColumns)).toEqual([1, 2, 2, 3, 3, 4]);
});

it("finds the tile next to another", () => {
  // 0 1 2
  // 3 4
  expect(neighbor(0, 5, "right")).toBe(1);
  expect(neighbor(2, 5, "right")).toBe(3);
  expect(neighbor(3, 5, "left")).toBe(2);
  expect(neighbor(1, 5, "down")).toBe(4);
  expect(neighbor(2, 5, "down")).toBe(4);
  expect(neighbor(4, 5, "up")).toBe(1);
  expect(neighbor(0, 5, "left")).toBeNull();
  expect(neighbor(4, 5, "right")).toBeNull();
  expect(neighbor(3, 5, "down")).toBeNull();
  expect(neighbor(0, 1, "up")).toBeNull();
});

it("finds the middle of a tile", () => {
  const middle = middleOf({ left: 100, top: 50, width: 1000, height: 500 });
  expect(middle).toEqual({ left: 400, top: 200, width: 400, height: 200 });
  expect(inside(middle, 600, 300)).toBe(true);
  expect(inside(middle, 399, 300)).toBe(false);
  expect(inside(middle, 600, 401)).toBe(false);
});
