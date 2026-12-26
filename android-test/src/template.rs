//! An experiment: load a game once, then reset the environment to that point
//! before each call by copying its memory back, instead of building a new one.
//!
//! QuickJS memory is full of pointers, so a copy only works at the address it
//! came from. This therefore resets one environment in place. It cannot make
//! two that run at the same time from one snapshot.

use crate::sandbox::{Code, Env, MEMORY_LIMIT};
use rquickjs::allocator::Allocator;
use rquickjs::{CatchResultExt, Ctx, Object, Runtime};
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::time::Duration;

const HEADER: usize = 16;
const LAYOUT: Layout = match Layout::from_size_align(MEMORY_LIMIT, 4096) {
    Ok(layout) => layout,
    Err(_) => panic!(),
};

/// All memory of one JavaScript runtime, in one block at a fixed address.
/// Freed pieces are kept in one list per size. Its size is the memory limit.
#[derive(Clone, Copy)]
struct Arena {
    base: *mut u8,
    used: usize,
    free: [*mut u8; 96],
}

/// Rounds a size up to its class: steps of 16 up to 1 KB, then powers of two.
fn class(size: usize) -> (usize, usize) {
    if size <= 1024 {
        let n = size.div_ceil(16).max(1);
        (n, n * 16)
    } else {
        let rounded = size.next_power_of_two();
        (55 + rounded.trailing_zeros() as usize, rounded)
    }
}

struct ArenaAllocator(*mut Arena);

// Safety: every pointer handed out lies in the arena, is 16-byte aligned, and
// has its usable size stored in the header in front of it.
unsafe impl Allocator for ArenaAllocator {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if size > MEMORY_LIMIT / 2 {
            return std::ptr::null_mut();
        }
        let (class, size) = class(size);
        unsafe {
            let arena = &mut *self.0;
            let head = arena.free[class];
            if !head.is_null() {
                arena.free[class] = *(head as *mut *mut u8);
                return head;
            }
            if arena.used + HEADER + size > MEMORY_LIMIT {
                return std::ptr::null_mut();
            }
            let ptr = arena.base.add(arena.used + HEADER);
            *(ptr.sub(HEADER) as *mut usize) = size;
            arena.used += HEADER + size;
            ptr
        }
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        let Some(total) = count.checked_mul(size) else {
            return std::ptr::null_mut();
        };
        let ptr = self.alloc(total);
        if !ptr.is_null() {
            unsafe { ptr.write_bytes(0, total) };
        }
        ptr
    }

    unsafe fn dealloc(&mut self, ptr: *mut u8) {
        if ptr.is_null() {
            return;
        }
        let arena = &mut *self.0;
        let (class, _) = class(Self::usable_size(ptr));
        *(ptr as *mut *mut u8) = arena.free[class];
        arena.free[class] = ptr;
    }

    unsafe fn realloc(&mut self, ptr: *mut u8, new_size: usize) -> *mut u8 {
        if ptr.is_null() {
            return self.alloc(new_size);
        }
        let old_size = Self::usable_size(ptr);
        if new_size <= old_size {
            return ptr;
        }
        let new = self.alloc(new_size);
        if !new.is_null() {
            new.copy_from_nonoverlapping(ptr, old_size);
            self.dealloc(ptr);
        }
        new
    }

    unsafe fn usable_size(ptr: *mut u8) -> usize {
        *(ptr.sub(HEADER) as *mut usize)
    }
}

pub struct Template {
    env: Option<Env>,
    arena: *mut Arena,
    saved_arena: Arena,
    saved_memory: Vec<u8>,
}

impl Template {
    pub fn new(code: &Code) -> Result<Template, String> {
        let base = unsafe { alloc_zeroed(LAYOUT) };
        if base.is_null() {
            return Err("not enough memory for the template".into());
        }
        let arena = Box::into_raw(Box::new(Arena {
            base,
            used: 0,
            free: [std::ptr::null_mut(); 96],
        }));
        let mut template = Template {
            env: None,
            arena,
            saved_arena: unsafe { *arena },
            saved_memory: Vec::new(),
        };
        let runtime = Runtime::new_with_alloc(ArenaAllocator(arena)).map_err(|e| e.to_string())?;
        let env = Env::with_runtime(runtime)?;
        // A real engine would keep this handle where the game can't see it.
        env.with_game(code, |ctx, game| ctx.globals().set("__game", game.clone()))?;
        env.runtime.run_gc();
        template.env = Some(env);
        unsafe {
            template.saved_arena = *arena;
            template.saved_memory =
                std::slice::from_raw_parts(base, template.saved_arena.used).to_vec();
        }
        Ok(template)
    }

    pub fn size(&self) -> usize {
        self.saved_memory.len()
    }

    /// Puts the environment back to just after the game was loaded.
    pub fn reset(&mut self, seed: u64, limit: Duration) {
        // Safety: no JavaScript is running and no handles into the arena are
        // held, so its whole content can be replaced.
        unsafe {
            *self.arena = self.saved_arena;
            self.saved_arena
                .base
                .copy_from_nonoverlapping(self.saved_memory.as_ptr(), self.saved_memory.len());
        }
        self.env.as_ref().unwrap().prepare(seed, limit);
    }

    /// Runs `f` with the game. Call `reset` first.
    pub fn with_game<R>(
        &mut self,
        f: impl for<'js> FnOnce(&Ctx<'js>, &Object<'js>) -> rquickjs::Result<R>,
    ) -> Result<R, String> {
        self.env.as_ref().unwrap().context.with(|ctx| {
            ctx.globals()
                .get("__game")
                .and_then(|game| f(&ctx, &game))
                .catch(&ctx)
                .map_err(|e| e.to_string())
        })
    }
}

impl Drop for Template {
    fn drop(&mut self) {
        // The environment frees into the arena, so it has to go first.
        if self.env.is_some() {
            self.reset(1, Duration::from_secs(60));
        }
        self.env = None;
        unsafe {
            dealloc((*self.arena).base, LAYOUT);
            drop(Box::from_raw(self.arena));
        }
    }
}
