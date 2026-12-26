//! A small copy of how the engine runs game code: a restricted, fresh
//! JavaScript environment per call, with state going in and out as JSON.

use rquickjs::context::intrinsic::{
    Eval, Json, MapSet, Promise, Proxy, RegExp, RegExpCompiler, TypedArrays,
};
use rquickjs::function::Args;
use rquickjs::module::WriteOptions;
use rquickjs::{CatchResultExt, Context, Ctx, Function, Module, Object, Runtime, Value};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Everything except Date, performance, WeakRef and DOMException.
type Intrinsics = (
    Eval,
    RegExpCompiler,
    RegExp,
    Json,
    Proxy,
    MapSet,
    TypedArrays,
    Promise,
);

pub const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
/// Must stay well below the stack of the thread that runs the game.
pub const JS_STACK: usize = 512 * 1024;
pub const THREAD_STACK: usize = 2 * 1024 * 1024;

pub enum Code {
    Source(String),
    Bytecode(Vec<u8>),
}

impl Code {
    pub fn compile(&self) -> Result<Code, String> {
        let Code::Source(source) = self else {
            return Err("already compiled".into());
        };
        let env = Env::new(1, Duration::from_secs(60))?;
        env.context.with(|ctx| {
            let module = Module::declare(ctx.clone(), "game", source.as_str())
                .catch(&ctx)
                .map_err(|e| e.to_string())?;
            let bytes = module
                .write(WriteOptions::default())
                .catch(&ctx)
                .map_err(|e| e.to_string())?;
            Ok(Code::Bytecode(bytes))
        })
    }
}

pub struct Env {
    pub runtime: Runtime,
    pub context: Context,
    random: Rc<Cell<u64>>,
    deadline: Rc<Cell<Instant>>,
}

impl Env {
    pub fn new(seed: u64, time_limit: Duration) -> Result<Env, String> {
        let env = Env::with_runtime(Runtime::new().map_err(|e| e.to_string())?)?;
        env.prepare(seed, time_limit);
        Ok(env)
    }

    pub fn with_runtime(runtime: Runtime) -> Result<Env, String> {
        runtime.set_memory_limit(MEMORY_LIMIT);
        runtime.set_max_stack_size(JS_STACK);
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(60)));
        let until = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > until.get())));

        let context = Context::custom::<Intrinsics>(&runtime).map_err(|e| e.to_string())?;
        let random = Rc::new(Cell::new(1u64));
        let state = random.clone();
        context
            .with(|ctx| {
                let next = move || {
                    let mut x = state.get();
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    state.set(x);
                    (x >> 11) as f64 / (1u64 << 53) as f64
                };
                let math: Object = ctx.globals().get("Math")?;
                math.set("random", Function::new(ctx.clone(), next)?)
            })
            .map_err(|e: rquickjs::Error| e.to_string())?;
        Ok(Env {
            runtime,
            context,
            random,
            deadline,
        })
    }

    /// Sets the random seed and the time limit for the next call.
    pub fn prepare(&self, seed: u64, time_limit: Duration) {
        self.random
            .set(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        self.deadline.set(Instant::now() + time_limit);
    }

    /// Loads the game, then runs `f` with it.
    pub fn with_game<R>(
        &self,
        code: &Code,
        f: impl for<'js> FnOnce(&Ctx<'js>, &Object<'js>) -> rquickjs::Result<R>,
    ) -> Result<R, String> {
        self.context.with(|ctx| {
            let run = || {
                let declared = match code {
                    Code::Source(s) => Module::declare(ctx.clone(), "game", s.as_str())?,
                    // Safe here because the bytes come from `compile` in this same process.
                    Code::Bytecode(b) => unsafe { Module::load(ctx.clone(), b)? },
                };
                let (module, promise) = declared.eval()?;
                promise.finish::<()>()?;
                f(&ctx, &module.namespace()?)
            };
            run().catch(&ctx).map_err(|e| e.to_string())
        })
    }
}

/// Calls one function of the game with JSON arguments. Strings (HTML and
/// refusals) come back as they are, anything else as JSON.
pub fn call<'js>(
    ctx: &Ctx<'js>,
    game: &Object<'js>,
    name: &str,
    args: &[&str],
) -> rquickjs::Result<String> {
    call_timed(ctx, game, name, args, &mut |_| ())
}

/// The same, reporting when each part is done.
pub fn call_timed<'js>(
    ctx: &Ctx<'js>,
    game: &Object<'js>,
    name: &str,
    args: &[&str],
    done: &mut dyn FnMut(&'static str),
) -> rquickjs::Result<String> {
    let function: Function = game.get(name)?;
    let mut parsed = Args::new(ctx.clone(), args.len());
    for arg in args {
        parsed.push_arg(ctx.json_parse(*arg)?)?;
    }
    done(STATE_IN);
    let result: Value = function.call_arg(parsed)?;
    done(CALL);
    let text = match result.as_string() {
        Some(s) => s.to_string()?,
        None => match ctx.json_stringify(result)? {
            Some(s) => s.to_string()?,
            None => "undefined".into(),
        },
    };
    done(STATE_OUT);
    Ok(text)
}

pub const STATE_IN: &str = "  pass state in";
pub const CALL: &str = "  run the function";
pub const STATE_OUT: &str = "  pass result out";

/// One call in its own fresh environment, as the design describes.
pub fn fresh_call(code: &Code, seed: u64, name: &str, args: &[&str]) -> Result<String, String> {
    let env = Env::new(seed, Duration::from_secs(60))?;
    env.with_game(code, |ctx, game| call(ctx, game, name, args))
}
