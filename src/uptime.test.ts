import { expect, it } from "vitest";
import { formatUptime } from "./uptime";

it("shows uptimes in days past a day", () => {
  expect(formatUptime(42)).toBe("0:42");
  expect(formatUptime(3723)).toBe("1:02:03");
  expect(formatUptime(4256382)).toBe("49d 6:19:42");
  expect(formatUptime(86400 + 65)).toBe("1d 0:01:05");
});
