//! Checks that Rust with embedded QuickJS works on this device, and times it.
//! The same steps run from the command line (`main.rs`) and the Android app.

mod large_game;
mod sandbox;
mod template;

#[cfg(target_os = "android")]
mod android;

use sandbox::{call, call_timed, fresh_call, Code, Env};
use std::time::{Duration, Instant};
use template::Template;

const SMALL: &str = include_str!("../games/crazy-eights.js");
const PLAYERS: &str = r#"[{"id":"p1","name":"Ana"},{"id":"p2","name":"Ben"},{"id":"p3","name":"Cy"},{"id":"p4","name":"Di"},{"id":"p5","name":"Eve"}]"#;
const VIEWERS: [&str; 6] = [
    r#"{"kind":"player","id":"p1"}"#,
    r#"{"kind":"player","id":"p2"}"#,
    r#"{"kind":"player","id":"p3"}"#,
    r#"{"kind":"player","id":"p4"}"#,
    r#"{"kind":"player","id":"p5"}"#,
    r#"{"kind":"board"}"#,
];

type Step = fn() -> Result<String, String>;
const STEPS: [Step; 5] = [about, checks, same_everywhere, small_game, large_game];

/// Runs step `n` and returns its report, or `None` after the last step.
pub fn run_step(n: usize) -> Option<String> {
    let step = *STEPS.get(n)?;
    // A thread with a known stack size, because Android's defaults are small.
    let result = std::thread::Builder::new()
        .stack_size(sandbox::THREAD_STACK)
        .spawn(step)
        .map_err(|e| e.to_string())
        .and_then(|t| t.join().unwrap_or_else(|_| Err("the test panicked".into())));
    Some(result.unwrap_or_else(|e| format!("FAILED: {e}\n")))
}

fn about() -> Result<String, String> {
    Ok(format!(
        "Hmmm Android test\nBuilt for: {} {}, {}-bit\nCores: {}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        usize::BITS,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
    ))
}

// --- Does the sandbox hold? ---

fn checks() -> Result<String, String> {
    let run = |body: &str, limit_ms: u64| {
        let code = Code::Source(format!("export function test(state) {{ {body} }}"));
        let start = Instant::now();
        let result = Env::new(1, Duration::from_millis(limit_ms))
            .and_then(|env| env.with_game(&code, |ctx, m| call(ctx, m, "test", &["{\"n\":1}"])));
        (result, start.elapsed())
    };
    let mut out = String::from("\nSandbox checks\n");
    let mut line = |name: &str, ok: bool, detail: String| {
        let mark = if ok { "ok    " } else { "FAILED" };
        out.push_str(&format!("  {mark} {name}{detail}\n"));
    };

    let (r, _) = run(
        "return [typeof Date, typeof performance, typeof WeakRef, typeof FinalizationRegistry].join()",
        1000,
    );
    let gone = "undefined,undefined,undefined,undefined";
    line(
        "no clocks or memory signals",
        r.as_deref() == Ok(gone),
        String::new(),
    );

    let (r, t) = run("while (true) {}", 200);
    line(
        "endless loop is stopped",
        r.is_err() && t < Duration::from_secs(2),
        format!(" (200 ms limit, took {} ms)", t.as_millis()),
    );

    let (r, _) = run(
        "const a = []; while (true) a.push(new Array(1000).fill(1))",
        30_000,
    );
    let stopped = matches!(&r, Err(e) if !e.contains("interrupted"));
    line("memory limit holds", stopped, String::new());

    let (r, _) = run("const f = n => f(n + 1) + 1; return f(0)", 30_000);
    let stopped = matches!(&r, Err(e) if e.contains("stack"));
    line(
        "endless recursion is an error, not a crash",
        stopped,
        String::new(),
    );

    let (first, _) = run("globalThis.left = 1; state.n = 2; return state", 1000);
    let (second, _) = run("return [typeof left, state.n]", 1000);
    line(
        "nothing carries over to the next call",
        first.as_deref() == Ok("{\"n\":2}") && second.as_deref() == Ok("[\"undefined\",1]"),
        String::new(),
    );

    // The template has to come back clean, even after a call that went wrong.
    let source = "export function test(n) {
        const left = typeof globalThis.left; globalThis.left = 1; Array.prototype.at = null;
        if (n === 1) while (true) {}
        if (n === 2) { const a = []; while (true) a.push(new Array(1000).fill(1)); }
        if (n === 3) { const f = n => f(n + 1) + 1; f(0); }
        return left + Math.random(); }";
    let mut template = Template::new(&Code::Source(source.into()))?;
    let mut run = |n: &str| {
        template.reset(
            5,
            Duration::from_millis(if n == "1" { 100 } else { 30_000 }),
        );
        template.with_game(|ctx, game| call(ctx, game, "test", &[n]))
    };
    let first = run("0");
    let failed = ["1", "2", "3"].iter().all(|n| run(n).is_err());
    let clean = first.as_ref().is_ok_and(|t| t.starts_with("undefined")) && run("0") == first;
    line(
        "a reused template comes back clean",
        failed && clean,
        String::new(),
    );
    Ok(out)
}

// --- Do all devices compute the same game? ---

fn fnv(hash: u64, text: &str) -> u64 {
    text.bytes()
        .fold(hash, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Plays whole games of Crazy Eights with simulated players and hashes every
/// state and view. The hashes must match on every device.
fn same_everywhere() -> Result<String, String> {
    let code = Code::Source(SMALL.into()).compile()?;
    let mut template = Template::new(&code)?;
    let mut hash = 0xcbf2_9ce4_8422_2325;
    let mut moves = 0u64;
    for seed in 1..=3u64 {
        let mut state = fresh_call(&code, seed, "setup", &[PLAYERS])?;
        for turn in 0.. {
            if turn == 2000 {
                return Err("a simulated game did not finish".into());
            }
            // Press the first button that works on any player's screen.
            let mut pressed = None;
            for (p, viewer) in VIEWERS.iter().enumerate() {
                let html = fresh_call(&code, 1, "view", &[&state, viewer])?;
                hash = fnv(hash, &html);
                template.reset(1, Duration::from_secs(60));
                if template.with_game(|c, g| call(c, g, "view", &[&state, viewer]))? != html {
                    return Err("the template gave a different view".into());
                }
                if pressed.is_none() && p < 5 {
                    pressed = first_button(&html).map(|(name, value)| {
                        format!(
                            r#"{{"player":"p{}","name":"{name}","value":"{value}"}}"#,
                            p + 1
                        )
                    });
                }
            }
            let Some(mv) = pressed else { break };
            moves += 1;
            let seed = seed * 10_000 + turn;
            template.reset(seed, Duration::from_secs(60));
            let same = template.with_game(|c, g| call(c, g, "update", &[&state, &mv]))?;
            state = fresh_call(&code, seed, "update", &[&state, &mv])?;
            if same != state {
                return Err("the template gave a different state".into());
            }
            if !state.starts_with('{') {
                return Err(format!("an offered move was refused: {state}"));
            }
            hash = fnv(hash, &state);
        }
        if state.contains("\"winner\":null") {
            return Err("a simulated game got stuck".into());
        }
    }

    // Functions that JavaScript leaves to each system's math library.
    let math = "export function test() { const r = []; for (let i = 1; i < 2000; i++) { const x = i * 0.37;
        r.push(Math.sin(x), Math.cos(x), Math.tan(x), Math.exp(x / 50), Math.log(x), Math.pow(x, 1.7), Math.atan2(x, 3), Math.cbrt(x)); }
        return r.join() }";
    let text = fresh_call(&Code::Source(math.into()), 1, "test", &[])?;
    Ok(format!(
        "\nSame result everywhere\n  3 games of Crazy Eights, {moves} moves: {hash:016x}\n  sin, cos, exp, pow and similar: {:016x}\n",
        fnv(0xcbf2_9ce4_8422_2325, &text)
    ))
}

fn first_button(html: &str) -> Option<(&str, &str)> {
    html.split("<button").skip(1).find_map(|b| {
        let tag = b.split('>').next()?;
        if tag.contains("disabled") {
            return None;
        }
        let attr = |name: &str| tag.split(name).nth(1)?.split('"').nth(1);
        Some((attr("data-move=")?, attr("data-value=")?))
    })
}

// --- How fast is it? ---

/// Times `f` repeatedly for up to about 1.5 seconds.
fn time(mut f: impl FnMut() -> Result<(), String>) -> Result<String, String> {
    f()?; // warm up
    let begin = Instant::now();
    let mut times = Vec::new();
    while times.len() < 5 || (begin.elapsed() < Duration::from_millis(1500) && times.len() < 500) {
        let start = Instant::now();
        f()?;
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    Ok(format!("{:9.3} ms  (slow runs {:.3})", at(0.5), at(0.95)))
}

fn small_game() -> Result<String, String> {
    measure("Crazy Eights", Code::Source(SMALL.into()), |state| {
        let html = fresh_call(&Code::Source(SMALL.into()), 1, "view", &[state, VIEWERS[0]])?;
        let (name, value) = first_button(&html).ok_or("no move to make")?;
        Ok(format!(
            r#"{{"player":"p1","name":"{name}","value":"{value}"}}"#
        ))
    })
}

fn large_game() -> Result<String, String> {
    measure(
        "Made-up large game",
        Code::Source(large_game::source()),
        |_| Ok(r#"{"player":"p1","name":"claim","value":7}"#.into()),
    )
}

fn measure(
    title: &str,
    source: Code,
    pick_move: impl Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    let state = fresh_call(&source, 1, "setup", &[PLAYERS])?;
    let mv = pick_move(&state)?;
    let compiled = source.compile()?;
    let (Code::Source(s), Code::Bytecode(b)) = (&source, &compiled) else {
        unreachable!()
    };
    let mut out = format!(
        "\n{title}: {} KB code, {} KB compiled, {} KB state\n",
        s.len() / 1000,
        b.len() / 1000,
        state.len() / 1000
    );
    let mut line = |name: &str, value: String| out.push_str(&format!("  {name:<30}{value}\n"));

    let one_view = |code: &Code, state: &str, viewer: &str| {
        let html = fresh_call(code, 1, "view", &[state, viewer])?;
        if html.starts_with('<') || html.starts_with("\n") {
            Ok(())
        } else {
            Err(html)
        }
    };
    let update = |code: &Code| {
        let next = fresh_call(code, 1, "update", &[&state, &mv])?;
        if next.starts_with('{') {
            Ok(next)
        } else {
            Err(next)
        }
    };
    let mut template = Template::new(&compiled)?;
    for (name, args) in [("update", [&*state, &*mv]), ("view", [&*state, VIEWERS[0]])] {
        line(&format!("One {name}, step by step"), String::new());
        for (step, value) in steps(&source, &compiled, &mut template, name, &args)? {
            line(step, value);
        }
    }

    line("Whole move: 1 update and 6 views", String::new());
    // One whole move: update, then a view for five players and the board.
    for (kind, code) in [("source", &source), ("compiled", &compiled)] {
        line(
            &format!("  fresh each call, {kind}"),
            time(|| {
                let next = update(code)?;
                VIEWERS.iter().try_for_each(|v| one_view(code, &next, v))
            })?,
        );
    }
    line(
        "  compiled, one for all views",
        time(|| {
            let next = update(&compiled)?;
            Env::new(1, Duration::from_secs(60))?.with_game(&compiled, |ctx, module| {
                VIEWERS
                    .iter()
                    .try_for_each(|v| call(ctx, module, "view", &[&next, v]).map(drop))
            })
        })?,
    );
    line(
        "  compiled, views on all cores",
        time(|| {
            let next = &update(&compiled)?;
            let (compiled, one_view) = (&compiled, &one_view);
            std::thread::scope(|scope| {
                let spawn = |v: &'static str| {
                    std::thread::Builder::new()
                        .stack_size(sandbox::THREAD_STACK)
                        .spawn_scoped(scope, move || one_view(compiled, next, v))
                        .map_err(|e| e.to_string())
                };
                let views = VIEWERS.map(spawn);
                views
                    .into_iter()
                    .try_for_each(|t| t?.join().map_err(|_| "panicked".to_string())?)
            })
        })?,
    );

    line(
        "  reset template each call",
        time(|| {
            let mut run = |name, args: [&str; 2]| {
                template.reset(1, Duration::from_secs(60));
                template.with_game(|ctx, game| call(ctx, game, name, &args))
            };
            let next = run("update", [&state, &mv])?;
            VIEWERS
                .iter()
                .try_for_each(|v| run("view", [&next, v]).map(drop))
        })?,
    );

    line(
        "Template size",
        format!("{:9.3} MB", template.size() as f64 / 1e6),
    );
    let env = Env::new(1, Duration::from_secs(60))?;
    env.with_game(&compiled, |ctx, m| {
        call(ctx, m, "view", &[&state, VIEWERS[0]])
    })?;
    let used = env.runtime.memory_usage().malloc_size as f64 / 1e6;
    line("Memory held after one view", format!("{used:9.3} MB"));
    Ok(out)
}

/// Splits one call into its steps and gives the typical time of each.
fn steps(
    source: &Code,
    compiled: &Code,
    template: &mut Template,
    name: &str,
    args: &[&str],
) -> Result<Vec<(&'static str, String)>, String> {
    const ORDER: [&str; 8] = [
        "  create environment",
        "  load game from source",
        "  load game, compiled",
        "  or: reset template",
        sandbox::STATE_IN,
        sandbox::CALL,
        sandbox::STATE_OUT,
        "  throw environment away",
    ];
    let mut times: [Vec<f64>; 8] = Default::default();
    let mut record = |step: &str, start: &mut Instant| {
        let i = ORDER.iter().position(|s| *s == step).unwrap();
        times[i].push(start.elapsed().as_secs_f64() * 1000.0);
        *start = Instant::now();
    };
    let begin = Instant::now();
    let limit = Duration::from_secs(60);
    for round in 0..300 {
        if round >= 5 && begin.elapsed() > Duration::from_millis(1500) {
            break;
        }
        let env = Env::new(1, limit)?;
        let mut t = Instant::now();
        env.with_game(source, |_, _| Ok(record(ORDER[1], &mut t)))?;
        drop(env);

        t = Instant::now();
        let env = Env::new(1, limit)?;
        record(ORDER[0], &mut t);
        env.with_game(compiled, |ctx, game| {
            record(ORDER[2], &mut t);
            call_timed(ctx, game, name, args, &mut |step| record(step, &mut t))
        })?;
        t = Instant::now();
        drop(env);
        record(ORDER[7], &mut t);

        template.with_game(|ctx, game| call(ctx, game, name, args))?; // make it dirty
        t = Instant::now();
        template.reset(1, limit);
        record(ORDER[3], &mut t);
    }
    Ok(ORDER
        .iter()
        .zip(&mut times)
        .map(|(step, t)| {
            t.sort_by(f64::total_cmp);
            (*step, format!("{:9.3} ms", t[t.len() / 2]))
        })
        .collect())
}
