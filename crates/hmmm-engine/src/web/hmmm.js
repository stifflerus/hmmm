// The engine's only script in the browser. It shows what the server sends and
// reports taps. It contains no game code and knows nothing about any game.
"use strict";

const role = { "/board": "board", "/host": "host" }[location.pathname] ?? "player";
const hash = location.hash.slice(1);

const gameRoot = document.getElementById("hmmm-game");
// The engine's own controls live in a shadow root, so a game's stylesheet and
// theirs can't affect each other.
const ui = document.querySelector("hmmm-ui").attachShadow({ mode: "open" });
ui.innerHTML = `<link rel="stylesheet" href="/hmmm.css">
  <div id="page"></div><div id="notice" role="status" hidden></div>
  <div id="offline" role="status" hidden>Reconnecting…</div>`;
const [pageRoot, noticeBox, offlineBox] = ["page", "notice", "offline"].map(id => ui.getElementById(id));

// ---- The seat ----

// A key in the address wins, so that several seats can be open side by side in
// development. Storage can be unavailable, for example in private windows.
let seatKey = hash.startsWith("seat=") ? hash.slice(5) : null;
const keepsSeat = seatKey === null;
if (keepsSeat) try { seatKey = localStorage.getItem("hmmm-seat"); } catch {}

const rememberSeat = key => {
  seatKey = key;
  if (keepsSeat) try { localStorage.setItem("hmmm-seat", key); } catch {}
};

// ---- The connection ----

let socket;
let retryIn = 250;
let retryTimer;
let pongTimer;

const send = message => {
  if (socket.readyState !== WebSocket.OPEN) return false;
  socket.send(JSON.stringify(message));
  return true;
};

const connect = () => {
  clearTimeout(retryTimer);
  clearTimeout(pongTimer);
  if (socket) {
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
  }
  socket = new WebSocket(`ws://${location.host}/ws`);
  socket.onopen = () => {
    retryIn = 250;
    offlineBox.hidden = true;
    send({ type: "hello", role, key: role === "host" ? hash : seatKey });
  };
  socket.onmessage = event => receive(JSON.parse(event.data));
  socket.onclose = () => {
    offlineBox.hidden = false;
    retryTimer = setTimeout(connect, retryIn);
    retryIn = Math.min(retryIn * 2, 3000);
  };
};

// A phone that wakes up may believe an old connection still works.
const wake = () => {
  if (document.visibilityState !== "visible") return;
  if (!send({ type: "ping" })) return connect();
  clearTimeout(pongTimer);
  pongTimer = setTimeout(connect, 1500);
};
document.addEventListener("visibilitychange", wake);
addEventListener("pageshow", event => { if (event.persisted) wake(); });
addEventListener("online", wake);

const receive = message => {
  switch (message.type) {
    case "show": return show(message);
    case "notice": return notice(message.text);
    case "seat": return rememberSeat(message.key);
    case "pong": return clearTimeout(pongTimer);
  }
};

// ---- Showing ----

let screen = 0;
let noticeTimer;

const notice = text => {
  noticeBox.textContent = text;
  noticeBox.hidden = false;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => { noticeBox.hidden = true; }, 4000);
};

const show = message => {
  document.title = message.title;
  document.body.dataset.page = message.page;
  if (message.game) {
    screen = message.game.screen;
    loadStyle(message.game.version);
    if (message.game.html !== undefined) {
      const template = document.createElement("template");
      template.innerHTML = message.game.html;
      update(gameRoot, template.content, true);
    }
  } else {
    gameRoot.replaceChildren();
    document.getElementById("hmmm-style")?.remove();
  }
  const page = document.createDocumentFragment();
  page.append(...enginePage(message));
  update(pageRoot, page, false);
};

const loadStyle = version => {
  const href = `/style.css?v=${version}`;
  const old = document.getElementById("hmmm-style");
  if (old?.getAttribute("href") === href) return;
  const link = document.createElement("link");
  Object.assign(link, { rel: "stylesheet", href, id: "hmmm-style" });
  // Keep the old styles until the new ones are here, so nothing flashes.
  link.onload = () => old?.remove();
  document.head.append(link);
};

// Changes the page to match new HTML while keeping every element that is still
// there. That is what preserves scrolling and opened sections, and lets an
// element with an id glide to its new place.
const update = (root, wanted, animate) => {
  const byId = new Map();
  const before = new Map();
  for (const element of root.querySelectorAll("[id]")) {
    byId.set(element.id, element);
    before.set(element, element.getBoundingClientRect());
  }
  const kept = [];

  const children = (parent, wantedParent) => {
    let last = null;
    for (const want of wantedParent.childNodes) {
      const next = last ? last.nextSibling : parent.firstChild;
      let node = null;
      if (want.id) {
        const old = byId.get(want.id);
        if (old && old.nodeName === want.nodeName && !old.contains(parent)) {
          node = old;
          kept.push(old);
          byId.delete(want.id);
        }
      } else if (next && !next.id && next.nodeName === want.nodeName) {
        node = next;
      }
      node ??= document.importNode(want, false);
      if (node !== next) parent.insertBefore(node, next);
      if (node.nodeType === Node.ELEMENT_NODE) {
        attributes(node, want);
        children(node, want);
      } else if (node.data !== want.data) {
        node.data = want.data;
      }
      last = node;
    }
    while (last ? last.nextSibling : parent.firstChild)
      (last ? last.nextSibling : parent.firstChild).remove();
  };

  const attributes = (node, want) => {
    // Whether a section is open is up to the person looking at it.
    const personal = name => name === "open" && node.localName === "details";
    for (const { name, value } of want.attributes)
      if (!personal(name) && node.getAttribute(name) !== value) node.setAttribute(name, value);
    for (const { name } of [...node.attributes])
      if (!personal(name) && !want.hasAttribute(name)) node.removeAttribute(name);
  };

  children(root, wanted);

  if (!animate || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const moved = new Set();
  const moves = [];
  for (const element of kept) {
    if (!element.isConnected || element.ownerSVGElement) continue;
    const [from, to] = [before.get(element), element.getBoundingClientRect()];
    const [x, y] = [from.x - to.x, from.y - to.y];
    if (from.width && to.width && Math.hypot(x, y) > 1) {
      moved.add(element);
      moves.push([element, x, y]);
    }
  }
  for (const [element, x, y] of moves) {
    // Something inside a moving element is already carried along.
    let parent = element.parentElement;
    while (parent && !moved.has(parent)) parent = parent.parentElement;
    if (!parent)
      element.animate({ translate: [`${x}px ${y}px`, "0px 0px"] }, { duration: 300, easing: "ease-out" });
  }
};

// ---- Moves ----

gameRoot.addEventListener("click", event => {
  const target = event.target.closest("[data-move]");
  if (!target || target.disabled || target.getAttribute("aria-disabled") === "true") return;
  const move = { type: "move", screen, name: target.dataset.move, value: target.dataset.value ?? "" };
  if (!send(move)) notice("Not connected. Try again in a moment.");
});

// ---- The engine's own pages: joining, the lobby and the host's controls ----

const h = (tag, attributes, ...content) => {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes ?? {}))
    if (value !== false && value != null) element.setAttribute(name, value === true ? "" : value);
  element.append(...content.flat().filter(item => item != null && item !== false));
  return element;
};
const button = (action, label, attributes) =>
  h("button", { type: "button", "data-do": action, ...attributes }, label);

let showInvite = false;
let confirming = null;
let latest;

const enginePage = message => {
  latest = message;
  const { page, title, you, lobby, host } = message;
  const parts = [];
  if (host?.problem)
    parts.push(h("section", { class: "problem" }, h("strong", null, "The game has a problem"), h("pre", null, host.problem)));

  if (page === "join") {
    const full = lobby.players.length >= lobby.max;
    parts.push(h("section", { class: "card" },
      h("h1", null, title),
      full ? h("p", null, "The game is full.")
        : h("form", { "data-do": "join" },
          h("label", { for: "name" }, "Your name"),
          h("input", { id: "name", maxlength: 20, autocomplete: "off", autocapitalize: "words", enterkeyhint: "go" }),
          h("button", null, "Join")),
      playerList(lobby, false)));
  } else if (page === "lobby") {
    parts.push(h("section", { class: you ? "card" : "card wide" },
      h("h1", null, title),
      you ? h("p", null, `You're in, ${you}. The game starts when everyone is here.`) : invitation(host),
      playerList(lobby, Boolean(host)),
      host && button("start", "Start the game", { disabled: lobby.players.length < lobby.min })));
  } else if (page === "claim") {
    const asked = lobby.players.find(p => p.id === lobby.asked);
    parts.push(h("section", { class: "card" },
      h("h1", null, title),
      asked ? h("p", null, `Asking the host to let you play as ${asked.name}…`)
        : h("p", null, "This game has already started. If you were playing, choose your name and the host will let you back in."),
      h("div", { class: "seats" }, lobby.players.map(p =>
        button("claim", p.online ? `${p.name} (connected)` : p.name, { "data-seat": p.id, disabled: p.id === lobby.asked })))));
  } else if (page === "no_board") {
    parts.push(h("section", { class: "card" }, h("h1", null, title), h("p", null, "The game is on. Look at your phones.")));
  }

  if (host?.dev_seats.length && host.playing)
    parts.push(h("div", { class: "dev" }, host.dev_seats.map(seat =>
      h("figure", null, h("figcaption", null, seat.name), h("iframe", { src: `/#seat=${seat.key}`, title: seat.name })))));

  if (host?.claims.length)
    parts.push(h("section", { class: "claims" }, host.claims.map(claim =>
      h("p", null, `Someone wants to play as ${claim.name}. `,
        button("allow", "Allow", { "data-claim": claim.claim }), " ",
        button("refuse", "Refuse", { "data-claim": claim.claim, class: "quiet" })))));

  if (host?.playing) {
    if (showInvite) parts.push(h("section", { class: "card wide" }, invitation(host)));
    const sure = (action, label) => confirming === action
      ? button(action, "Tap again to end this game", { class: "danger" })
      : button(action, label, { class: "quiet" });
    parts.push(h("nav", null,
      button("invite", showInvite ? "Hide QR code" : "Show QR code", { class: "quiet" }),
      sure("restart", "New game"), sure("lobby", "Back to lobby")));
  }
  return parts;
};

const invitation = host => h("div", { class: "invitation" },
  h("img", { src: "/qr.svg", alt: "QR code to join the game" }),
  h("p", null, "Scan to join, or open ", h("strong", null, host?.join_url ?? `${location.origin}/`)));

const playerList = (lobby, removable) => [
  h("ul", null, lobby.players.map(p => h("li", { class: p.online ? "" : "away" },
    p.online ? p.name : `${p.name} (away)`,
    removable && button("remove", "Remove", { "data-seat": p.id, class: "quiet", "aria-label": `Remove ${p.name}` })))),
  h("p", { class: "count" }, `${lobby.players.length} joined. This game is for ${
    lobby.min === lobby.max ? lobby.min : `${lobby.min} to ${lobby.max}`} players.`),
];

const redraw = () => {
  const page = document.createDocumentFragment();
  page.append(...enginePage(latest));
  update(pageRoot, page, false);
};

const confirmed = action => {
  const sure = confirming === action;
  confirming = sure ? null : action;
  if (!sure) setTimeout(() => { if (confirming === action) { confirming = null; redraw(); } }, 4000);
  redraw();
  return sure;
};

ui.addEventListener("click", event => {
  const target = event.target.closest("button[data-do]");
  if (!target) return;
  const { seat, claim } = target.dataset;
  switch (target.dataset.do) {
    case "start": return send({ type: "start" });
    case "restart": return confirmed("restart") && send({ type: "start" });
    case "lobby": return confirmed("lobby") && send({ type: "back_to_lobby" });
    case "invite": showInvite = !showInvite; return redraw();
    case "remove": return send({ type: "remove", seat });
    case "claim": return send({ type: "claim", seat });
    case "allow": return send({ type: "answer_claim", claim: Number(claim), allow: true });
    case "refuse": return send({ type: "answer_claim", claim: Number(claim), allow: false });
  }
});

ui.addEventListener("submit", event => {
  event.preventDefault();
  send({ type: "join", name: ui.getElementById("name").value });
});

connect();
