// The Crazy Eights example from the engine design doc, used here as the small game.
const SUITS = ["♣", "♦", "♥", "♠"];
const RANKS = ["A", "2", "3", "4", "5", "6", "7",
               "8", "9", "10", "J", "Q", "K"];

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

export function setup(players) {
  const deck = shuffle(SUITS.flatMap(suit =>
    RANKS.map(rank => ({ id: rank + suit, rank, suit }))));
  const hands = {};
  for (const p of players) hands[p.id] = deck.splice(0, 5);
  const top = deck.pop();
  return { players, hands, pile: deck, discard: [top],
           suit: top.suit, turn: 0,
           choosing: false, winner: null };
}

export function update(state, move) {
  const me = move.player;
  if (state.winner) return "The game is over.";
  if (state.players[state.turn].id !== me)
    return "It's not your turn.";
  if (state.choosing && move.name !== "suit")
    return "Choose a suit first.";

  const hand = state.hands[me];
  const next = (state.turn + 1) % state.players.length;

  if (move.name === "play") {
    const card = hand.find(c => c.id === move.value);
    if (!card || !fits(card, state))
      return "You can't play that card.";
    const rest = hand.filter(c => c !== card);
    const won = rest.length === 0;
    const choosing = card.rank === "8" && !won;
    return { ...state, choosing,
      hands: { ...state.hands, [me]: rest },
      discard: [...state.discard, card],
      suit: card.suit,
      winner: won ? me : null,
      turn: choosing ? state.turn : next };
  }

  if (move.name === "suit") {
    if (!state.choosing || !SUITS.includes(move.value))
      return "You can't choose that suit.";
    return { ...state, suit: move.value,
             choosing: false, turn: next };
  }

  if (move.name === "draw") {
    if (hand.some(card => fits(card, state)))
      return "You have a card you can play.";
    let { pile, discard } = state;
    if (pile.length === 0) {       // reuse the discards
      pile = shuffle(discard.slice(0, -1));
      discard = discard.slice(-1);
    }
    return { ...state, discard, turn: next,
      pile: pile.slice(1),
      hands: { ...state.hands,
               [me]: [...hand, ...pile.slice(0, 1)] } };
  }

  return "Unknown move.";
}

const face = card => card.rank + card.suit;

export function view(state, viewer) {
  const current = state.players[state.turn];
  const winner = state.players
    .find(p => p.id === state.winner);
  const table = `
    <p class="card">${face(state.discard.at(-1))}</p>
    <p>Suit to follow: ${state.suit}</p>
    <p>${winner ? `${winner.name} wins!`
                : `${current.name}'s turn`}</p>`;

  if (viewer.kind === "board")
    return table + state.players.map(p =>
      `<p>${p.name}: ${state.hands[p.id].length} cards</p>`
    ).join("");

  // Try the move: if update refuses it, disable the button
  const button = (name, value, label) => {
    const result = update(state,
      { player: viewer.id, name, value });
    const off = typeof result === "string" ? "disabled" : "";
    return `<button data-move="${name}"
      data-value="${value}" ${off}>${label}</button>`;
  };

  const hand = state.hands[viewer.id];
  return `${table}
    <div class="hand">
      ${hand.map(c => button("play", c.id, face(c))).join("")}
    </div>
    <div>
      ${SUITS.map(s => button("suit", s, s)).join("")}
      ${button("draw", "", "Draw a card")}
    </div>`;
}
