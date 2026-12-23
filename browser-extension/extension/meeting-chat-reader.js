// Part of Librelog's browser extension. Reads the call's chat while the chat
// panel is open; it never opens the panel, types, or clicks.
(function installLibrelogMeetingChatReader(global) {
  "use strict";
  if (global.librelogMeetingChatReader) {
    global.librelogMeetingChatReader.restart();
    return;
  }

  /**
   * Google documents no markup for Meet's chat and its class names change, so this relies on what
   * the desktop app's accessibility reader also sees: a panel with a heading and a message box, in
   * which a name and a time come before the messages they belong to. `message` is used when Meet
   * marks its messages, and nothing depends on it.
   */
  const MEET = {
    input: "textarea, [contenteditable='true'][role='textbox']",
    inputLabel: /^(send a message|envi(ar|e) (uma )?mensagem)/i,
    heading: "h1, h2, h3, [role='heading']",
    message: "[data-message-id]",
    people: "[data-participant-id] [data-self-name], [data-participant-name]",
    skip: "button, [role='button'], [role='tooltip'], [aria-hidden='true'], [hidden], textarea, [contenteditable='true'], h1, h2, h3, [role='heading'], i, svg, style, script",
  };
  const HINTS =
    /^(hover over a message to pin it|passe o cursor sobre uma mensagem para fixá-la|new messages|novas mensagens)\.?$/i;
  const TIME = /^\d{1,2}:\d{2}(\s*[ap]\.?\s?m\.?)?$/i;
  const NAME_AND_TIME = /^(.+?)\s+(\d{1,2}:\d{2}(?:\s*[ap]\.?\s?m\.?)?)$/i;
  const INLINE = new Set(
    "A ABBR B BDI BR CODE EM FONT IMG MARK S SMALL SPAN STRONG SUB SUP TIME U WBR".split(
      " ",
    ),
  );

  const READ_MS = 1_000;
  /** Unchanged messages again this often, so a setting turned back on sees where the chat is. */
  const REPEAT_MS = 5_000;
  /** The app's limits; plugins/local-api/src/browser_meeting/protocol.rs enforces them. */
  const MAX_MESSAGES = 80;
  const MAX_TEXT = 2_000;
  /** Well under what one native message may hold. */
  const MAX_BYTES = 100_000;

  const clean = (text) => (text || "").replace(/\s+/g, " ").trim();
  const labelOf = (field) =>
    clean(
      field.getAttribute("aria-label") || field.getAttribute("placeholder"),
    );

  /** The open chat panel, or null. */
  function panel() {
    const field = [...document.querySelectorAll(MEET.input)].find(
      (element) =>
        MEET.inputLabel.test(labelOf(element)) &&
        !element.closest("[aria-hidden='true'],[hidden]"),
    );
    for (
      let element = field?.parentElement;
      element && element !== document.body;
      element = element.parentElement
    )
      if (element.querySelector(MEET.heading)) return element;
    return null;
  }

  function blockOf(node) {
    let element = node.parentElement;
    while (INLINE.has(element.tagName)) element = element.parentElement;
    return element;
  }

  function linkOf(anchor) {
    try {
      const url = new URL(anchor.href);
      const target =
        /(^|\.)google\.com$/.test(url.hostname) && url.pathname === "/url"
          ? url.searchParams.get("q") || url.searchParams.get("url")
          : null;
      const link = target ? new URL(target) : url;
      return /^https?:$/.test(link.protocol) ? target || anchor.href : null;
    } catch {
      return null;
    }
  }

  /** The panel's visible text in order, one entry per block of text. */
  function blocks(root) {
    const found = [];
    const walker = document.createTreeWalker(
      root,
      4 /* NodeFilter.SHOW_TEXT */,
    );
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (!node.data.trim() || node.parentElement.closest(MEET.skip)) continue;
      const element = blockOf(node);
      let block = found.at(-1);
      if (block?.element !== element) {
        block = { element, parts: [], links: [], text: "", anchor: null };
        found.push(block);
      }
      block.parts.push(clean(node.data));
      const anchor = node.parentElement.closest("a[href]");
      const link = anchor && linkOf(anchor);
      if (!link) {
        block.text += node.data;
        continue;
      }
      if (anchor === block.anchor) continue;
      block.anchor = anchor;
      const shown = clean(anchor.textContent);
      // The whole address where Meet shows it shortened.
      const address = link.includes(shown.replace(/(…|\.\.\.)$/, ""));
      const before = block.text && !/\s$/.test(block.text) ? " " : "";
      block.text += before + (address ? link : shown);
      block.links.push(link);
    }
    for (const block of found) block.text = clean(block.text);
    return found.filter((block) => !HINTS.test(block.text));
  }

  function peopleNames() {
    const names = new Set(["You", "Você"]);
    for (const element of document.querySelectorAll(MEET.people))
      for (const name of [
        element.getAttribute("data-self-name"),
        element.getAttribute("data-participant-name"),
        element.textContent,
      ])
        if (clean(name)) names.add(clean(name));
    return names;
  }

  function read() {
    const root = panel();
    if (!root) return null;
    const found = blocks(root);
    const names = peopleNames();
    const inMessage = (block) => Boolean(block.element.closest(MEET.message));
    const marked = found.some(inMessage);

    /** Whether the two blocks sit in a header of their own, apart from any message. */
    const paired = (name, time) => {
      let shared = time.element.parentElement;
      while (!shared.contains(name.element)) shared = shared.parentElement;
      return (
        shared !== root &&
        found.filter((block) => shared.contains(block.element)).length === 2
      );
    };

    const headers = new Map();
    const senders = new Set();
    found.forEach((block, index) => {
      if (marked && inMessage(block)) return;
      // A message that is only a time, right under its own header.
      if (!marked && headers.has(found[index - 1])) return;
      if (TIME.test(block.text)) {
        const name = found[index - 1];
        const named =
          name &&
          !headers.has(name) &&
          !(marked && inMessage(name)) &&
          (names.has(name.text) || paired(name, block));
        if (named) senders.add(name);
        headers.set(block, {
          sender: named ? name.text : null,
          timestamp: block.text,
        });
        return;
      }
      const last = block.parts.at(-1);
      if (block.parts.length > 1 && TIME.test(last)) {
        headers.set(block, {
          sender: clean(block.parts.slice(0, -1).join(" ")),
          timestamp: last,
        });
        return;
      }
      const together = NAME_AND_TIME.exec(block.text);
      if (together && names.has(together[1]))
        headers.set(block, { sender: together[1], timestamp: together[2] });
    });

    const messages = [];
    let header = null;
    for (const block of found) {
      if (headers.has(block)) {
        header = headers.get(block);
        continue;
      }
      // Meet's notes about the chat come before any name and time.
      if (senders.has(block) || !header || !block.text) continue;
      if (marked && !inMessage(block)) continue;
      const container = marked ? block.element.closest(MEET.message) : null;
      const last = messages.at(-1);
      if (container && last?.container === container) {
        last.text += `\n${block.text}`;
        last.links.push(...block.links);
        continue;
      }
      messages.push({
        container,
        sender: header.sender && header.sender.slice(0, 120),
        timestamp: header.timestamp,
        text: block.text,
        links: [...block.links],
      });
    }
    return messages.map(({ sender, timestamp, text, links }) => ({
      sender,
      timestamp,
      text: text.slice(0, MAX_TEXT),
      links: links.slice(0, 20),
    }));
  }

  /** The latest messages that fit in one native message. */
  function bounded(messages) {
    const encoder = new TextEncoder();
    const kept = [];
    let bytes = 0;
    for (const message of messages.slice(-MAX_MESSAGES).reverse()) {
      bytes += encoder.encode(JSON.stringify(message)).length + 1;
      if (bytes > MAX_BYTES) break;
      kept.unshift(message);
    }
    return kept;
  }

  let timer;
  let run = 0;
  let call = null;
  let lastSent = "";
  let lastSentAt = 0;

  function tick() {
    if (global.location.pathname !== call) {
      stop();
      return;
    }
    let messages;
    try {
      messages = read();
    } catch {
      return;
    }
    if (!messages) return;
    messages = bounded(messages);
    const key = JSON.stringify(messages);
    const now = Date.now();
    if (key === lastSent && now - lastSentAt < REPEAT_MS) return;
    lastSent = key;
    lastSentAt = now;
    const sent = run;
    const gone = () => {
      if (sent === run) stop();
    };
    // Rejects or throws once the extension was reloaded or removed.
    try {
      void Promise.resolve(
        chrome.runtime.sendMessage({
          type: "librelog_meeting_chat_messages",
          messages,
        }),
      ).catch(gone);
    } catch {
      gone();
    }
  }

  function stop() {
    clearInterval(timer);
    timer = undefined;
    run += 1;
    lastSent = "";
    lastSentAt = 0;
  }

  function restart() {
    stop();
    call = global.location.pathname;
    timer = setInterval(tick, READ_MS);
    tick();
  }

  global.librelogMeetingChatReader = { MEET, read, restart, stop };
  restart();
})(globalThis);
