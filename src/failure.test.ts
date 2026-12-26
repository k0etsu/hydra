import { expect, it } from "vitest";
import { parseFailure } from "./failure";

it("reads the host's failures", () => {
  expect(parseFailure(new Error("offline: x is offline"))).toEqual({ kind: "offline", message: "x is offline" });
  expect(parseFailure("scheduled: Starts in 19 minutes")).toEqual({ kind: "scheduled", message: "Starts in 19 minutes" });
  expect(parseFailure("wait: Too many requests")).toEqual({ kind: "wait", message: "Too many requests" });
  expect(parseFailure("fatal: Age-restricted: sign in")).toEqual({ kind: "fatal", message: "Age-restricted: sign in" });
  expect(parseFailure("retry: ")).toEqual({ kind: "retry", message: "" });
  expect(parseFailure(new Error("no such tile: a"))).toEqual({ kind: "retry", message: "" });
});
