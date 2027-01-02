import { describe, expect, it } from "vitest";
import { decoderAfterAngle, decoderOptions } from "./decoders";

const values = (angle: boolean, current: string | null = null) => decoderOptions(angle, current).map((o) => o.value);

describe("decoderOptions", () => {
  it("offers direct d3d11va only with ANGLE", () => {
    expect(values(false)).not.toContain("d3d11va");
    expect(values(true)).toContain("d3d11va");
    for (const angle of [false, true]) expect(values(angle)).toEqual(expect.arrayContaining([null, "nvdec", "d3d11va-copy", "vulkan-copy", "no"]));
  });

  it("keeps a value set by hand", () => {
    expect(values(false, "vaapi-copy").slice(-1)).toEqual(["vaapi-copy"]);
    expect(values(false, "nvdec").filter((v) => v === "nvdec")).toHaveLength(1);
  });
});

describe("decoderAfterAngle", () => {
  it("drops d3d11va when ANGLE goes off", () => {
    expect(decoderAfterAngle(false, "d3d11va")).toBeNull();
    expect(decoderAfterAngle(true, "d3d11va")).toBe("d3d11va");
    expect(decoderAfterAngle(false, "nvdec")).toBe("nvdec");
  });
});
