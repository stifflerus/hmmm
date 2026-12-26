# Hmmm

**H**yper**M**edia **M**oore **M**achine: a free and open source engine for turn-based board games on your local network. One person starts the server, and everyone else joins by scanning a QR code with their phone. Players need only a browser.

## Play

You need [Rust](https://rustup.rs) 1.88 or newer and a C compiler.

```sh
cargo install --path crates/hmmm-cli
hmmm pack games/crazy-eights            # makes games/crazy-eights.hmmm
hmmm play games/crazy-eights.hmmm
```

The terminal shows a QR code for the players and an address for the host. Open the host's address on a screen everyone can see: it shows the shared board and has the button that starts the game. To play as well, join from your own phone.

- The game is saved after every move. Run the same command again to carry on, or add `--new` to start over.
- A phone that sleeps or reloads gets its seat back. For a phone that died, open the address on another one, choose the player's name and let the host allow it.
- **Only load games you trust.** A game decides everything players see.

## Write a game

A game is a folder, packed into one file:

| File | Contents |
| --- | --- |
| `manifest.json` | name, version, number of players, and whether there is a shared board |
| `game.js` | the rules and the views |
| `style.css` | optional styles |
| `assets/` | optional images, fonts and sounds, used as `assets/…` in HTML and CSS |

`game.js` is a single JavaScript module that exports three functions:

- `setup(players)` returns the starting state.
- `update(state, move)` returns the next state, or a short message that refuses the move.
- `view(state, viewer)` returns the HTML for one player or for the shared board.

A button makes a move by naming it: `<button data-move="play" data-value="Q♥">`. The engine sends the move to `update` along with the player who made it.

**`update` is the only place for rules, and it must check every move**, including whose turn it is, because a phone can send anything. To see whether a button should be enabled, `view` can try the move with `update`. For that to work, `update` has to build a new state instead of changing the one it was given.

The functions can't do anything except compute their result. There is no clock, network or storage, and every call starts from nothing. `Math.random` works and is repeatable, so the same seed and moves always give the same game. The state is stored as JSON.

Elements that have an `id` in both the old and the new HTML glide to their new place.

[`games/crazy-eights`](games/crazy-eights/game.js) is a complete example, and [`types/hmmm.d.ts`](types/hmmm.d.ts) describes everything the engine passes in and expects back. While you work on a game, run:

```sh
hmmm dev games/crazy-eights --players 3
```

It shows every player's screen side by side, reloads when you save, keeps the current game going, and reports code that changes its state.

## Layout

- `crates/hmmm-engine`: the portable core. It runs games in [QuickJS](https://github.com/DelSkayn/rquickjs), keeps the state and serves the browsers.
- `crates/hmmm-cli`: the `hmmm` command, a thin host around the engine.
- `games`, `types`: the example game and the types for game authors.

## License

The engine and its hosts are licensed under the [GNU General Public License, version 3](LICENSE). The [types](types/LICENSE) and [Crazy Eights](games/crazy-eights/LICENSE) use the MIT license, so you can start your own game from them under any license.
