use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;

fn crazy_eights() -> Game {
    Game::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/crazy-eights")).unwrap()
}

/// A small game made of the given rules.
fn small_game(rules: &str) -> (tempfile::TempDir, Game) {
    let folder = tempfile::tempdir().unwrap();
    let manifest = r#"{"hmmm":1,"name":"Small","version":"1","players":{"min":1,"max":3}}"#;
    std::fs::write(folder.path().join("manifest.json"), manifest).unwrap();
    std::fs::write(folder.path().join("game.js"), rules).unwrap();
    let game = Game::load(folder.path()).unwrap();
    (folder, game)
}

fn options(save: Option<PathBuf>) -> TableOptions {
    TableOptions {
        limits: Limits::default(),
        save,
        dev_players: None,
        join_url: "http://example/".into(),
        host_key: "secret".into(),
        log: Box::new(|_| {}),
    }
}

struct Screen {
    id: ConnectionId,
    received: Arc<Mutex<Vec<Value>>>,
}

impl Screen {
    fn open(table: &mut Table, role: &str, key: Option<&str>) -> Self {
        let received = Arc::new(Mutex::new(Vec::new()));
        let copy = received.clone();
        let id = table.connect(Box::new(move |text| {
            copy.lock()
                .unwrap()
                .push(serde_json::from_str(&text).unwrap());
        }));
        let screen = Self { id, received };
        screen.send(table, json!({ "type": "hello", "role": role, "key": key }));
        screen
    }

    fn host(table: &mut Table) -> Self {
        Self::open(table, "host", Some("secret"))
    }

    fn join(table: &mut Table, name: &str) -> Self {
        let screen = Self::open(table, "player", None);
        screen.send(table, json!({ "type": "join", "name": name }));
        screen
    }

    fn send(&self, table: &mut Table, message: Value) {
        table.receive(self.id, serde_json::from_value(message).unwrap());
    }

    fn make_move(&self, table: &mut Table, screen: u64, name: &str, value: &str) {
        self.send(
            table,
            json!({ "type": "move", "screen": screen, "name": name, "value": value }),
        );
    }

    fn last(&self, kind: &str) -> Value {
        let received = self.received.lock().unwrap();
        received
            .iter()
            .rev()
            .find(|m| m["type"] == kind)
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn page(&self) -> String {
        self.last("show")["page"]
            .as_str()
            .unwrap_or("nothing")
            .to_string()
    }
}

const COUNTER: &str = r#"
    export const setup = players => ({ n: 0, log: [] });
    export const update = (state, move) => {
      if (move.name === "crash") throw new Error("oops");
      if (move.name === "bad view") return { ...state, broken: true };
      if (move.name === "no") return "No.";
      if (move.name === "mutate") { state.n = 100; return "Refused after changing it."; }
      return { n: state.n + 1, log: [...state.log, move] };
    };
    export const view = (state, viewer) => {
      if (state.broken) throw new Error("can't draw");
      return `<p>${state.n}</p>`;
    };"#;

fn state(table: &Table) -> Value {
    serde_json::from_str(&table.play.as_ref().unwrap().state).unwrap()
}

#[test]
fn joining_and_starting() {
    let mut table = Table::new(crazy_eights(), options(None)).unwrap();
    let host = Screen::host(&mut table);
    let ada = Screen::join(&mut table, "  Ada <b>'s ");
    assert_eq!(ada.last("show")["you"], "Ada b’s");

    // Too few players, and a name that is taken.
    host.send(&mut table, json!({ "type": "start" }));
    assert_eq!(
        host.last("notice")["text"],
        "This game needs 2 to 7 players."
    );
    let ben = Screen::join(&mut table, "ada b’s");
    assert_eq!(ben.page(), "join");
    ben.send(&mut table, json!({ "type": "join", "name": "Ben" }));
    assert_eq!(ben.page(), "lobby");

    // Players can't use the host's controls, and a wrong key gets nothing.
    ben.send(&mut table, json!({ "type": "start" }));
    let fake = Screen::open(&mut table, "host", Some("wrong"));
    fake.send(&mut table, json!({ "type": "start" }));
    assert!(!table.is_playing());
    assert_eq!(fake.page(), "nothing");

    host.send(&mut table, json!({ "type": "start" }));
    let board = Screen::open(&mut table, "board", None);
    for screen in [&host, &ada, &ben, &board] {
        assert_eq!(screen.page(), "game");
    }
    assert_eq!(board.last("show")["host"], Value::Null);

    // The board and other players never see someone's hand.
    let hand = &state(&table)["hands"]["p1"];
    let ada_html = ada.last("show")["game"]["html"].to_string();
    for card in hand.as_array().unwrap() {
        let id = format!("card-{}", card["id"].as_str().unwrap());
        assert!(ada_html.contains(&id));
        for other in [&host, &ben, &board] {
            assert!(!other.last("show")["game"]["html"].to_string().contains(&id));
        }
    }
}

#[test]
fn moves() {
    let (_folder, game) = small_game(COUNTER);
    let mut table = Table::new(game, options(None)).unwrap();
    let host = Screen::host(&mut table);
    let ada = Screen::join(&mut table, "Ada");
    let ben = Screen::join(&mut table, "Ben");
    host.send(&mut table, json!({ "type": "start" }));
    let first = ada.last("show")["game"]["screen"].as_u64().unwrap();

    // A second tap on the same screen does nothing.
    ada.make_move(&mut table, first, "add", "<i>&x");
    ada.make_move(&mut table, first, "add", "");
    assert_eq!(state(&table)["n"], 1);
    assert_eq!(
        state(&table)["log"][0],
        json!({ "player": "p1", "name": "add", "value": "ix" })
    );

    // Someone who is a screen behind is still heard.
    ben.make_move(&mut table, first, "add", "");
    assert_eq!(state(&table)["n"], 2);

    // Refusals and crashes leave the state alone and can be followed by
    // another move from the same screen.
    let now = ada.last("show")["game"]["screen"].as_u64().unwrap();
    ada.make_move(&mut table, now, "no", "");
    assert_eq!(ada.last("notice")["text"], "No.");
    assert_eq!(ben.last("notice"), Value::Null);
    for name in ["mutate", "crash", "bad view"] {
        ada.make_move(&mut table, now, name, "");
        assert_eq!(state(&table)["n"], 2, "{name}");
    }
    assert!(
        host.last("show")["host"]["problem"]
            .as_str()
            .unwrap()
            .contains("can't draw")
    );
    ada.make_move(&mut table, now, "add", "");
    assert_eq!(state(&table)["n"], 3);
    assert_eq!(host.last("show")["host"]["problem"], Value::Null);

    // Taps from before a new game, or from the future, don't count.
    host.send(&mut table, json!({ "type": "start" }));
    ben.make_move(&mut table, now, "add", "");
    ben.make_move(&mut table, now + 100, "add", "");
    assert_eq!(state(&table)["n"], 0);
}

#[test]
fn coming_back_and_taking_over_a_seat() {
    let mut table = Table::new(crazy_eights(), options(None)).unwrap();
    let host = Screen::host(&mut table);
    let ada = Screen::join(&mut table, "Ada");
    let _ben = Screen::join(&mut table, "Ben");
    host.send(&mut table, json!({ "type": "start" }));
    let key = ada.last("seat")["key"].as_str().unwrap().to_string();

    table.disconnect(ada.id);
    let players = &host.last("show")["lobby"]["players"];
    assert_eq!(
        (&players[0]["online"], &players[1]["online"]),
        (&json!(false), &json!(true))
    );
    let ada = Screen::open(&mut table, "player", Some(&key));
    assert_eq!(ada.page(), "game");

    let phone = Screen::open(&mut table, "player", None);
    assert_eq!(phone.page(), "claim");
    phone.send(&mut table, json!({ "type": "claim", "seat": "p1" }));
    assert_eq!(phone.page(), "claim");
    let claim = host.last("show")["host"]["claims"][0]["claim"].clone();
    phone.send(
        &mut table,
        json!({ "type": "answer_claim", "claim": claim, "allow": true }),
    );
    assert_eq!(phone.page(), "claim", "only the host can answer");
    host.send(
        &mut table,
        json!({ "type": "answer_claim", "claim": claim, "allow": true }),
    );
    assert_eq!(phone.page(), "game");
    assert_eq!(ada.page(), "claim");
    let old = Screen::open(&mut table, "player", Some(&key));
    assert_eq!(old.page(), "claim", "the old key no longer works");
}

/// Plays with whichever buttons the views offer until the game is over.
fn play_to_the_end(table: &mut Table, players: &[Screen], stop_after: usize) {
    for _ in 0..stop_after {
        if !state(table)["winner"].is_null() {
            return;
        }
        let mut moved = false;
        for player in players {
            let play = table.play.as_ref().unwrap();
            let seat = table.connections[&player.id].seat.clone().unwrap();
            let html = play.views.players[&seat].clone();
            let offered = html.split("data-move=\"").skip(1).find_map(|rest| {
                let (name, rest) = rest.split_once('"')?;
                let value = rest.split_once("data-value=\"")?.1.split_once('"')?;
                let enabled = !value.1.split('>').next()?.contains("disabled");
                enabled.then(|| (name.to_string(), value.0.to_string()))
            });
            if let Some((name, value)) = offered {
                let before = table.screen;
                player.make_move(table, before, &name, &value);
                assert_eq!(
                    table.screen,
                    before + 1,
                    "{name} {value} was offered but refused"
                );
                moved = true;
                break;
            }
        }
        assert!(moved, "nobody can move");
    }
}

#[test]
fn whole_games_save_resume_and_replay() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("game.save");
    let mut table = Table::new(crazy_eights(), options(Some(path.clone()))).unwrap();
    let host = Screen::host(&mut table);
    let players: Vec<_> = ["Ada", "Ben", "Cleo"]
        .map(|n| Screen::join(&mut table, n))
        .into();
    let keys: Vec<String> = players
        .iter()
        .map(|p| p.last("seat")["key"].as_str().unwrap().to_string())
        .collect();
    host.send(&mut table, json!({ "type": "start" }));
    play_to_the_end(&mut table, &players, 5);
    let (before, screen) = (state(&table), table.screen);
    drop(table);

    // A restarted server carries on where it was.
    let mut table = Table::new(crazy_eights(), options(Some(path.clone()))).unwrap();
    assert_eq!((state(&table), table.screen), (before, screen));
    let players: Vec<_> = keys
        .iter()
        .map(|key| Screen::open(&mut table, "player", Some(key)))
        .collect();
    play_to_the_end(&mut table, &players, 2000);
    let end = state(&table);
    assert!(!end["winner"].is_null());
    let cards = end["pile"].as_array().unwrap().len()
        + end["discard"].as_array().unwrap().len()
        + end["hands"]
            .as_object()
            .unwrap()
            .values()
            .map(|h| h.as_array().unwrap().len())
            .sum::<usize>();
    assert_eq!(cards, 52);

    // The seed and the moves alone lead to the same end.
    let save = Save::read(&path).unwrap().unwrap();
    let mut replayed = first_state(&table.sandbox, &table.players_json(), &save.seed).unwrap();
    for (i, made) in save.moves.iter().enumerate() {
        match next_state(&table.sandbox, &replayed, made, &save.seed, i as u64 + 1).unwrap() {
            Next::State(next) => replayed = next,
            Next::Refused(why) => panic!("{why}"),
        }
    }
    assert_eq!(replayed, save.state.get());

    // A save doesn't open with a game that has changed.
    let mut changed = crazy_eights();
    changed.id = "other".into();
    assert!(Table::new(changed, options(Some(path.clone()))).is_err());

    // Going back to the lobby gives the game up.
    let host = Screen::host(&mut table);
    host.send(&mut table, json!({ "type": "back_to_lobby" }));
    assert!(!path.exists());
}

#[test]
fn reloading_keeps_the_game_going() {
    let (_folder, game) = small_game(COUNTER);
    let mut table = Table::new(
        game.clone(),
        TableOptions {
            dev_players: Some(2),
            ..options(None)
        },
    )
    .unwrap();
    let key = table.seats[0].key.clone();
    let ada = Screen::open(&mut table, "player", Some(&key));
    ada.make_move(&mut table, 1, "add", "");

    table.reload(Err("game.js is missing".into()));
    assert_eq!(table.problem.as_deref(), Some("game.js is missing"));
    let mut changed = game;
    changed.rules = COUNTER.replace("<p>", "<h1>");
    table.reload(Ok(changed));
    assert_eq!(table.problem, None);
    assert_eq!(ada.last("show")["game"]["html"], "<h1>1</p>");
}

#[test]
fn game_files_hold_the_same_game_as_their_folder() {
    let game = crazy_eights();
    let bytes = game.pack().unwrap();
    assert_eq!(bytes, game.pack().unwrap());
    let packed = Game::from_bytes(&bytes).unwrap();
    assert_eq!(packed.id, game.id);
    assert!(packed.public_file("style.css").is_some());
    assert!(packed.public_file("game.js").is_none());
    try_out(&packed).unwrap();
    assert!(Game::from_bytes(b"not a zip").is_err());
}
