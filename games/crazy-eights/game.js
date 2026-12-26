// Crazy Eights. Match the top card's suit or rank, or play an 8 and choose the
// suit. If you can't play, draw a card and your turn ends. First to run out wins.

const SUITS = ["♣", "♦", "♥", "♠"];
const RANKS = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];
const SUIT_NAMES = { "♣": "clubs", "♦": "diamonds", "♥": "hearts", "♠": "spades" };

const shuffle = cards => {
  const a = [...cards];
  for (let i = a.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [a[i], a[j]] = [a[j], a[i]];
  }
  return a;
};

const fits = (card, state) =>
  card.rank === "8" ||
  card.suit === state.suit ||
  card.rank === state.discard.at(-1).rank;

const face = card => card.rank + card.suit;

export function setup(players) {
  const deck = shuffle(SUITS.flatMap(suit =>
    RANKS.map(rank => ({ id: rank + suit, rank, suit }))));
  const hands = {};
  for (const p of players) hands[p.id] = deck.splice(0, 5);
  const top = deck.pop();
  return { players, hands, pile: deck, discard: [top], suit: top.suit,
           turn: 0, choosing: false, winner: null, last: "" };
}

export function update(state, move) {
  const me = move.player;
  if (state.winner) return "The game is over.";
  if (state.players[state.turn].id !== me) return "It's not your turn.";
  if (state.choosing && move.name !== "suit") return "Choose a suit first.";

  const { name } = state.players[state.turn];
  const hand = state.hands[me];
  const next = (state.turn + 1) % state.players.length;

  if (move.name === "play") {
    const card = hand.find(c => c.id === move.value);
    if (!card || !fits(card, state)) return "You can't play that card.";
    const rest = hand.filter(c => c !== card);
    const won = rest.length === 0;
    const choosing = card.rank === "8" && !won;
    return { ...state, choosing,
      hands: { ...state.hands, [me]: rest },
      discard: [...state.discard, card],
      suit: card.suit,
      winner: won ? me : null,
      turn: choosing ? state.turn : next,
      last: `${name} played ${face(card)}.` };
  }

  if (move.name === "suit") {
    if (!state.choosing || !SUITS.includes(move.value))
      return "You can't choose that suit.";
    return { ...state, suit: move.value, choosing: false, turn: next,
             last: `${name} chose ${SUIT_NAMES[move.value]}.` };
  }

  if (move.name === "draw") {
    if (hand.some(card => fits(card, state))) return "You have a card you can play.";
    let { pile, discard } = state;
    if (pile.length === 0) {       // reuse the discards
      pile = shuffle(discard.slice(0, -1));
      discard = discard.slice(-1);
    }
    return { ...state, discard, turn: next,
      pile: pile.slice(1),
      hands: { ...state.hands, [me]: [...hand, ...pile.slice(0, 1)] },
      last: pile.length ? `${name} drew a card.` : `${name} passed.` };
  }

  return "Unknown move.";
}

// The id lets the engine glide a card from a hand to the table.
const cardHtml = (card, tag = "div", attributes = "") =>
  `<${tag} id="card-${card.id}" class="card ${SUIT_NAMES[card.suit]}" ${attributes}>
    <b>${card.rank}</b><span>${card.suit}</span>
  </${tag}>`;

export function view(state, viewer) {
  const current = state.players[state.turn];
  const winner = state.players.find(p => p.id === state.winner);
  const mine = viewer.id === current.id;
  const status =
    winner ? (winner.id === viewer.id ? "You win!" : `${winner.name} wins!`)
    : mine ? (state.choosing ? "Choose a suit" : "Your turn")
    : state.choosing ? `${current.name} is choosing a suit`
    : `${current.name}'s turn`;

  const table = `
    <section class="table">
      <p class="status ${mine || winner ? "active" : ""}">${status}</p>
      <div class="cards">
        <div class="card back"><b>${state.pile.length}</b></div>
        ${cardHtml(state.discard.at(-1))}
      </div>
      <p>Suit to follow: <span class="suit ${SUIT_NAMES[state.suit]}">${state.suit}</span></p>
      <p class="last">${state.last}</p>
    </section>
    <ul class="players">
      ${state.players.map(p => `<li class="${p === current && !winner ? "current" : ""}">
        ${p.name} <b>${state.hands[p.id].length}</b></li>`).join("")}
    </ul>`;

  if (viewer.kind === "board") return `<div class="board">${table}</div>`;

  // The rules are only in update. To see if a button should work, try its move.
  const off = (name, value) =>
    typeof update(state, { player: viewer.id, name, value }) === "string" ? "disabled" : "";
  const button = (name, value, content) =>
    `<button data-move="${name}" data-value="${value}" ${off(name, value)}>${content}</button>`;

  const actions = state.choosing && mine
    ? SUITS.map(s => button("suit", s, `<span class="suit ${SUIT_NAMES[s]}">${s}</span>`)).join("")
    : winner ? "" : button("draw", "", "Draw a card");

  return `<div class="phone">
    ${table}
    <div class="actions">${actions}</div>
    <div class="hand">
      ${state.hands[viewer.id].map(c =>
        cardHtml(c, "button", `data-move="play" data-value="${c.id}" ${off("play", c.id)}`)).join("")}
    </div>
  </div>`;
}
