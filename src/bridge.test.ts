import { describe, expect, it, vi } from "vitest";

describe("onWindowChange", () => {
  it("stops calling a listener once it's stopped", async () => {
    let send: (payload: unknown) => void = () => {};
    const registerChannel = vi.fn((_id: number, cb: (payload: unknown) => void) => (send = cb));
    vi.stubGlobal("window", { __hostBridge: { registerChannel } });
    const { onWindowChange } = await import("./bridge");
    const kept = vi.fn();
    const stopped = vi.fn();
    onWindowChange(kept);
    const stop = onWindowChange(stopped);
    stop();
    send({ x: 1 });
    expect(kept).toHaveBeenCalledWith({ x: 1 });
    expect(stopped).not.toHaveBeenCalled();
    // A listener added after the others were stopped still hears changes.
    const later = vi.fn();
    onWindowChange(later);
    send({ x: 2 });
    expect(later).toHaveBeenCalledWith({ x: 2 });
    expect(registerChannel).toHaveBeenCalledTimes(1);
    vi.unstubAllGlobals();
  });
});
