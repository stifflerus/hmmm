//! Runs game code so that every call is a pure function of its arguments.
//!
//! Each call gets a brand new QuickJS runtime. State goes in as JSON text and
//! comes out as JSON text, so nothing game code does to the values it receives
//! can reach the engine's copy, and nothing can be left over for the next call.

use std::fmt;
use std::time::{Duration, Instant};

use rquickjs::context::intrinsic;
use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Runtime, Value,
};

use crate::random::Random;

/// The language features games can use. `Date`, `Performance` and `WeakRef` are
/// left out on purpose: their results depend on when the code runs.
type Language = (
    intrinsic::Eval,
    intrinsic::RegExpCompiler,
    intrinsic::RegExp,
    intrinsic::Json,
    intrinsic::Proxy,
    intrinsic::MapSet,
    intrinsic::TypedArrays,
    intrinsic::Promise,
);

const PRELUDE: &str = include_str!("prelude.js");

/// How much one call into a game may use.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub time: Duration,
    pub memory: usize,
    pub stack: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(1),
            memory: 64 * 1024 * 1024,
            stack: 512 * 1024,
        }
    }
}

/// Why a call into a game failed. The text is meant for the game's author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameError(pub String);

impl fmt::Display for GameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GameError {}

/// A game's rules, ready to be called.
#[derive(Clone, Debug)]
pub struct Sandbox {
    pub source: String,
    pub limits: Limits,
    /// Freeze arguments, so that game code changing its state is an error
    /// instead of being silently harmless. Meant for development.
    pub freeze: bool,
}

impl Sandbox {
    /// Checks that the rules load and export the three functions.
    pub fn check(&self) -> Result<(), GameError> {
        self.run("load", Random::from_seed([0; 32]), |ctx, game| {
            for name in ["setup", "update", "view"] {
                if game.get::<_, Function>(name).is_err() {
                    return Err(rquickjs::Exception::throw_type(
                        ctx,
                        &format!("game.js must export a function named {name}"),
                    ));
                }
            }
            Ok(String::new())
        })
        .map(drop)
    }

    /// Calls one exported function. `args` is a JSON array, and so is the text
    /// of the value returned.
    pub fn call(&self, function: &str, args: &str, random: Random) -> Result<String, GameError> {
        self.run(function, random, |ctx, game| {
            let call: Function = ctx.eval(PRELUDE)?;
            let target: Value = game.get(function)?;
            call.call((target, function, args, self.freeze))
        })
    }

    fn run<F>(&self, what: &str, mut random: Random, body: F) -> Result<String, GameError>
    where
        F: for<'js> FnOnce(&Ctx<'js>, Object<'js>) -> rquickjs::Result<String>,
    {
        let internal = |e: rquickjs::Error| GameError(format!("could not start JavaScript: {e}"));
        let runtime = Runtime::new().map_err(internal)?;
        runtime.set_memory_limit(self.limits.memory);
        runtime.set_max_stack_size(self.limits.stack);
        let started = Instant::now();
        let limit = self.limits.time;
        runtime.set_interrupt_handler(Some(Box::new(move || started.elapsed() > limit)));
        let context = Context::custom::<Language>(&runtime).map_err(internal)?;

        context.with(|ctx| {
            let result = (|| {
                let math: Object = ctx.globals().get("Math")?;
                math.set(
                    "random",
                    Function::new(
                        ctx.clone(),
                        rquickjs::function::MutFn::new(move || random.next_f64()),
                    )?,
                )?;
                let (module, loaded) =
                    Module::declare(ctx.clone(), "game.js", self.source.as_str())?.eval()?;
                // A module that waits for something never finishes loading.
                match loaded.result::<Value>() {
                    Some(outcome) => outcome?,
                    None => {
                        return Err(rquickjs::Exception::throw_type(
                            &ctx,
                            "game.js must not use await at the top level",
                        ));
                    }
                };
                body(&ctx, module.namespace()?)
            })();
            result.catch(&ctx).map_err(|error| {
                if started.elapsed() > limit {
                    GameError(format!("{what} took longer than {limit:?}"))
                } else {
                    GameError(format!("{what} failed: {}", describe(&error)))
                }
            })
        })
    }
}

fn describe(error: &CaughtError) -> String {
    match error {
        CaughtError::Exception(e) => {
            // Running out of memory can leave an exception with nothing in it.
            let message = e.message().unwrap_or_else(|| "unknown error".into());
            let stack = e.stack().unwrap_or_default();
            format!("{message}\n{stack}").trim_end().to_string()
        }
        CaughtError::Value(v) => match v.as_string().and_then(|s| s.to_string().ok()) {
            Some(text) => text,
            None => format!("threw {v:?}"),
        },
        CaughtError::Error(e) => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(source: &str) -> Sandbox {
        Sandbox {
            source: source.into(),
            limits: Limits {
                time: Duration::from_millis(200),
                ..Limits::default()
            },
            freeze: false,
        }
    }

    fn call(source: &str, args: &str) -> Result<String, String> {
        sandbox(source)
            .call("f", args, Random::from_seed([7; 32]))
            .map_err(|e| e.0)
    }

    #[test]
    fn has_no_clocks_and_no_way_out() {
        let found = call(
            "export const f = () => Object.getOwnPropertyNames(globalThis).sort()",
            "[]",
        )
        .unwrap();
        let found: Vec<String> = serde_json::from_str(&found).unwrap();
        // Everything a game can reach. Look closely before adding to this list:
        // nothing here may have side effects or give a different answer later.
        let allowed = "AggregateError Array ArrayBuffer AsyncDisposableStack Atomics BigInt BigInt64Array \
            BigUint64Array Boolean DataView DisposableStack Error EvalError Float16Array Float32Array \
            Float64Array Function Infinity Int16Array Int32Array Int8Array InternalError Iterator \
            JSON Map Math NaN Number Object Promise Proxy RangeError ReferenceError Reflect RegExp \
            Set SharedArrayBuffer String SuppressedError Symbol SyntaxError TypeError URIError Uint16Array \
            Uint32Array Uint8Array Uint8ClampedArray WeakMap WeakSet decodeURI decodeURIComponent \
            encodeURI encodeURIComponent escape eval globalThis isFinite isNaN parseFloat parseInt \
            queueMicrotask undefined unescape";
        let allowed: Vec<&str> = allowed.split_whitespace().collect();
        let extra: Vec<_> = found
            .iter()
            .filter(|n| !allowed.contains(&n.as_str()))
            .collect();
        assert!(extra.is_empty(), "unexpected globals: {extra:?}");
    }

    #[test]
    fn nothing_is_left_over_between_calls() {
        let s = sandbox(
            "let n = 0; export const f = () => { globalThis.m = (globalThis.m ?? 0) + 1; return [++n, m]; }",
        );
        for _ in 0..2 {
            assert_eq!(
                s.call("f", "[]", Random::from_seed([0; 32])).unwrap(),
                "[1,1]"
            );
        }
    }

    #[test]
    fn randomness_repeats_with_the_same_seed() {
        let s = sandbox("export const f = () => [Math.random(), Math.random()]");
        let run = |seed| s.call("f", "[]", Random::for_step(&seed, 0)).unwrap();
        assert_eq!(run([1; 32]), run([1; 32]));
        assert_ne!(run([1; 32]), run([2; 32]));
        let numbers: Vec<f64> = serde_json::from_str(&run([1; 32])).unwrap();
        assert_ne!(numbers[0], numbers[1]);
        assert!(numbers.iter().all(|n| (0.0..1.0).contains(n)));
    }

    #[test]
    fn stops_runaway_code() {
        let slow = call("export const f = () => { for (;;) {} }", "[]").unwrap_err();
        assert!(slow.contains("took longer"), "{slow}");
        // Catching the interruption doesn't help.
        let stubborn = "export const f = () => { for (;;) try { for (;;) {} } catch {} }";
        assert!(call(stubborn, "[]").is_err());
        let deep = call("export const f = () => f() + 1", "[]").unwrap_err();
        assert!(deep.contains("stack"), "{deep}");

        let mut s = sandbox(
            "export const f = () => { const a = []; for (;;) a.push('x'.repeat(1e6) + a.length); }",
        );
        s.limits.memory = 16 * 1024 * 1024;
        s.limits.time = Duration::from_secs(20);
        assert!(s.call("f", "[]", Random::from_seed([0; 32])).is_err());
    }

    #[test]
    fn refuses_results_that_json_would_change() {
        for (value, complaint) in [
            ("{ a: { b: new Map() } }", "the result of f.a.b is a Map"),
            ("[NaN]", "the result of f[0] is NaN"),
            ("[undefined]", "is undefined"),
            ("[() => 1]", "is a function"),
            ("Promise.resolve(1)", "is a Promise"),
            ("undefined", "is undefined"),
            ("10n", "is a bigint"),
        ] {
            let error = call(&format!("export const f = () => ({value})"), "[]").unwrap_err();
            assert!(error.contains(complaint), "{value}: {error}");
        }
        assert_eq!(
            call("export const f = () => ({ a: undefined, b: null })", "[]").unwrap(),
            r#"{"b":null}"#
        );
        let looped = "export const f = () => { const a = {}; a.a = a; return a; }";
        assert!(call(looped, "[]").unwrap_err().contains("loop"));
    }

    #[test]
    fn freezing_reports_changed_state() {
        let mut s = sandbox("export const f = state => { state.a.push(1); return state; }");
        let run = |s: &Sandbox| s.call("f", r#"[{"a":[]}]"#, Random::from_seed([0; 32]));
        assert_eq!(run(&s).unwrap(), r#"{"a":[1]}"#);
        s.freeze = true;
        assert!(run(&s).is_err());
    }

    #[test]
    fn reports_where_a_game_failed() {
        let error = call("export const f = () => {\n  null.x;\n}", "[]").unwrap_err();
        assert!(error.contains("game.js:2"), "{error}");
        assert!(sandbox("export const setup = 1").check().is_err());
        assert!(sandbox("syntax error").check().is_err());
        assert!(sandbox("await new Promise(() => {})").check().is_err());
        assert!(sandbox("import x from 'fs'").check().is_err());
    }
}
