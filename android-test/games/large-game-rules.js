// The rules of the made-up large game. The CARDS table above them is generated.
const KINDS = ["hill", "forest", "field", "river", "town"];

export function setup(players) {
  const spaces = [];
  for (let i = 0; i < 400; i++)
    spaces.push({ id: i, kind: KINDS[Math.floor(Math.random() * 5)],
      level: Math.floor(Math.random() * 4), owner: null,
      near: [i - 1, i + 1, i - 20, i + 20].filter(n => n >= 0 && n < 400),
      note: "Space " + i + " on the main map of the island, revealed at the start of the game" });
  const stock = {}, hands = {};
  players.forEach((p, i) => {
    stock[p.id] = { wood: 20, clay: 20, grain: 20, points: 0 };
    hands[p.id] = Array.from({ length: 12 }, (_, n) => (i * 12 + n) % 800);
  });
  const deck = Array.from({ length: 700 }, (_, n) => n + 100);
  return { players, spaces, stock, hands, deck, turn: 0,
    log: Array.from({ length: 260 }, (_, n) => "Turn " + n + ": a player built something on a space") };
}

export function update(state, move) {
  const me = move.player;
  if (state.players[state.turn].id !== me) return "It's not your turn.";
  const next = (state.turn + 1) % state.players.length;
  if (move.name === "play") {
    const card = CARDS[move.value];
    if (!card || !state.hands[me].includes(card.id)) return "You don't have that card.";
    const ok = card.allowed(state, me);
    if (ok !== true) return ok || "You can't play that card here.";
    return { ...state, turn: next,
      stock: { ...state.stock, [me]: card.effect(state, me) },
      hands: { ...state.hands, [me]: state.hands[me].filter(c => c !== card.id) } };
  }
  if (move.name === "claim") {
    const space = state.spaces[move.value];
    if (!space || space.owner !== null) return "That space is taken.";
    return { ...state, turn: next,
      spaces: state.spaces.map(s => s === space ? { ...s, owner: me } : s) };
  }
  return "Unknown move.";
}

export function view(state, viewer) {
  const map = state.spaces.map(s =>
    `<polygon class="${s.kind} level${s.level}" id="s${s.id}" data-move="claim" data-value="${s.id}"${
      s.owner ? ` data-owner="${s.owner}"` : ""}/>`).join("");
  const stocks = state.players.map(p =>
    `<li>${p.name}: ${Object.entries(state.stock[p.id]).map(([k, v]) => `${v} ${k}`).join(", ")}</li>`).join("");
  const table = `<svg>${map}</svg><ul>${stocks}</ul><p>${state.log.at(-1)}</p>`;
  if (viewer.kind === "board") return table;
  return table + state.hands[viewer.id].map(id => {
    const off = typeof update(state, { player: viewer.id, name: "play", value: id }) === "string";
    return `<button data-move="play" data-value="${id}"${off ? " disabled" : ""}>${CARDS[id].title}: ${CARDS[id].text}</button>`;
  }).join("");
}
