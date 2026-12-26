//! Generates a made-up game the size of a big German-style game:
//! about 570 KB of code and 80 KB of state.

const CARDS: usize = 800;

pub fn source() -> String {
    let mut s = String::with_capacity(600_000);
    s.push_str("const CARDS = {};\n");
    for i in 0..CARDS {
        let (a, b, c, d) = (i % 7 + 1, i % 5 + 2, i % 11, (i * 37) % 400);
        s.push_str(&format!(
            r#"CARDS[{i}] = {{
  id: {i}, title: "Card number {i}", cost: {{ wood: {a}, clay: {b}, grain: {c} }},
  text: "When you play this card, gain {a} wood and {b} clay for each building next to space {d}.",
  allowed(state, player) {{
    const p = state.stock[player];
    if (p.wood < {a} || p.clay < {b}) return "You can't pay for card {i}.";
    const near = state.spaces[{d}];
    return near.owner === null || near.owner === player || near.level < {b};
  }},
  effect(state, player) {{
    const p = state.stock[player];
    const near = state.spaces[{d}];
    const bonus = near.level * {a} + (near.kind === "hill" ? {b} : {c});
    return {{ ...p, wood: p.wood - {a} + bonus % 3, clay: p.clay - {b}, points: p.points + bonus }};
  }},
}};
"#
        ));
    }
    s.push_str(include_str!("../games/large-game-rules.js"));
    s
}
