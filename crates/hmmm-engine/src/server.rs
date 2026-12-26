//! Serves the table to browsers over HTTP and WebSockets.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock, mpsc};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::game::Game;
use crate::random::new_key;
use crate::sandbox::Limits;
use crate::table::{ConnectionId, FromScreen, Table, TableOptions};

const PAGE: &str = include_str!("web/page.html");
const SCRIPT: &str = include_str!("web/hmmm.js");
const STYLE: &str = include_str!("web/hmmm.css");

const PING_EVERY: Duration = Duration::from_secs(15);
const SILENT_FOR: Duration = Duration::from_secs(40);
const SEND_WITHIN: Duration = Duration::from_secs(10);
const MAX_MESSAGE: usize = 32 * 1024;

pub struct Options {
    /// Where to listen. Port 0 picks a free one.
    pub listen: SocketAddr,
    /// The address other devices reach this one at, such as `192.168.1.20`.
    pub public_host: String,
    pub limits: Limits,
    /// Where to keep the game in progress. If the file exists, that game
    /// carries on.
    pub save: Option<PathBuf>,
    /// Development mode: starts at once with this many made-up players, shows
    /// all their screens to the host, and freezes the state given to the game.
    pub dev_players: Option<usize>,
    /// Receives problems worth showing to whoever runs the server.
    pub log: Box<dyn Fn(&str) + Send>,
}

/// A running server. Dropping it stops it.
pub struct Server {
    join_url: String,
    host_url: String,
    resumed: bool,
    commands: mpsc::Sender<Command>,
    files: Arc<RwLock<Arc<Game>>>,
    runtime: Option<tokio::runtime::Runtime>,
}

enum Command {
    Connect(
        tokio::sync::oneshot::Sender<ConnectionId>,
        tokio::sync::mpsc::UnboundedSender<String>,
    ),
    Receive(ConnectionId, FromScreen),
    Disconnect(ConnectionId),
    Reload(Box<Result<Game, String>>),
}

#[derive(Clone)]
struct Shared {
    commands: mpsc::Sender<Command>,
    files: Arc<RwLock<Arc<Game>>>,
    join_url: Arc<str>,
}

impl Server {
    /// Starts serving in the background and returns once it is reachable.
    pub fn start(game: Game, options: Options) -> Result<Self, String> {
        let listener = std::net::TcpListener::bind(options.listen)
            .map_err(|e| format!("can't listen on {}: {e}", options.listen))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let base = format!("http://{}:{port}/", options.public_host);
        let host_key = new_key();
        let host_url = format!("{base}host#{host_key}");

        let files = Arc::new(RwLock::new(Arc::new(game.clone())));
        let mut table = Table::new(
            game,
            TableOptions {
                limits: options.limits,
                save: options.save,
                dev_players: options.dev_players,
                join_url: base.clone(),
                host_key,
                log: options.log,
            },
        )?;
        let resumed = options.dev_players.is_none() && table.is_playing();

        // One thread owns the table and handles everything in order, so two
        // moves can never race. Game code also needs a stack of known size.
        let (commands, inbox) = mpsc::channel();
        std::thread::Builder::new()
            .name("hmmm-table".into())
            .stack_size(options.limits.stack + 2 * 1024 * 1024)
            .spawn(move || {
                for command in inbox {
                    match command {
                        Command::Connect(reply, outbox) => {
                            let id = table.connect(Box::new(move |text| {
                                let _ = outbox.send(text);
                            }));
                            let _ = reply.send(id);
                        }
                        Command::Receive(id, message) => table.receive(id, message),
                        Command::Disconnect(id) => table.disconnect(id),
                        Command::Reload(game) => table.reload(*game),
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        let shared = Shared {
            commands: commands.clone(),
            files: files.clone(),
            join_url: base.as_str().into(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let listener = {
            let _inside = runtime.enter();
            tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?
        };
        runtime.spawn(async move { axum::serve(listener, routes(shared)).await });

        Ok(Self {
            join_url: base,
            host_url,
            resumed,
            commands,
            files,
            runtime: Some(runtime),
        })
    }

    /// The address for players, which belongs in the QR code.
    pub fn join_url(&self) -> &str {
        &self.join_url
    }

    /// The address of the shared board with the host's controls. Keep it
    /// private: whoever has it controls the game.
    pub fn host_url(&self) -> &str {
        &self.host_url
    }

    /// Whether a saved game is being carried on.
    pub fn resumed(&self) -> bool {
        self.resumed
    }

    /// Switches to a changed version of the game, or shows why it won't load.
    pub fn reload(&self, game: Result<Game, String>) {
        if let Ok(game) = &game {
            *self.files.write().expect("never poisoned") = Arc::new(game.clone());
        }
        let _ = self.commands.send(Command::Reload(Box::new(game)));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

fn routes(shared: Shared) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/board", get(page))
        .route("/host", get(page))
        .route("/ws", get(socket))
        .route("/qr.svg", get(qr_code))
        .route(
            "/hmmm.js",
            get(|| async { file("hmmm.js", SCRIPT.as_bytes()) }),
        )
        .route(
            "/hmmm.css",
            get(|| async { file("hmmm.css", STYLE.as_bytes()) }),
        )
        .route(
            "/style.css",
            get(|state| game_file(state, Path("style.css".into()))),
        )
        .route(
            "/assets/{*path}",
            get(|state, Path(path): Path<String>| game_file(state, Path(format!("assets/{path}")))),
        )
        .with_state(shared)
}

/// The one page there is. Its script works out what to show from the address.
async fn page(headers: HeaderMap) -> Response {
    // Only the engine's script has the nonce, so nothing a game puts in its
    // HTML can run, not even a script among its own assets.
    let nonce = new_key();
    // Older Safari versions don't count WebSockets as part of 'self'.
    let socket = match host_of(&headers) {
        Some(host) => format!(" ws://{host}"),
        None => String::new(),
    };
    let policy = format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data:; font-src 'self'; media-src 'self'; connect-src 'self'{socket}; \
         frame-src 'self'; frame-ancestors 'self'; form-action 'none'; base-uri 'none'"
    );
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, policy.as_str()),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        PAGE.replace("NONCE", &nonce),
    )
        .into_response()
}

fn host_of(headers: &HeaderMap) -> Option<&str> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .then_some(host)
}

async fn qr_code(State(shared): State<Shared>) -> Response {
    let code =
        qrcode::QrCode::new(shared.join_url.as_bytes()).expect("an address fits in a QR code");
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .build();
    file("qr.svg", svg.as_bytes())
}

async fn game_file(State(shared): State<Shared>, Path(name): Path<String>) -> Response {
    let game = shared.files.read().expect("never poisoned").clone();
    match game.public_file(&name) {
        Some(bytes) => file(&name, bytes),
        // A game without a stylesheet is fine.
        None if name == "style.css" => file(&name, b""),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn file(name: &str, bytes: &[u8]) -> Response {
    let extension = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = match extension.as_str() {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            // An SVG opened directly is a page of its own and could hold scripts.
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
            ),
        ],
        bytes.to_vec(),
    )
        .into_response()
}

async fn socket(
    State(shared): State<Shared>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Other websites open in someone's browser must not reach the game.
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let expected = host_of(&headers).map(|host| format!("http://{host}"));
    if origin.is_some() && origin != expected.as_deref() {
        return StatusCode::FORBIDDEN.into_response();
    }
    upgrade
        .max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| async move {
            let (outbox, inbox) = unbounded_channel();
            let (reply, id) = tokio::sync::oneshot::channel();
            let _ = shared.commands.send(Command::Connect(reply, outbox));
            if let Ok(id) = id.await {
                talk(socket, inbox, id, &shared.commands).await;
                let _ = shared.commands.send(Command::Disconnect(id));
            }
        })
}

/// Passes messages between one screen and the table until either goes away.
async fn talk(
    mut socket: WebSocket,
    mut inbox: UnboundedReceiver<String>,
    id: ConnectionId,
    commands: &mpsc::Sender<Command>,
) {
    let mut ping = tokio::time::interval(PING_EVERY);
    let mut last_heard = Instant::now();
    loop {
        let outgoing = tokio::select! {
            text = inbox.recv() => match text {
                Some(text) => Message::Text(text.into()),
                None => return,
            },
            message = socket.recv() => {
                let Some(Ok(message)) = message else { return };
                last_heard = Instant::now();
                if let Message::Text(text) = message
                    && let Ok(message) = serde_json::from_str(&text)
                {
                    let _ = commands.send(Command::Receive(id, message));
                }
                continue;
            }
            _ = ping.tick() => {
                // A phone that went to sleep doesn't say goodbye.
                if last_heard.elapsed() > SILENT_FOR {
                    return;
                }
                Message::Ping(Default::default())
            }
        };
        match tokio::time::timeout(SEND_WITHIN, socket.send(outgoing)).await {
            Ok(Ok(())) => {}
            _ => return,
        }
    }
}
