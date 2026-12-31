-- Shows a YouTube stream's live chat in a split, for Hydra's chat panel
-- (host/src/chatterino.rs). Hydra writes what to show to data/watch.json:
-- {"split": <the panel's channel>, "page": <a YouTube /live page>,
-- "name": <the channel's @handle>}, or {} to stop.
--
-- How it reads the chat (the page's InnerTube key and the chat's
-- continuation, then get_live_chat) follows the yt-chat plugin
-- (github.com/Remahy/Chatterino-Plugins, MIT) and YTLiveChat
-- (github.com/Agash/YTLiveChat).

local json = require("chatterino.json")

local WATCH_FILE = "watch.json"
local CHECK_MS = 500
local OFFLINE_RETRY_MS = 30000
-- As often as the yt-chat plugin: YouTube's own wait (timeoutMs, often
-- 10 s) makes the chat come in bursts.
local POLL_MS = 600

-- What's being shown: a table per request, so that callbacks of an earlier
-- one can tell they're stale.
local watching = nil
local last_text = nil

local function dig(value, ...)
  for _, key in ipairs({ ... }) do
    if type(value) ~= "table" then
      return nil
    end
    value = value[key]
  end
  return value
end

local function is_current(w)
  return watching == w
end

local function request(method, url)
  local r = c2.HTTPRequest.create(method, url)
  -- YouTube's lighter page, without the cookie consent one.
  r:set_header("User-Agent", "facebookexternalhit/")
  r:set_header("Accept-Language", "en")
  r:set_timeout(15000)
  return r
end

--- The chat's InnerTube key, client version and first continuation, from a
--- stream's watch page; nil unless it has a live chat.
function Parse_Page(html)
  local chat = {
    key = html:match('"INNERTUBE_API_KEY":"([^"]+)"'),
    version = html:match('"INNERTUBE_CONTEXT_CLIENT_VERSION":"([^"]+)"'),
    continuation = html:match(
      '"liveChatRenderer":{"continuations":%[{"reloadContinuationData":{"continuation":"([^"]+)"'
    ),
  }
  if chat.key and chat.version and chat.continuation then
    return chat
  end
  return nil
end

local COLORS = {
  "#ff7f50", "#1e90ff", "#00ff7f", "#9acd32", "#ff4500", "#daa520",
  "#ff69b4", "#5f9ea0", "#2e8b57", "#d2691e", "#8a2be2", "#b22222",
}

local function color_of(name)
  local total = 0
  for i = 1, #name do
    total = total + name:byte(i)
  end
  return COLORS[total % #COLORS + 1]
end

--- A chat item as a message: text messages and Super Chats; nil for the rest.
function To_Message(item)
  local text = dig(item, "liveChatTextMessageRenderer")
  local paid = dig(item, "liveChatPaidMessageRenderer")
  local r = text or paid
  if not r then
    return nil
  end

  local name = dig(r, "authorName", "simpleText") or "?"
  local usec = tonumber(r.timestampUsec)
  local elements = {
    { type = "timestamp", time = usec and usec // 1000 or nil },
    {
      type = "text",
      text = name .. ":",
      color = color_of(name),
      style = c2.FontStyle.ChatMediumBold,
      flags = c2.MessageElementFlag.Username,
    },
  }
  local amount = paid and dig(r, "purchaseAmountText", "simpleText")
  if amount then
    table.insert(elements, { type = "text", text = amount, style = c2.FontStyle.ChatMediumBold })
  end

  local plain = {}
  for _, run in ipairs(dig(r, "message", "runs") or {}) do
    if type(run.text) == "string" then
      table.insert(elements, { type = "text", text = run.text })
      table.insert(plain, run.text)
    elseif type(run.emoji) == "table" then
      local emoji = run.emoji
      local shortcut = dig(emoji, "shortcuts", 1) or emoji.emojiId or ""
      local thumb = dig(emoji, "image", "thumbnails", 1)
      if emoji.isCustomEmoji and thumb and type(thumb.url) == "string" then
        table.insert(elements, {
          type = "image",
          image = c2.Image.from_url(thumb.url, 1, { thumb.width or 24, thumb.height or 24 }),
          flags = c2.MessageElementFlag.EmoteImage,
          tooltip = shortcut,
        })
      else
        table.insert(elements, { type = "text", text = emoji.emojiId or shortcut })
      end
      table.insert(plain, shortcut)
    end
  end

  return c2.Message.new({
    id = "hydra-youtube-" .. tostring(r.id),
    display_name = name,
    message_text = table.concat(plain),
    flags = paid and c2.MessageFlag.Highlighted or nil,
    highlight_color = paid and "#40ffd700" or nil,
    elements = elements,
  })
end

local load

local function wait_for_live(w)
  if not w.waiting then
    w.waiting = true
    local channel = c2.Channel.by_name(w.split)
    if channel then
      channel:add_system_message(w.name .. " isn't live. Its chat shows here once it is.")
    end
  end
  c2.later(function()
    if is_current(w) then
      load(w)
    end
  end, OFFLINE_RETRY_MS)
end

local function poll(w, chat)
  local channel = c2.Channel.by_name(w.split)
  if not channel then
    -- The split was closed; start over once it's back.
    c2.later(function()
      if is_current(w) then
        load(w)
      end
    end, 1000)
    return
  end

  local r = request(c2.HTTPMethod.Post, "https://www.youtube.com/youtubei/v1/live_chat/get_live_chat?key=" .. chat.key)
  r:set_header("Content-Type", "application/json")
  r:set_payload(json.stringify({
    context = { client = { clientName = "WEB", clientVersion = chat.version } },
    continuation = chat.continuation,
  }))
  r:on_success(function(res)
    if not is_current(w) then
      return
    end
    local ok, data = pcall(json.parse, res:data())
    local live = ok and dig(data, "continuationContents", "liveChatContinuation")
    local next = dig(live, "continuations", 1)
    next = dig(next, "invalidationContinuationData") or dig(next, "timedContinuationData")
    if not next or type(next.continuation) ~= "string" then
      -- The stream ended.
      return wait_for_live(w)
    end
    local target = c2.Channel.by_name(w.split)
    for _, action in ipairs(dig(live, "actions") or {}) do
      local message = To_Message(dig(action, "addChatItemAction", "item"))
      if message and target then
        target:add_message(message)
      end
    end
    chat.continuation = next.continuation
    c2.later(function()
      if is_current(w) then
        poll(w, chat)
      end
    end, POLL_MS)
  end)
  r:on_error(function()
    if is_current(w) then
      wait_for_live(w)
    end
  end)
  r:execute()
end

load = function(w)
  local r = request(c2.HTTPMethod.Get, w.page)
  r:on_success(function(res)
    if not is_current(w) then
      return
    end
    local chat = Parse_Page(res:data())
    if not chat then
      return wait_for_live(w)
    end
    w.waiting = false
    poll(w, chat)
  end)
  r:on_error(function()
    if is_current(w) then
      wait_for_live(w)
    end
  end)
  r:execute()
end

--- A request from Hydra, if it's one: Twitch-style split name, YouTube page.
function Parse_Watch(text)
  local ok, w = pcall(json.parse, text)
  if not ok or type(w) ~= "table" then
    return nil
  end
  if type(w.split) ~= "string" or not w.split:match("^[a-z0-9_]+$") then
    return nil
  end
  if type(w.page) ~= "string" or not w.page:match("^https://www%.youtube%.com/%S+$") then
    return nil
  end
  return { split = w.split, page = w.page, name = type(w.name) == "string" and w.name or w.page }
end

local function start(w)
  local channel = c2.Channel.by_name(w.split)
  if not channel then
    -- Hydra asks before the split is there.
    c2.later(function()
      if is_current(w) then
        start(w)
      end
    end, CHECK_MS)
    return
  end
  channel:clear_messages()
  channel:add_system_message("YouTube chat of " .. w.name)
  load(w)
end

local function check()
  local text = ""
  local f = io.open(WATCH_FILE, "r")
  if f then
    text = f:read("a") or ""
    f:close()
  end
  if text ~= last_text then
    last_text = text
    watching = Parse_Watch(text)
    if watching then
      start(watching)
    end
  end
  c2.later(check, CHECK_MS)
end

check()
