/** Why a stream won't play, from the host (host/src/failure.rs).
 * offline: the channel isn't live. scheduled: a video's live stream or
 * premiere hasn't started; message says when. wait: the site wants fewer
 * requests, so try again in minutes. fatal: trying again won't help. retry:
 * it might; message is empty when the reason isn't known. */
export interface Failure {
  kind: "offline" | "scheduled" | "wait" | "fatal" | "retry";
  message: string;
}

export function parseFailure(error: unknown): Failure {
  const text = error instanceof Error ? error.message : String(error);
  const [, kind, message] = text.match(/^(offline|scheduled|wait|fatal|retry): (.*)$/s) ?? [];
  return kind ? { kind: kind as Failure["kind"], message } : { kind: "retry", message: "" };
}
