//! Repeatable randomness. The same seed and the same step always give the same
//! numbers, which is what makes saved games replayable.

use sha2::{Digest, Sha256};

pub type Seed = [u8; 32];

/// The xoshiro256** generator, which backs `Math.random` in game code.
#[derive(Clone, Debug)]
pub struct Random([u64; 4]);

impl Random {
    pub fn from_seed(seed: Seed) -> Self {
        let mut words = [0u64; 4];
        for (word, bytes) in words.iter_mut().zip(seed.as_chunks().0) {
            *word = u64::from_le_bytes(*bytes);
        }
        // An all-zero state would only ever produce zeros.
        if words == [0; 4] {
            words[0] = 1;
        }
        Self(words)
    }

    /// The generator for one step of a game. Each step gets its own numbers, so
    /// a refused move doesn't change what happens next.
    pub fn for_step(seed: &Seed, step: u64) -> Self {
        let mut hash = Sha256::new();
        hash.update(seed);
        hash.update(step.to_le_bytes());
        Self::from_seed(hash.finalize().into())
    }

    fn next_u64(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// A number from 0 up to but not including 1, like `Math.random`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn secret<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    bytes
}

pub fn new_seed() -> Seed {
    secret()
}

/// An unguessable text key, for holding a seat or controlling the game.
pub fn new_key() -> String {
    to_hex(&secret::<16>())
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
