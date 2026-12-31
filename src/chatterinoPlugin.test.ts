import { LuaFactory, type LuaEngine } from "wasmoon";
import { beforeAll, expect, it } from "vitest";
import plugin from "../chatterino-plugin/init.lua?raw";

// chatterino-plugin/init.lua in Lua 5.4, as Chatterino runs it, with what it
// uses of Chatterino's API stubbed.

/** JSON as a Lua table constructor, so the plugin gets tables like
 * chatterino.json's. */
function toLua(value: unknown): string {
  if (value === null) return "nil";
  if (typeof value === "string") return `"${[...new TextEncoder().encode(value)].map((b) => `\\${b}`).join("")}"`;
  if (typeof value !== "object") return String(value);
  if (Array.isArray(value)) return `{${value.map(toLua).join(",")}}`;
  return `{${Object.entries(value).map(([k, v]) => `[${toLua(k)}]=${toLua(v)}`).join(",")}}`;
}

let lua: LuaEngine;

beforeAll(async () => {
  lua = await new LuaFactory().createEngine();
  lua.global.set("to_lua", (text: string) => toLua(JSON.parse(text)));
  await lua.doString(`
    package.preload["chatterino.json"] = function()
      return { parse = function(text) return load("return " .. to_lua(text))() end }
    end
    local enum = setmetatable({}, { __index = function(_, k) return k end })
    c2 = {
      FontStyle = enum, MessageElementFlag = enum, MessageFlag = enum, HTTPMethod = enum,
      Message = { new = function(init) return init end },
      Image = { from_url = function(url) return { url = url } end },
      Channel = { by_name = function() return nil end },
      later = function() end,
    }
  `);
  await lua.doString(plugin);
});

const call = async (fn: string, arg: unknown) => {
  lua.global.set("arg_json", JSON.stringify(arg));
  return lua.doString(`return ${fn}(require("chatterino.json").parse(arg_json))`);
};

it("finds a stream's live chat in its watch page", async () => {
  const page = (chat: string) =>
    `{"INNERTUBE_API_KEY":"AIzaKey","INNERTUBE_CONTEXT_CLIENT_VERSION":"2.20261222.00.00"}` +
    `"conversationBar":{${chat}"trackingParams":"x"}`;
  lua.global.set("html", page(`"liveChatRenderer":{"continuations":[{"reloadContinuationData":{"continuation":"0ofMyAOE%3D"}}]},`));
  expect(await lua.doString("return Parse_Page(html)")).toEqual({ key: "AIzaKey", version: "2.20261222.00.00", continuation: "0ofMyAOE%3D" });
  // An offline channel's /live page has no chat.
  lua.global.set("html", page(""));
  expect(await lua.doString("return Parse_Page(html)")).toBeNull();
});

it("turns chat items into messages", async () => {
  const message = await call("To_Message", {
    liveChatTextMessageRenderer: {
      id: "Ch1",
      timestampUsec: "1798678977100204",
      authorName: { simpleText: "@viewer" },
      message: {
        runs: [
          { text: "hi " },
          { emoji: { emojiId: "🤧", shortcuts: [":sneezing_face:"], image: { thumbnails: [{ url: "https://fonts.gstatic.com/x.png" }] } } },
          { emoji: { emojiId: "UCx/abc", shortcuts: [":wave:"], isCustomEmoji: true, image: { thumbnails: [{ url: "https://yt3.ggpht.com/e", width: 24, height: 24 }] } } },
        ],
      },
    },
  });
  expect(message.id).toBe("hydra-youtube-Ch1");
  expect(message.display_name).toBe("@viewer");
  expect(message.message_text).toBe("hi :sneezing_face::wave:");
  const elements = Object.values(message.elements) as Record<string, unknown>[];
  expect(elements[0]).toEqual({ type: "timestamp", time: 1798678977100 });
  expect(elements.slice(1).map((e) => e.text ?? (e.image as { url: string }).url)).toEqual(["@viewer:", "hi ", "🤧", "https://yt3.ggpht.com/e"]);

  const superChat = await call("To_Message", {
    liveChatPaidMessageRenderer: { id: "Ch2", authorName: { simpleText: "@fan" }, purchaseAmountText: { simpleText: "$5.00" } },
  });
  expect(superChat.flags).toBe("Highlighted");
  expect(Object.values(superChat.elements).map((e) => (e as { text?: string }).text)).toContain("$5.00");

  expect(await call("To_Message", { liveChatViewerEngagementMessageRenderer: { id: "Ch3" } })).toBeNull();
});

it("takes only Hydra's kind of request", async () => {
  const watch = (w: unknown) => {
    lua.global.set("text", JSON.stringify(w));
    return lua.doString("return Parse_Watch(text)");
  };
  const page = "https://www.youtube.com/@holoen_raorapanthera/live";
  expect(await watch({ split: "hydra_youtube_chat", page, name: "@holoen_raorapanthera" })).toEqual({ split: "hydra_youtube_chat", page, name: "@holoen_raorapanthera" });
  expect(await watch({})).toBeNull();
  expect(await watch({ split: "Hydra chat", page })).toBeNull();
  expect(await watch({ split: "hydra_youtube_chat", page: "https://example.com/live" })).toBeNull();
  lua.global.set("text", "not json");
  expect(await lua.doString("return Parse_Watch(text)")).toBeNull();
});
