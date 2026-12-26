// SPDX-License-Identifier: MIT
//
// Types for writing Hmmm games. They describe what the engine passes to a game
// and expects back, and contain no code. In plain JavaScript, use them with
// `/** @type {import("../../types/hmmm").Update<State>} */`.

export interface Player {
  /** Stays the same for the whole game. */
  id: string;
  /** Safe to put in HTML: the engine has removed < > & " ' and `. */
  name: string;
}

export type Viewer =
  | { kind: "player"; id: string; name: string }
  /** The shared board, if the manifest says `"board": true`. */
  | { kind: "board" };

export interface Move {
  /** The id of the player who made the move. The engine fills this in. */
  player: string;
  /** From `data-move`. Any phone can send anything, so check it. */
  name: string;
  /** From `data-value`, or "". The engine removes < > & " ' and `. */
  value: string;
}

/**
 * Returns the starting state: an object or array made only of plain objects,
 * arrays, strings, finite numbers, booleans and null.
 */
export type Setup<State extends object> = (players: Player[]) => State;

/**
 * Returns the state after a move, or a short message to refuse it. Only the
 * player who made the move sees the message.
 */
export type Update<State extends object> = (state: State, move: Move) => State | string;

/** Returns the HTML for one screen. */
export type View<State extends object> = (state: State, viewer: Viewer) => string;

/** The contents of manifest.json. */
export interface Manifest {
  /** The engine version the game was written for. */
  hmmm: 1;
  name: string;
  version: string;
  players: { min: number; max: number };
  /** Whether `view` also draws a shared board. False if left out. */
  board?: boolean;
}
