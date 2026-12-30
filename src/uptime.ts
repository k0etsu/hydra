import { ref } from "vue";
import { formatTime } from "./types";

/** The time, a second at a time: what live streams' uptimes count from. */
export const now = ref(Date.now());
setInterval(() => (now.value = Date.now()), 1000);

/** How long a stream has been live: 1:02:03, or 49d 6:19:42 past a day. */
export function formatUptime(seconds: number): string {
  const days = Math.floor(seconds / 86400);
  if (!days) return formatTime(seconds);
  const s = Math.floor(seconds % 86400);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${days}d ${Math.floor(s / 3600)}:${two(Math.floor((s % 3600) / 60))}:${two(s % 60)}`;
}

// The id Twitch's own site asks its API with; streamlink uses it too.
const TWITCH_CLIENT_ID = "kimne78kx3ncx6brgo4mv6wki5h1ko";

/** Asks Twitch's own API. */
async function twitchQuery(query: string, variables: Record<string, string>) {
  const response = await fetch("https://gql.twitch.tv/gql", {
    method: "POST",
    headers: { "Client-ID": TWITCH_CLIENT_ID },
    body: JSON.stringify({ query, variables }),
  });
  return (await response.json())?.data;
}

/** A Twitch channel's fields. */
async function twitchUser(login: string, fields: string) {
  return (await twitchQuery(`query($login: String!) { user(login: $login) { ${fields} } }`, { login }))?.user;
}

/** A Twitch VOD's thumbnail. */
export async function twitchVideoThumbnail(id: string): Promise<string | undefined> {
  const data = await twitchQuery(`query($id: ID!) { video(id: $id) { previewThumbnailURL(width: 1280, height: 720) } }`, { id });
  return data?.video?.previewThumbnailURL || undefined;
}

/** When a Twitch channel's stream began (ms since 1970), if it's live. The
 * relay doesn't say, so this asks Twitch. */
export async function twitchStartedAt(login: string): Promise<number | undefined> {
  const at = Date.parse((await twitchUser(login, "stream { createdAt }"))?.stream?.createdAt);
  return Number.isNaN(at) ? undefined : at;
}

/** An offline Twitch channel's name, the picture it shows while offline (if
 * it has one), its profile picture and its last stream's title. */
export async function twitchOffline(
  login: string
): Promise<{ name?: string; image?: string; avatar?: string; lastTitle?: string }> {
  const user = await twitchUser(login, "displayName offlineImageURL profileImageURL(width: 300) lastBroadcast { title }");
  return {
    name: user?.displayName || undefined,
    image: user?.offlineImageURL || undefined,
    avatar: user?.profileImageURL || undefined,
    lastTitle: user?.lastBroadcast?.title || undefined,
  };
}
