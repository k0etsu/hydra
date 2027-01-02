/** A decoder to pick in Settings: an mpv hwdec value (data.rs), or null
 * for Hydra's choice (gpu_video.rs). */
export interface DecoderOption {
  value: string | null;
  label: string;
}

/** What the GPU renderer can use, with ANGLE on or off: direct d3d11va
 * needs ANGLE. A value set by hand in settings.json stays listed. */
export function decoderOptions(angle: boolean, current: string | null): DecoderOption[] {
  const options: DecoderOption[] = [
    { value: null, label: "Automatic" },
    { value: "nvdec", label: "nvdec (NVIDIA)" },
    ...(angle ? [{ value: "d3d11va", label: "d3d11va" }] : []),
    { value: "d3d11va-copy", label: "d3d11va-copy" },
    { value: "dxva2-copy", label: "dxva2-copy" },
    { value: "vulkan-copy", label: "vulkan-copy" },
    { value: "no", label: "Software (CPU)" },
  ];
  if (current !== null && !options.some((o) => o.value === current)) options.push({ value: current, label: current });
  return options;
}

/** The decoder to keep when ANGLE is switched: one the other side doesn't
 * offer goes back to Automatic. */
export function decoderAfterAngle(angle: boolean, current: string | null): string | null {
  return !angle && current === "d3d11va" ? null : current;
}
