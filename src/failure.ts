/** Why a stream won't play, from the host (src-tauri/src/failure.rs).
 * offline: the channel isn't live. fatal: trying again won't help. retry: it
 * might; message is empty when the reason isn't known. */
export interface Failure {
  kind: "offline" | "fatal" | "retry";
  message: string;
}

export function parseFailure(error: unknown): Failure {
  const text = error instanceof Error ? error.message : String(error);
  const [, kind, message] = text.match(/^(offline|fatal|retry): (.*)$/s) ?? [];
  return kind ? { kind: kind as Failure["kind"], message } : { kind: "retry", message: "" };
}
