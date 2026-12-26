//! Hmmm runs turn-based board games and serves them to browsers on the local
//! network. A game is a starting state and two pure functions, `update` and
//! `view`, written in JavaScript. See the repository's README for the contract.
//!
//! This crate is the portable core. A host program loads a [`Game`], starts a
//! [`Server`] and shows people the address to join.

mod game;
mod random;
mod sandbox;
mod save;
mod server;
mod table;

pub use game::{ENGINE_VERSION, Game, Manifest, PlayerCount};
pub use sandbox::{GameError, Limits};
pub use server::{Options, Server};
pub use table::try_out;
