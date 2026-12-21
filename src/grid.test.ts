import { expect, it } from "vitest";
import { gridColumns, neighbor } from "./grid";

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
