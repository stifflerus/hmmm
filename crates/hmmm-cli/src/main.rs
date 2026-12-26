//! The `hmmm` command: play a game, develop one, or pack one into a file.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use clap::{Parser, Subcommand};
use hmmm_engine::{Game, Limits, Options, Server, try_out};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;

#[derive(Parser)]
#[command(version, about = "Play turn-based board games on your local network")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve a game for people on your network to join
    Play {
        /// A .hmmm game file, or a folder with a game in it
        game: PathBuf,
        #[arg(long, default_value_t = 4040)]
        port: u16,
        /// The address other devices should use, if the guess is wrong
        #[arg(long)]
        address: Option<IpAddr>,
        /// Where to keep the game in progress [default: next to the game]
        #[arg(long)]
        save: Option<PathBuf>,
        /// Throw away the saved game and start a new one
        #[arg(long)]
        new: bool,
    },
    /// Work on a game: reloads on every change and shows every player's screen
    Dev {
        /// The folder with the game in it
        game: PathBuf,
        #[arg(long, default_value_t = 4041)]
        port: u16,
        /// How many players to make up
        #[arg(long, default_value_t = 2)]
        players: usize,
    },
    /// Check a game and pack it into one file
    Pack {
        /// The folder with the game in it
        game: PathBuf,
        /// The file to write [default: the folder's name with .hmmm]
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Play {
            game,
            port,
            address,
            save,
            new,
        } => play(&game, port, address, save, new),
        Command::Dev {
            game,
            port,
            players,
        } => dev(&game, port, players),
        Command::Pack { game, output } => pack(&game, output),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn log(problem: &str) {
    eprintln!("Problem: {problem}");
}

fn play(
    path: &Path,
    port: u16,
    address: Option<IpAddr>,
    save: Option<PathBuf>,
    new: bool,
) -> Result<(), String> {
    let game = Game::load(path)?;
    let name = game.manifest.name.clone();
    let save = match save {
        Some(save) => save,
        None => beside(path, "hmmm-save")?,
    };
    if new && save.exists() {
        std::fs::remove_file(&save).map_err(|e| format!("{}: {e}", save.display()))?;
    }
    let address = match address.or_else(local_address) {
        Some(address) => address,
        None => return Err("no network found. Connect to Wi-Fi, or pass --address.".into()),
    };
    let server = Server::start(
        game,
        Options {
            listen: SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
            public_host: address.to_string(),
            limits: Limits::default(),
            save: Some(save.clone()),
            dev_players: None,
            log: Box::new(log),
        },
    )
    .map_err(|e| {
        if save.exists() {
            format!(
                "{e}\nThe saved game is in {}. Use --new to throw it away.",
                save.display()
            )
        } else {
            e
        }
    })?;

    let code = QrCode::new(server.join_url()).map_err(|e| e.to_string())?;
    // Black on white whatever the terminal's colors are, because many phones
    // can't read an inverted code.
    for line in code.render::<Dense1x2>().build().lines() {
        println!("\x1b[30;107m{line}\x1b[0m");
    }
    println!(
        "Scan the code to join {name}, or open {}",
        server.join_url()
    );
    println!();
    println!("Open the shared board and the host's controls here:");
    println!("  {}", server.host_url());
    println!("Keep that address to yourself. Whoever has it controls the game.");
    println!();
    if server.resumed() {
        println!("Carrying on with the saved game. Use --new to start over.");
    }
    println!("If phones can't connect, check that they are on the same Wi-Fi, that this");
    println!("computer's firewall allows port {port}, and that the Wi-Fi isn't a guest network.");
    println!("Press Ctrl+C to stop.");
    loop {
        std::thread::park();
    }
}

fn dev(path: &Path, port: u16, players: usize) -> Result<(), String> {
    let server = Server::start(
        Game::load(path)?,
        Options {
            // Every seat is open to whoever connects, so stay off the network.
            listen: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            public_host: "localhost".into(),
            limits: Limits::default(),
            save: None,
            dev_players: Some(players),
            log: Box::new(log),
        },
    )?;
    println!("Open this to see every screen. It updates when you save a change.");
    println!("  {}", server.host_url());
    let mut seen = newest_change(path);
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let now = newest_change(path);
        if now != seen {
            seen = now;
            server.reload(Game::load(path));
        }
    }
}

fn pack(path: &Path, output: Option<PathBuf>) -> Result<(), String> {
    let game = Game::load(path)?;
    try_out(&game)?;
    let output = match output {
        Some(output) => output,
        None => beside(path, "hmmm")?,
    };
    let bytes = game.pack()?;
    std::fs::write(&output, &bytes).map_err(|e| format!("{}: {e}", output.display()))?;
    println!(
        "Packed {} {} into {} ({} KB)",
        game.manifest.name,
        game.manifest.version,
        output.display(),
        bytes.len().div_ceil(1024)
    );
    Ok(())
}

/// The path next to a game file or folder, with another extension.
fn beside(path: &Path, extension: &str) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.with_extension(extension))
}

/// A fingerprint of the times and sizes of everything in the game's folder.
fn newest_change(path: &Path) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
    let mut found = Vec::new();
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(info) = entry.metadata() else { continue };
            if info.is_dir()
                && (entry.file_name() == "assets" || entry.path().starts_with(path.join("assets")))
            {
                folders.push(entry.path());
            } else if info.is_file() {
                found.push((entry.path(), info.modified().ok(), info.len()));
            }
        }
    }
    found.sort();
    found
}

/// This computer's address on the local network.
fn local_address() -> Option<IpAddr> {
    // Asking which address would be used to reach the outside picks the right
    // network card. Nothing is sent.
    let outward = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
            socket.local_addr()
        })
        .ok()
        .map(|a| a.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified());
    // Without a route to the outside, such as when this computer is the
    // hotspot, take the first private address instead.
    outward.or_else(|| {
        if_addrs::get_if_addrs()
            .ok()?
            .into_iter()
            .map(|i| i.ip())
            .find(|ip| match ip {
                IpAddr::V4(ip) => ip.is_private(),
                IpAddr::V6(_) => false,
            })
    })
}
