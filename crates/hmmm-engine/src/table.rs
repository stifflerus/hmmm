//! The table: who is seated, the game being played, and what every connected
//! screen shows. It knows nothing about networking. Messages come in, and
//! after each one every screen is brought up to date.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::game::Game;
use crate::random::{Random, Seed, new_key, new_seed};
use crate::sandbox::{GameError, Limits, Sandbox};
use crate::save::{Move, Save, Seat};

const MAX_NAME: usize = 20;
const MAX_MOVE_NAME: usize = 100;
const MAX_MOVE_VALUE: usize = 4000;

pub type ConnectionId = u64;
/// Delivers one message to a screen.
pub type Outbox = Box<dyn Fn(String) + Send>;
pub type Log = Box<dyn Fn(&str) + Send>;

pub struct TableOptions {
    pub limits: Limits,
    /// Where to keep the game in progress.
    pub save: Option<PathBuf>,
    /// Development mode, with this many made-up players.
    pub dev_players: Option<usize>,
    pub join_url: String,
    pub host_key: String,
    pub log: Log,
}

/// What a screen can send.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromScreen {
    /// The first message on every connection.
    Hello {
        role: Role,
        key: Option<String>,
    },
    Join {
        name: String,
    },
    /// Ask to take over a seat in a running game.
    Claim {
        seat: String,
    },
    Move {
        screen: u64,
        name: String,
        value: String,
    },
    /// Asks for a reply, to find out whether the connection still works.
    Ping,
    // The rest is only for the host.
    Start,
    BackToLobby,
    Remove {
        seat: String,
    },
    AnswerClaim {
        claim: ConnectionId,
        allow: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Player,
    Board,
    Host,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
// Built and sent on the spot, so its size doesn't matter.
#[allow(clippy::large_enum_variant)]
enum ToScreen<'a> {
    Show(Show<'a>),
    /// A short message for one person, such as why a move was refused.
    Notice {
        text: &'a str,
    },
    /// The key to a seat, for the browser to keep.
    Seat {
        key: &'a str,
    },
    Pong,
}

/// Everything one screen shows.
#[derive(Serialize)]
struct Show<'a> {
    page: Page,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    you: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lobby: Option<Lobby<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game: Option<GameScreen<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<HostPanel<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Page {
    Join,
    Lobby,
    Claim,
    Game,
    /// A shared screen while playing a game that has no shared board.
    NoBoard,
}

#[derive(Serialize)]
struct Lobby<'a> {
    players: Vec<SeatInfo<'a>>,
    min: usize,
    max: usize,
    /// The seat this screen has asked to take over.
    asked: Option<&'a str>,
}

#[derive(Serialize)]
struct SeatInfo<'a> {
    id: &'a str,
    name: &'a str,
    online: bool,
}

#[derive(Serialize)]
struct GameScreen<'a> {
    screen: u64,
    /// Changes whenever the game's files do.
    version: &'a str,
    /// Left out when it is the same as last time.
    #[serde(skip_serializing_if = "Option::is_none")]
    html: Option<&'a str>,
}

#[derive(Serialize)]
struct HostPanel<'a> {
    join_url: &'a str,
    playing: bool,
    claims: Vec<ClaimInfo<'a>>,
    problem: Option<&'a str>,
    /// Keys to every seat. Only in development mode.
    dev_seats: Vec<DevSeat<'a>>,
}

#[derive(Serialize)]
struct ClaimInfo<'a> {
    claim: ConnectionId,
    name: &'a str,
}

#[derive(Serialize)]
struct DevSeat<'a> {
    name: &'a str,
    key: &'a str,
}

struct Connection {
    outbox: Outbox,
    role: Option<Role>,
    seat: Option<String>,
    claim: Option<String>,
    last_sent: String,
    last_html: Option<String>,
}

impl Connection {
    fn send(&self, message: &ToScreen) {
        (self.outbox)(serde_json::to_string(message).expect("messages are plain data"));
    }
}

/// A game in progress.
struct Play {
    seed: Seed,
    view_seed: Seed,
    moves: Vec<Move>,
    /// The state as JSON. Game code only ever sees copies.
    state: String,
    /// The screen number at the start. Taps from before it belong to an
    /// earlier game.
    first_screen: u64,
    views: Views,
}

#[derive(Default)]
struct Views {
    players: BTreeMap<String, String>,
    board: Option<String>,
}

pub struct Table {
    game: Game,
    sandbox: Sandbox,
    options: TableOptions,
    seats: Vec<Seat>,
    next_seat: usize,
    play: Option<Play>,
    /// Goes up by one with every accepted move and every new game.
    screen: u64,
    problem: Option<String>,
    connections: HashMap<ConnectionId, Connection>,
    next_connection: ConnectionId,
}

impl Table {
    pub fn new(game: Game, options: TableOptions) -> Result<Self, String> {
        let sandbox = sandbox_for(&game, &options);
        sandbox.check().map_err(|e| e.to_string())?;
        let mut table = Self {
            sandbox,
            game,
            options,
            seats: Vec::new(),
            next_seat: 1,
            play: None,
            screen: 0,
            problem: None,
            connections: HashMap::new(),
            next_connection: 1,
        };
        if let Some(path) = table.options.save.clone()
            && let Some(save) = Save::read(&path)?
        {
            table.resume(save)?;
        }
        if let Some(count) = table.options.dev_players {
            let manifest = &table.game.manifest;
            for i in 0..count.clamp(manifest.players.min, manifest.players.max) {
                let name = ["Ada", "Ben", "Cleo", "Dev", "Eve", "Finn", "Gus", "Hana"]
                    .get(i)
                    .map_or(format!("Player {}", i + 1), |n| n.to_string());
                table.add_seat(name);
            }
            table.start();
        }
        Ok(table)
    }

    pub fn is_playing(&self) -> bool {
        self.play.is_some()
    }

    // ---- Connections ----

    pub fn connect(&mut self, outbox: Outbox) -> ConnectionId {
        let id = self.next_connection;
        self.next_connection += 1;
        self.connections.insert(
            id,
            Connection {
                outbox,
                role: None,
                seat: None,
                claim: None,
                last_sent: String::new(),
                last_html: None,
            },
        );
        id
    }

    pub fn disconnect(&mut self, id: ConnectionId) {
        self.connections.remove(&id);
        self.refresh();
    }

    pub fn receive(&mut self, id: ConnectionId, message: FromScreen) {
        let Some(connection) = self.connections.get_mut(&id) else {
            return;
        };
        let role = connection.role;
        match message {
            FromScreen::Hello { role, key } => {
                if role == Role::Host && key.as_ref() != Some(&self.options.host_key) {
                    connection.send(&ToScreen::Notice {
                        text: "This isn't the host's address. Copy the full one from where the server was started.",
                    });
                    return;
                }
                connection.role = Some(role);
                if role == Role::Player {
                    connection.seat = key.and_then(|key| {
                        self.seats
                            .iter()
                            .find(|s| s.key == key)
                            .map(|s| s.id.clone())
                    });
                }
            }
            FromScreen::Ping => connection.send(&ToScreen::Pong),
            FromScreen::Join { name } if role == Some(Role::Player) => self.join(id, &name),
            FromScreen::Claim { seat } if role == Some(Role::Player) => {
                if connection.seat.is_none()
                    && self.play.is_some()
                    && self.seats.iter().any(|s| s.id == seat)
                {
                    connection.claim = Some(seat);
                }
            }
            FromScreen::Move {
                screen,
                name,
                value,
            } if role == Some(Role::Player) => self.player_move(id, screen, &name, &value),
            FromScreen::Start if role == Some(Role::Host) => self.start(),
            FromScreen::BackToLobby if role == Some(Role::Host) => self.back_to_lobby(),
            FromScreen::Remove { seat } if role == Some(Role::Host) => self.remove(&seat),
            FromScreen::AnswerClaim { claim, allow } if role == Some(Role::Host) => {
                self.answer_claim(claim, allow)
            }
            _ => return,
        }
        self.refresh();
    }

    fn notify(&self, id: ConnectionId, text: &str) {
        if let Some(connection) = self.connections.get(&id) {
            connection.send(&ToScreen::Notice { text });
        }
    }

    fn notify_hosts(&self, text: &str) {
        for connection in self.connections.values() {
            if connection.role == Some(Role::Host) {
                connection.send(&ToScreen::Notice { text });
            }
        }
    }

    // ---- Seats ----

    fn add_seat(&mut self, name: String) -> usize {
        let id = format!("p{}", self.next_seat);
        self.next_seat += 1;
        self.seats.push(Seat {
            id,
            name,
            key: new_key(),
            moved_from: 0,
        });
        self.seats.len() - 1
    }

    fn join(&mut self, id: ConnectionId, name: &str) {
        if self.play.is_some() || self.connections[&id].seat.is_some() {
            return;
        }
        let name = clean_name(name);
        if name.is_empty() {
            return self.notify(id, "Type a name first.");
        }
        if self
            .seats
            .iter()
            .any(|s| s.name.to_lowercase() == name.to_lowercase())
        {
            return self.notify(id, "Someone already has that name.");
        }
        if self.seats.len() >= self.game.manifest.players.max {
            return self.notify(id, "The game is full.");
        }
        let index = self.add_seat(name);
        self.seat_connection(id, index);
    }

    fn seat_connection(&mut self, id: ConnectionId, index: usize) {
        let seat = &self.seats[index];
        if let Some(connection) = self.connections.get_mut(&id) {
            connection.seat = Some(seat.id.clone());
            connection.claim = None;
            connection.send(&ToScreen::Seat { key: &seat.key });
        }
    }

    fn unseat_connections(&mut self, seat: &str) {
        for connection in self.connections.values_mut() {
            if connection.seat.as_deref() == Some(seat) {
                connection.seat = None;
            }
        }
    }

    fn remove(&mut self, seat: &str) {
        // The seats of a running game are part of its state.
        if self.play.is_none() {
            self.seats.retain(|s| s.id != seat);
            self.unseat_connections(seat);
        }
    }

    fn answer_claim(&mut self, claim: ConnectionId, allow: bool) {
        let Some(connection) = self.connections.get_mut(&claim) else {
            return;
        };
        let Some(seat) = connection.claim.take() else {
            return;
        };
        let index = self.seats.iter().position(|s| s.id == seat);
        match index {
            Some(index) if allow => {
                // A new key locks out the device that had the seat before.
                self.seats[index].key = new_key();
                self.unseat_connections(&seat);
                self.seat_connection(claim, index);
                self.save();
            }
            _ => self.notify(claim, "The host said no."),
        }
    }

    // ---- Playing ----

    /// Starts a new game with the people who are seated.
    fn start(&mut self) {
        let count = self.seats.len();
        let limits = self.game.manifest.players;
        if count < limits.min || count > limits.max {
            return self.notify_hosts(&format!(
                "This game needs {} to {} players.",
                limits.min, limits.max
            ));
        }
        let seed = new_seed();
        let view_seed = new_seed();
        let players = self.players_json();
        let result = first_state(&self.sandbox, &players, &seed)
            .and_then(|state| Ok((self.views(&state, &view_seed, 0)?, state)));
        match result {
            Ok((views, state)) => {
                self.screen += 1;
                self.play = Some(Play {
                    seed,
                    view_seed,
                    moves: Vec::new(),
                    state,
                    first_screen: self.screen,
                    views,
                });
                for connection in self.connections.values_mut() {
                    connection.claim = None;
                }
                self.problem = None;
                self.save();
            }
            Err(error) => self.report(error.to_string()),
        }
    }

    fn back_to_lobby(&mut self) {
        if self.play.take().is_none() {
            return;
        }
        for connection in self.connections.values_mut() {
            connection.claim = None;
        }
        if let Some(path) = &self.options.save
            && let Err(e) = std::fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            (self.options.log)(&format!("could not remove {}: {e}", path.display()));
        }
    }

    fn player_move(&mut self, id: ConnectionId, screen: u64, name: &str, value: &str) {
        let Some(play) = &self.play else { return };
        let Some(seat_id) = self.connections[&id].seat.clone() else {
            return;
        };
        let Some(index) = self.seats.iter().position(|s| s.id == seat_id) else {
            return;
        };
        // A second tap on a screen that was already played from, or a tap from
        // before this game began.
        if screen < play.first_screen
            || screen > self.screen
            || screen <= self.seats[index].moved_from
            || name.len() > MAX_MOVE_NAME
            || value.len() > MAX_MOVE_VALUE
        {
            return;
        }
        let made = Move {
            player: seat_id,
            name: clean_text(name),
            value: clean_text(value),
        };
        let step = play.moves.len() as u64 + 1;
        let result =
            next_state(&self.sandbox, &play.state, &made, &play.seed, step).and_then(|next| {
                Ok(match next {
                    Next::Refused(why) => Err(why),
                    // Every view has to work before the move counts. Otherwise a
                    // crash would leave someone with no way to continue.
                    Next::State(state) => Ok((self.views(&state, &play.view_seed, step)?, state)),
                })
            });
        match result {
            Ok(Ok((views, state))) => {
                let play = self.play.as_mut().expect("checked above");
                play.state = state;
                play.views = views;
                play.moves.push(made);
                self.seats[index].moved_from = screen;
                self.screen += 1;
                self.problem = None;
                self.save();
            }
            Ok(Err(why)) => self.notify(id, &why),
            Err(error) => {
                self.notify(id, "The game has a bug, so that move didn't count.");
                self.report(format!("move {made:?}: {error}"));
            }
        }
    }

    fn views(&self, state: &str, seed: &Seed, step: u64) -> Result<Views, GameError> {
        let view = |viewer: serde_json::Value| -> Result<String, GameError> {
            let html = self.sandbox.call(
                "view",
                &format!("[{state},{viewer}]"),
                Random::for_step(seed, step),
            )?;
            serde_json::from_str(&html)
                .map_err(|_| GameError("view must return a string of HTML".into()))
        };
        let mut views = Views::default();
        for seat in &self.seats {
            let viewer = serde_json::json!({ "kind": "player", "id": seat.id, "name": seat.name });
            views.players.insert(seat.id.clone(), view(viewer)?);
        }
        if self.game.manifest.board {
            views.board = Some(view(serde_json::json!({ "kind": "board" }))?);
        }
        Ok(views)
    }

    fn players_json(&self) -> String {
        let players: Vec<_> = self
            .seats
            .iter()
            .map(|s| serde_json::json!({ "id": s.id, "name": s.name }))
            .collect();
        serde_json::Value::from(players).to_string()
    }

    fn report(&mut self, problem: String) {
        (self.options.log)(&problem);
        self.problem = Some(problem);
    }

    // ---- Development ----

    /// Switches to a changed version of the game and keeps playing from the
    /// current state.
    pub fn reload(&mut self, game: Result<Game, String>) {
        let result = game.and_then(|game| {
            let sandbox = sandbox_for(&game, &self.options);
            sandbox.check().map_err(|e| e.to_string())?;
            Ok((game, sandbox))
        });
        match result {
            Ok((game, sandbox)) => {
                self.game = game;
                self.sandbox = sandbox;
                self.problem = None;
                match self.play.take() {
                    Some(mut play) => {
                        match self.views(&play.state, &play.view_seed, play.moves.len() as u64) {
                            Ok(views) => play.views = views,
                            Err(error) => self.report(error.to_string()),
                        }
                        self.play = Some(play);
                    }
                    None => self.start(),
                }
            }
            Err(error) => self.report(error),
        }
        self.refresh();
    }

    // ---- Saving ----

    fn save(&mut self) {
        let (Some(path), Some(play)) = (&self.options.save, &self.play) else {
            return;
        };
        let save = Save {
            format: Save::FORMAT,
            game: self.game.id.clone(),
            game_name: self.game.manifest.name.clone(),
            game_version: self.game.manifest.version.clone(),
            seed: play.seed,
            view_seed: play.view_seed,
            screen: self.screen,
            seats: self.seats.clone(),
            moves: play.moves.clone(),
            state: RawValue::from_string(play.state.clone()).expect("the state is JSON"),
        };
        if let Err(e) = save.write(path) {
            (self.options.log)(&e);
            self.notify_hosts(&format!("Warning: {e}"));
        }
    }

    fn resume(&mut self, save: Save) -> Result<(), String> {
        if save.game != self.game.id {
            return Err(format!(
                "the saved game was played with a different file ({} {})",
                save.game_name, save.game_version
            ));
        }
        self.seats = save.seats;
        self.screen = save.screen;
        self.next_seat = self
            .seats
            .iter()
            .filter_map(|s| s.id.strip_prefix('p')?.parse::<usize>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        let state = save.state.get().to_string();
        let step = save.moves.len() as u64;
        let views = self
            .views(&state, &save.view_seed, step)
            .map_err(|e| e.to_string())?;
        self.play = Some(Play {
            seed: save.seed,
            view_seed: save.view_seed,
            first_screen: save.screen - step,
            moves: save.moves,
            state,
            views,
        });
        Ok(())
    }

    // ---- Screens ----

    /// Works out what every screen should show, and sends it where it changed.
    fn refresh(&mut self) {
        let mut connections = std::mem::take(&mut self.connections);
        let online = |seat: &str| {
            connections
                .values()
                .any(|c| c.seat.as_deref() == Some(seat))
        };
        let online: Vec<bool> = self.seats.iter().map(|s| online(&s.id)).collect();
        let claims: Vec<(ConnectionId, String)> = connections
            .iter()
            .filter_map(|(id, c)| Some((*id, c.claim.clone()?)))
            .collect();

        for connection in connections.values_mut() {
            let Some(role) = connection.role else {
                continue;
            };
            let mut show = self.show(role, connection, &online, &claims);
            let html = show.game.as_mut().and_then(|game| game.html.take());
            let same_html = html == connection.last_html.as_deref();
            let rest = serde_json::to_string(&show).expect("messages are plain data");
            if same_html && rest == connection.last_sent {
                continue;
            }
            // The HTML is by far the biggest part, so it only goes out again
            // when it changed.
            if !same_html && let Some(game) = &mut show.game {
                game.html = html;
            }
            let message =
                serde_json::to_string(&ToScreen::Show(show)).expect("messages are plain data");
            let html = html.map(str::to_string);
            (connection.outbox)(message);
            connection.last_sent = rest;
            connection.last_html = html;
        }
        self.connections = connections;
    }

    fn show<'a>(
        &'a self,
        role: Role,
        connection: &'a Connection,
        online: &[bool],
        claims: &[(ConnectionId, String)],
    ) -> Show<'a> {
        let seat = self
            .seats
            .iter()
            .find(|s| connection.seat.as_ref() == Some(&s.id));
        let shared = role != Role::Player;
        let html = self.play.as_ref().and_then(|play| match seat {
            Some(seat) => play.views.players.get(&seat.id).map(String::as_str),
            None if shared => play.views.board.as_deref(),
            None => None,
        });
        let page = match (&self.play, seat, shared) {
            (Some(_), _, _) if html.is_some() => Page::Game,
            (Some(_), _, true) => Page::NoBoard,
            (Some(_), _, false) => Page::Claim,
            (None, None, false) => Page::Join,
            (None, _, _) => Page::Lobby,
        };
        Show {
            page,
            title: &self.game.manifest.name,
            you: seat.map(|s| s.name.as_str()),
            lobby: (page != Page::Game || role == Role::Host).then(|| Lobby {
                players: self
                    .seats
                    .iter()
                    .zip(online)
                    .map(|(s, online)| SeatInfo {
                        id: &s.id,
                        name: &s.name,
                        online: *online,
                    })
                    .collect(),
                min: self.game.manifest.players.min,
                max: self.game.manifest.players.max,
                asked: connection.claim.as_deref(),
            }),
            game: (page == Page::Game).then_some(GameScreen {
                screen: self.screen,
                version: &self.game.id,
                html,
            }),
            host: (role == Role::Host).then(|| HostPanel {
                join_url: &self.options.join_url,
                playing: self.play.is_some(),
                claims: claims
                    .iter()
                    .filter_map(|(claim, seat)| {
                        let seat = self.seats.iter().find(|s| s.id == *seat)?;
                        Some(ClaimInfo {
                            claim: *claim,
                            name: &seat.name,
                        })
                    })
                    .collect(),
                problem: self.problem.as_deref(),
                dev_seats: match self.options.dev_players {
                    Some(_) => self
                        .seats
                        .iter()
                        .map(|s| DevSeat {
                            name: &s.name,
                            key: &s.key,
                        })
                        .collect(),
                    None => Vec::new(),
                },
            }),
        }
    }
}

fn sandbox_for(game: &Game, options: &TableOptions) -> Sandbox {
    Sandbox {
        source: game.rules.clone(),
        limits: options.limits,
        freeze: options.dev_players.is_some(),
    }
}

enum Next {
    State(String),
    Refused(String),
}

fn first_state(sandbox: &Sandbox, players: &str, seed: &Seed) -> Result<String, GameError> {
    let state = sandbox.call("setup", &format!("[{players}]"), Random::for_step(seed, 0))?;
    expect_state("setup", state)
}

fn next_state(
    sandbox: &Sandbox,
    state: &str,
    made: &Move,
    seed: &Seed,
    step: u64,
) -> Result<Next, GameError> {
    let made = serde_json::to_string(made).expect("moves are plain data");
    let result = sandbox.call(
        "update",
        &format!("[{state},{made}]"),
        Random::for_step(seed, step),
    )?;
    match serde_json::from_str::<String>(&result) {
        Ok(why) => Ok(Next::Refused(why)),
        Err(_) => expect_state("update", result).map(Next::State),
    }
}

/// A string from `update` means a refusal, so a state has to be something else.
fn expect_state(function: &str, json: String) -> Result<String, GameError> {
    if json.starts_with(['{', '[']) {
        Ok(json)
    } else {
        Err(GameError(format!(
            "{function} must return the state as an object, not {json}"
        )))
    }
}

/// Starts a game with the fewest and the most players and draws every screen,
/// without serving anything. Catches most mistakes before a game is shared.
pub fn try_out(game: &Game) -> Result<(), String> {
    let players = game.manifest.players;
    for count in [players.min, players.max] {
        let table = Table::new(
            game.clone(),
            TableOptions {
                limits: Limits::default(),
                save: None,
                dev_players: Some(count),
                join_url: String::new(),
                host_key: String::new(),
                log: Box::new(|_| {}),
            },
        )?;
        if let Some(problem) = table.problem {
            return Err(format!("with {count} players: {problem}"));
        }
    }
    Ok(())
}

/// Characters that could turn text into HTML, or that can't be seen.
fn is_unsafe(c: char) -> bool {
    matches!(c, '<' | '>' | '&' | '"' | '\'' | '`')
        || c.is_control()
        || matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

fn clean_text(text: &str) -> String {
    text.chars().filter(|c| !is_unsafe(*c)).collect()
}

fn clean_name(name: &str) -> String {
    // Keep names like O'Brien, with an apostrophe that means nothing in HTML.
    let name = clean_text(&name.replace('\'', "’"));
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.chars()
        .take(MAX_NAME)
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[cfg(test)]
mod tests;
