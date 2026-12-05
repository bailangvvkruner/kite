//! Sandboxed WebAssembly plugin runtime (`wasmi` + Extism v1 ABI + WASI preview1).
//!
//! Runs Kite plugin modules (`plugins/<id>/plugin.wasm`) declaring any subset of
//! the three build hooks (`transform_markdown`, `transform_html`,
//! `build_complete`) inside a deterministic, memory- and CPU-bounded sandbox:
//!
//! * **Memory cap**: 64 MiB linear memory (`1024` Wasm pages) + 64 MiB host
//!   Extism block cap, matching Go's `const memoryPages = 1024`.
//! * **CPU cap**: `wasmi` fuel metering stops runaway/infinite loops cleanly.
//! * **Zero network / zero filesystem**: `extism:host/env::http_request` is
//!   refused and WASI exposes no preopened directories.
//! * **Deterministic clock & RNG**: `clock_time_get` returns `0` and
//!   `random_get` uses a fixed seed so two builds of the same site produce
//!   identical bytes.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wasmi::{
    Caller, Config, Engine, Error, Extern, Instance, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, TrapCode,
};

use crate::plugin;

/// Maximum guest linear memory: 64 MiB (1024 × 64 KiB pages), matching Go.
const MAX_MEMORY_BYTES: usize = 1024 * 65_536;

/// Maximum total host-side Extism `alloc` bytes held at once per instance.
const MAX_HOST_ALLOC_BYTES: usize = 64 << 20;

/// Fuel budget per `transform_markdown` / `transform_html` call.
const PAGE_FUEL: u64 = 25_000_000;

/// Fuel budget for a single `build_complete` call across the entire site.
const SITE_FUEL: u64 = 250_000_000;

/// Fuel budget for module initialization (`_initialize` / `_start`).
const INIT_FUEL: u64 = 100_000_000;

/// Maximum compiled modules cached in-process (by SHA-256 of wasm bytes).
const KEPT_MODULES: usize = 16;

/// WASI errno constants.
const ESUCCESS: i32 = 0;
const EBADF: i32 = 8;
const EFAULT: i32 = 21;
const EINVAL: i32 = 28;
const ENOSYS: i32 = 52;
const ESPIPE: i32 = 70;

/// Shared `wasmi` engine with fuel metering enabled.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut cfg = Config::default();
        cfg.consume_fuel(true);
        Engine::new(&cfg)
    })
}

/// Process-wide cache of compiled `plugin.wasm` modules keyed by SHA-256.
struct ModuleCache {
    by_sum: HashMap<[u8; 32], Arc<CompiledModule>>,
    order: VecDeque<[u8; 32]>,
}

fn cache() -> &'static Mutex<ModuleCache> {
    static CACHE: OnceLock<Mutex<ModuleCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(ModuleCache {
            by_sum: HashMap::new(),
            order: VecDeque::new(),
        })
    })
}

/// A compiled `plugin.wasm` module with a bounded pool of reusable instances.
pub struct CompiledModule {
    module: Module,
    idle: Mutex<Vec<PooledInstance>>,
    max_idle: usize,
}

struct PooledInstance {
    store: Store<HostState>,
    instance: Instance,
}

/// Per-instance host state for Extism v1 ABI + WASI sandbox.
struct HostState {
    limiter: StoreLimits,
    /// Host-managed byte blocks allocated by `extism:host/env::alloc`.
    blocks: BTreeMap<u64, Vec<u8>>,
    next_offset: u64,
    allocated_bytes: usize,
    /// Current call's input bytes.
    input: Vec<u8>,
    /// Output slice `(offset, len)` set by `output_set`.
    output: Option<(u64, u64)>,
    /// Error message set by `error_set`.
    error: Option<String>,
    /// Plugin-scoped Extism key/value vars.
    vars: BTreeMap<String, Vec<u8>>,
    /// Bounded guest stderr capture (up to 4 KiB) for diagnostic errors.
    stderr: Vec<u8>,
    /// Deterministic PRNG state for WASI `random_get`.
    rng_state: u64,
}

impl HostState {
    fn new() -> Self {
        let limiter = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY_BYTES)
            .table_elements(100_000)
            .instances(2)
            .memories(2)
            .build();
        Self {
            limiter,
            blocks: BTreeMap::new(),
            next_offset: 16,
            allocated_bytes: 0,
            input: Vec::new(),
            output: None,
            error: None,
            vars: BTreeMap::new(),
            stderr: Vec::new(),
            // Fixed non-zero seed so two builds of the same site yield identical
            // outputs even when a guest calls `rand.Int64()`.
            rng_state: 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn reset_call(&mut self, input: Vec<u8>) {
        self.blocks.clear();
        self.next_offset = 16;
        self.allocated_bytes = 0;
        self.input = input;
        self.output = None;
        self.error = None;
        self.stderr.clear();
    }

    fn alloc(&mut self, len: u64) -> Result<u64, Error> {
        let len_usize = usize::try_from(len).map_err(|_| Error::new("extism alloc overflow"))?;
        if self.allocated_bytes.saturating_add(len_usize) > MAX_HOST_ALLOC_BYTES {
            return Err(Error::new("extism host allocation limit exceeded (64 MiB)"));
        }
        let offset = self.next_offset;
        // Align next block to 8 bytes (minimum step 8 so zero-length blocks get
        // distinct non-zero offsets).
        let step = len.max(1).div_ceil(8).saturating_mul(8);
        self.next_offset = self
            .next_offset
            .checked_add(step)
            .ok_or_else(|| Error::new("extism offset space exhausted"))?;
        self.blocks.insert(offset, vec![0u8; len_usize]);
        self.allocated_bytes += len_usize;
        Ok(offset)
    }

    fn alloc_bytes(&mut self, data: &[u8]) -> Result<u64, Error> {
        let offset = self.alloc(data.len() as u64)?;
        if let Some(buf) = self.blocks.get_mut(&offset) {
            buf.copy_from_slice(data);
        }
        Ok(offset)
    }

    fn free(&mut self, offset: u64) {
        if let Some(buf) = self.blocks.remove(&offset) {
            self.allocated_bytes = self.allocated_bytes.saturating_sub(buf.len());
        }
    }

    fn block_len(&self, offset: u64) -> u64 {
        self.blocks.get(&offset).map_or(0, |b| b.len() as u64)
    }

    fn read_slice(&self, offset: u64, len: usize) -> Option<&[u8]> {
        let (&base, buf) = self.blocks.range(..=offset).next_back()?;
        let rel = usize::try_from(offset - base).ok()?;
        let end = rel.checked_add(len)?;
        buf.get(rel..end)
    }

    fn read_block(&self, offset: u64) -> Option<&[u8]> {
        self.blocks.get(&offset).map(Vec::as_slice)
    }

    fn write_slice(&mut self, offset: u64, bytes: &[u8]) {
        if let Some((&base, buf)) = self.blocks.range_mut(..=offset).next_back()
            && let Ok(rel) = usize::try_from(offset - base)
            && let Some(end) = rel.checked_add(bytes.len())
            && end <= buf.len()
        {
            buf[rel..end].copy_from_slice(bytes);
        }
    }

    fn next_rand_u64(&mut self) -> u64 {
        // SplitMix64: fast, deterministic, dependency-free.
        self.rng_state = self.rng_state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// Compiles `wasm` bytes once per process (cached by SHA-256).
pub fn compile(wasm: &[u8]) -> Result<Arc<CompiledModule>, String> {
    let sum: [u8; 32] = Sha256::digest(wasm).into();
    {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = guard.by_sum.get(&sum) {
            return Ok(Arc::clone(found));
        }
    }

    let module = Module::new(engine(), wasm).map_err(|err| format!("{err}"))?;
    let max_idle = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let compiled = Arc::new(CompiledModule {
        module,
        idle: Mutex::new(Vec::new()),
        max_idle,
    });

    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.by_sum.insert(sum, Arc::clone(&compiled));
    guard.order.push_back(sum);
    while guard.order.len() > KEPT_MODULES {
        if let Some(old) = guard.order.pop_front() {
            guard.by_sum.remove(&old);
        }
    }
    Ok(compiled)
}

impl CompiledModule {
    /// Checks that the module exports every hook declared by `plugin.yaml`, and
    /// can be instantiated against Kite's Extism + WASI host imports.
    pub fn check_exports(&self, hooks: &[String]) -> Result<(), String> {
        for name in hooks {
            let exported = self
                .module
                .exports()
                .any(|e| e.name() == name && matches!(e.ty(), wasmi::ExternType::Func(_)));
            if !exported {
                return Err(format!(
                    "the plugin declares {name}, which {} does not export",
                    plugin::WASM
                ));
            }
        }
        // Verify all imports link cleanly against our sandboxed host.
        let inst = self.fresh()?;
        self.release(inst);
        Ok(())
    }

    fn fresh(&self) -> Result<PooledInstance, String> {
        let mut store = Store::new(engine(), HostState::new());
        store.limiter(|s| &mut s.limiter);
        store
            .set_fuel(INIT_FUEL)
            .map_err(|e| format!("set init fuel: {e}"))?;

        let linker = build_linker(engine())?;
        let instance = linker
            .instantiate_and_start(&mut store, &self.module)
            .map_err(|err| format!("instantiate {}: {err}", plugin::WASM))?;

        // Initialize WASI reactor (`_initialize`) or command (`_start`) once.
        if let Some(Extern::Func(func)) = instance.get_export(&store, "_initialize") {
            if let Ok(typed) = func.typed::<(), ()>(&store) {
                typed
                    .call(&mut store, ())
                    .map_err(|err| format!("_initialize: {}", format_trap(err, &store)))?;
            }
        } else if let Some(Extern::Func(func)) = instance.get_export(&store, "_start")
            && let Ok(typed) = func.typed::<(), ()>(&store)
            && let Err(err) = typed.call(&mut store, ())
            && err.i32_exit_status() != Some(0)
        {
            return Err(format!("_start: {}", format_trap(err, &store)));
        }

        Ok(PooledInstance { store, instance })
    }

    fn take(&self, alone: bool) -> Result<PooledInstance, String> {
        if !alone {
            let mut guard = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(inst) = guard.pop() {
                return Ok(inst);
            }
        }
        self.fresh()
    }

    fn release(&self, inst: PooledInstance) {
        let mut guard = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() < self.max_idle {
            guard.push(inst);
        }
    }

    /// Calls an exported Extism hook function with `input` bytes and returns its
    /// output bytes (empty when the guest set no output).
    pub fn call(
        &self,
        name: &str,
        input: &[u8],
        fuel: u64,
        alone: bool,
    ) -> Result<Vec<u8>, String> {
        let mut pooled = self.take(alone)?;
        pooled.store.data_mut().reset_call(input.to_vec());
        pooled
            .store
            .set_fuel(fuel)
            .map_err(|e| format!("{name}: set fuel: {e}"))?;

        let Some(Extern::Func(func)) = pooled.instance.get_export(&pooled.store, name) else {
            return Err(format!("{name}: export not found in {}", plugin::WASM));
        };

        let call_result: Result<i32, Error> =
            if let Ok(typed) = func.typed::<(), i32>(&pooled.store) {
                typed.call(&mut pooled.store, ())
            } else if let Ok(typed) = func.typed::<(), ()>(&pooled.store) {
                typed.call(&mut pooled.store, ()).map(|()| 0)
            } else {
                return Err(format!("{name}: unexpected export signature"));
            };

        let outcome = match call_result {
            Ok(0) => {
                if let Some(err) = pooled.store.data().error.clone() {
                    Err(format!("{name}: {err}"))
                } else if let Some((offset, len)) = pooled.store.data().output {
                    let len_usize = usize::try_from(len).unwrap_or(0);
                    if len_usize == 0 {
                        Ok(Vec::new())
                    } else if let Some(slice) = pooled.store.data().read_slice(offset, len_usize) {
                        Ok(slice.to_vec())
                    } else {
                        Err(format!("{name}: output points outside allocated memory"))
                    }
                } else {
                    Ok(Vec::new())
                }
            }
            Ok(code) => {
                if let Some(err) = pooled.store.data().error.clone() {
                    Err(format!("{name}: {err}"))
                } else {
                    Err(format!("{name}: it returned {code}"))
                }
            }
            Err(err) => Err(format!("{name}: {}", format_trap(err, &pooled.store))),
        };

        // Never reuse a trapped/failed instance or an `alone` (`build_complete`)
        // instance.
        if outcome.is_ok() && !alone {
            self.release(pooled);
        }
        outcome
    }
}

fn format_trap(err: Error, store: &Store<HostState>) -> String {
    if let Some(msg) = &store.data().error {
        return msg.clone();
    }
    if err.as_trap_code() == Some(TrapCode::OutOfFuel) {
        return "exceeded CPU execution limit".to_owned();
    }
    let stderr = String::from_utf8_lossy(&store.data().stderr);
    let stderr = stderr.trim();
    if !stderr.is_empty() {
        return format!("{err}: {stderr}");
    }
    err.to_string()
}

fn guest_memory(caller: &mut Caller<'_, HostState>) -> Option<Memory> {
    match caller.get_export("memory") {
        Some(Extern::Memory(mem)) => Some(mem),
        _ => None,
    }
}

fn write_u32(
    mem: &Memory,
    store: &mut Caller<'_, HostState>,
    ptr: i32,
    val: u32,
) -> Result<(), i32> {
    let offset = usize::try_from(ptr).map_err(|_| EFAULT)?;
    mem.write(store, offset, &val.to_le_bytes())
        .map_err(|_| EFAULT)
}

fn write_u64(
    mem: &Memory,
    store: &mut Caller<'_, HostState>,
    ptr: i32,
    val: u64,
) -> Result<(), i32> {
    let offset = usize::try_from(ptr).map_err(|_| EFAULT)?;
    mem.write(store, offset, &val.to_le_bytes())
        .map_err(|_| EFAULT)
}

fn read_u32(mem: &Memory, store: &Caller<'_, HostState>, ptr: usize) -> Result<u32, i32> {
    let mut buf = [0u8; 4];
    mem.read(store, ptr, &mut buf).map_err(|_| EFAULT)?;
    Ok(u32::from_le_bytes(buf))
}

fn build_linker(engine: &Engine) -> Result<Linker<HostState>, String> {
    let mut linker: Linker<HostState> = Linker::new(engine);

    // -----------------------------------------------------------------------
    // Extism v1 Host ABI (`extism:host/env`)
    // -----------------------------------------------------------------------
    linker
        .func_wrap(
            "extism:host/env",
            "alloc",
            |mut caller: Caller<'_, HostState>, len: i64| -> Result<i64, Error> {
                let n = u64::try_from(len).map_err(|_| Error::new("negative alloc length"))?;
                Ok(caller.data_mut().alloc(n)? as i64)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "free",
            |mut caller: Caller<'_, HostState>, offset: i64| {
                if let Ok(off) = u64::try_from(offset) {
                    caller.data_mut().free(off);
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "length",
            |caller: Caller<'_, HostState>, offset: i64| -> i64 {
                u64::try_from(offset)
                    .map(|off| caller.data().block_len(off) as i64)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "length_unsafe",
            |caller: Caller<'_, HostState>, offset: i64| -> i64 {
                u64::try_from(offset)
                    .map(|off| caller.data().block_len(off) as i64)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "load_u8",
            |caller: Caller<'_, HostState>, offset: i64| -> i32 {
                u64::try_from(offset)
                    .ok()
                    .and_then(|off| caller.data().read_slice(off, 1))
                    .map(|s| s[0] as i32)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "load_u64",
            |caller: Caller<'_, HostState>, offset: i64| -> i64 {
                u64::try_from(offset)
                    .ok()
                    .and_then(|off| caller.data().read_slice(off, 8))
                    .map(|s| u64::from_le_bytes(s.try_into().unwrap()) as i64)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "store_u8",
            |mut caller: Caller<'_, HostState>, offset: i64, val: i32| {
                if let Ok(off) = u64::try_from(offset) {
                    caller.data_mut().write_slice(off, &[val as u8]);
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "store_u64",
            |mut caller: Caller<'_, HostState>, offset: i64, val: i64| {
                if let Ok(off) = u64::try_from(offset) {
                    caller
                        .data_mut()
                        .write_slice(off, &(val as u64).to_le_bytes());
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "input_length",
            |caller: Caller<'_, HostState>| -> i64 { caller.data().input.len() as i64 },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "input_load_u8",
            |caller: Caller<'_, HostState>, offset: i64| -> i32 {
                usize::try_from(offset)
                    .ok()
                    .and_then(|i| caller.data().input.get(i))
                    .map(|&b| b as i32)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "input_load_u64",
            |caller: Caller<'_, HostState>, offset: i64| -> i64 {
                usize::try_from(offset)
                    .ok()
                    .and_then(|i| caller.data().input.get(i..i + 8))
                    .map(|s| u64::from_le_bytes(s.try_into().unwrap()) as i64)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "output_set",
            |mut caller: Caller<'_, HostState>, offset: i64, len: i64| {
                if let (Ok(off), Ok(l)) = (u64::try_from(offset), u64::try_from(len)) {
                    caller.data_mut().output = Some((off, l));
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "error_set",
            |mut caller: Caller<'_, HostState>, offset: i64| {
                let msg = u64::try_from(offset)
                    .ok()
                    .and_then(|off| caller.data().read_block(off))
                    .map(|b| String::from_utf8_lossy(b).into_owned());
                caller.data_mut().error = msg;
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "config_get",
            |_caller: Caller<'_, HostState>, _offset: i64| -> i64 { 0 },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "var_get",
            |mut caller: Caller<'_, HostState>, key_off: i64| -> Result<i64, Error> {
                let key = u64::try_from(key_off)
                    .ok()
                    .and_then(|off| caller.data().read_block(off))
                    .map(|b| String::from_utf8_lossy(b).into_owned());
                let Some(key) = key else {
                    return Ok(0);
                };
                let val = caller.data().vars.get(&key).cloned();
                match val {
                    Some(bytes) => Ok(caller.data_mut().alloc_bytes(&bytes)? as i64),
                    None => Ok(0),
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "var_set",
            |mut caller: Caller<'_, HostState>, key_off: i64, val_off: i64| {
                let key = u64::try_from(key_off)
                    .ok()
                    .and_then(|off| caller.data().read_block(off))
                    .map(|b| String::from_utf8_lossy(b).into_owned());
                let Some(key) = key else {
                    return;
                };
                if val_off == 0 {
                    caller.data_mut().vars.remove(&key);
                } else if let Ok(voff) = u64::try_from(val_off)
                    && let Some(val) = caller.data().read_block(voff).map(|b| b.to_vec())
                {
                    caller.data_mut().vars.insert(key, val);
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "http_request",
            |mut caller: Caller<'_, HostState>,
             _req_off: i64,
             _body_off: i64|
             -> Result<i64, Error> {
                let msg = "HTTP request is not allowed: plugins have no network access".to_owned();
                caller.data_mut().error = Some(msg.clone());
                Err(Error::new(msg))
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "http_status_code",
            |_caller: Caller<'_, HostState>| -> i32 { 0 },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "extism:host/env",
            "http_headers",
            |_caller: Caller<'_, HostState>| -> i64 { 0 },
        )
        .map_err(|e| e.to_string())?;

    for log_fn in [
        "log_trace",
        "log_debug",
        "log_info",
        "log_warn",
        "log_error",
    ] {
        linker
            .func_wrap(
                "extism:host/env",
                log_fn,
                |_caller: Caller<'_, HostState>, _offset: i64| {},
            )
            .map_err(|e| e.to_string())?;
    }

    linker
        .func_wrap(
            "extism:host/env",
            "get_log_level",
            |_caller: Caller<'_, HostState>| -> i32 { i32::MAX },
        )
        .map_err(|e| e.to_string())?;

    // -----------------------------------------------------------------------
    // Sandboxed WASI preview1 (`wasi_snapshot_preview1`)
    // -----------------------------------------------------------------------
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "args_sizes_get",
            |mut caller: Caller<'_, HostState>, argc_ptr: i32, argv_buf_ptr: i32| -> i32 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                if write_u32(&mem, &mut caller, argc_ptr, 0).is_err()
                    || write_u32(&mem, &mut caller, argv_buf_ptr, 0).is_err()
                {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "args_get",
            |_caller: Caller<'_, HostState>, _argv: i32, _argv_buf: i32| -> i32 { ESUCCESS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "environ_sizes_get",
            |mut caller: Caller<'_, HostState>, count_ptr: i32, buf_ptr: i32| -> i32 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                if write_u32(&mem, &mut caller, count_ptr, 0).is_err()
                    || write_u32(&mem, &mut caller, buf_ptr, 0).is_err()
                {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "environ_get",
            |_caller: Caller<'_, HostState>, _env: i32, _buf: i32| -> i32 { ESUCCESS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "clock_res_get",
            |mut caller: Caller<'_, HostState>, _id: i32, res_ptr: i32| -> i32 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                match write_u64(&mem, &mut caller, res_ptr, 1_000) {
                    Ok(()) => ESUCCESS,
                    Err(e) => e,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "clock_time_get",
            |mut caller: Caller<'_, HostState>, id: i32, _prec: i64, time_ptr: i32| -> i32 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                // Deterministic clock so two builds produce identical bytes.
                // Monotonic clock (`id == 1`) returns a fixed non-zero value
                // because Go's wasip1 runtime throws "nanotime returning zero"
                // when monotonic nanotime is 0.
                let nanos = if id == 0 { 0u64 } else { 1u64 };
                match write_u64(&mem, &mut caller, time_ptr, nanos) {
                    Ok(()) => ESUCCESS,
                    Err(e) => e,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "random_get",
            |mut caller: Caller<'_, HostState>, buf_ptr: i32, buf_len: i32| -> i32 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                let (Ok(ptr), Ok(len)) = (usize::try_from(buf_ptr), usize::try_from(buf_len))
                else {
                    return EINVAL;
                };
                let mut out = vec![0u8; len];
                let mut i = 0;
                while i < out.len() {
                    let word = caller.data_mut().next_rand_u64().to_le_bytes();
                    let take = (out.len() - i).min(8);
                    out[i..i + take].copy_from_slice(&word[..take]);
                    i += take;
                }
                match mem.write(&mut caller, ptr, &out) {
                    Ok(()) => ESUCCESS,
                    Err(_) => EFAULT,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_write",
            |mut caller: Caller<'_, HostState>,
             fd: i32,
             iovs_ptr: i32,
             iovs_len: i32,
             nwritten_ptr: i32|
             -> i32 {
                if fd != 1 && fd != 2 {
                    return EBADF;
                }
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                let (Ok(base), Ok(count)) = (usize::try_from(iovs_ptr), usize::try_from(iovs_len))
                else {
                    return EINVAL;
                };
                let mut total = 0u32;
                let mut captured = Vec::new();
                for idx in 0..count {
                    let Some(entry_ptr) = base.checked_add(idx.saturating_mul(8)) else {
                        return EFAULT;
                    };
                    let Ok(buf_ptr) = read_u32(&mem, &caller, entry_ptr) else {
                        return EFAULT;
                    };
                    let Ok(len) = read_u32(&mem, &caller, entry_ptr + 4) else {
                        return EFAULT;
                    };
                    if fd == 2 && len > 0 {
                        let rem =
                            4096usize.saturating_sub(caller.data().stderr.len() + captured.len());
                        let take = (len as usize).min(rem);
                        if take > 0 {
                            let mut chunk = vec![0u8; take];
                            if mem.read(&caller, buf_ptr as usize, &mut chunk).is_ok() {
                                captured.extend_from_slice(&chunk);
                            }
                        }
                    }
                    total = total.saturating_add(len);
                }
                if !captured.is_empty() {
                    caller.data_mut().stderr.extend_from_slice(&captured);
                }
                match write_u32(&mem, &mut caller, nwritten_ptr, total) {
                    Ok(()) => ESUCCESS,
                    Err(e) => e,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_read",
            |mut caller: Caller<'_, HostState>,
             fd: i32,
             _iovs_ptr: i32,
             _iovs_len: i32,
             nread_ptr: i32|
             -> i32 {
                if fd != 0 {
                    return EBADF;
                }
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                match write_u32(&mem, &mut caller, nread_ptr, 0) {
                    Ok(()) => ESUCCESS,
                    Err(e) => e,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_close",
            |_caller: Caller<'_, HostState>, fd: i32| -> i32 {
                if (0..=2).contains(&fd) {
                    ESUCCESS
                } else {
                    EBADF
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_fdstat_get",
            |mut caller: Caller<'_, HostState>, fd: i32, stat_ptr: i32| -> i32 {
                if !(0..=2).contains(&fd) {
                    return EBADF;
                }
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                let Ok(ptr) = usize::try_from(stat_ptr) else {
                    return EFAULT;
                };
                let mut buf = [0u8; 24];
                buf[0] = 2; // FILETYPE_CHARACTER_DEVICE
                match mem.write(&mut caller, ptr, &buf) {
                    Ok(()) => ESUCCESS,
                    Err(_) => EFAULT,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_fdstat_set_flags",
            |_caller: Caller<'_, HostState>, fd: i32, _flags: i32| -> i32 {
                if (0..=2).contains(&fd) {
                    ESUCCESS
                } else {
                    EBADF
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_filestat_get",
            |mut caller: Caller<'_, HostState>, fd: i32, buf_ptr: i32| -> i32 {
                if !(0..=2).contains(&fd) {
                    return EBADF;
                }
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                let Ok(ptr) = usize::try_from(buf_ptr) else {
                    return EFAULT;
                };
                let mut buf = [0u8; 64];
                buf[16] = 2; // FILETYPE_CHARACTER_DEVICE
                match mem.write(&mut caller, ptr, &buf) {
                    Ok(()) => ESUCCESS,
                    Err(_) => EFAULT,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_seek",
            |_caller: Caller<'_, HostState>,
             fd: i32,
             _offset: i64,
             _whence: i32,
             _newoffset: i32|
             -> i32 { if (0..=2).contains(&fd) { ESPIPE } else { EBADF } },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_sync",
            |_caller: Caller<'_, HostState>, _fd: i32| -> i32 { ESUCCESS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_prestat_get",
            |_caller: Caller<'_, HostState>, _fd: i32, _buf: i32| -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_prestat_dir_name",
            |_caller: Caller<'_, HostState>, _fd: i32, _path: i32, _len: i32| -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_readdir",
            |_caller: Caller<'_, HostState>,
             _fd: i32,
             _buf: i32,
             _buf_len: i32,
             _cookie: i64,
             _bufused: i32|
             -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "path_open",
            |_caller: Caller<'_, HostState>,
             _dirfd: i32,
             _dirflags: i32,
             _path: i32,
             _path_len: i32,
             _oflags: i32,
             _rights_base: i64,
             _rights_inh: i64,
             _fdflags: i32,
             _opened_fd: i32|
             -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "path_filestat_get",
            |_caller: Caller<'_, HostState>,
             _fd: i32,
             _flags: i32,
             _path: i32,
             _path_len: i32,
             _buf: i32|
             -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "path_create_directory",
            |_caller: Caller<'_, HostState>, _fd: i32, _path: i32, _len: i32| -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "path_unlink_file",
            |_caller: Caller<'_, HostState>, _fd: i32, _path: i32, _len: i32| -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "path_remove_directory",
            |_caller: Caller<'_, HostState>, _fd: i32, _path: i32, _len: i32| -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "path_rename",
            |_caller: Caller<'_, HostState>,
             _fd: i32,
             _old: i32,
             _old_len: i32,
             _new_fd: i32,
             _new: i32,
             _new_len: i32|
             -> i32 { EBADF },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "poll_oneoff",
            |mut caller: Caller<'_, HostState>,
             _in_ptr: i32,
             _out_ptr: i32,
             _nsub: i32,
             nevents_ptr: i32|
             -> i32 {
                let Some(mem) = guest_memory(&mut caller) else {
                    return EFAULT;
                };
                match write_u32(&mem, &mut caller, nevents_ptr, 0) {
                    Ok(()) => ESUCCESS,
                    Err(e) => e,
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "sched_yield",
            |_caller: Caller<'_, HostState>| -> i32 { ESUCCESS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "proc_exit",
            |_caller: Caller<'_, HostState>, code: i32| -> Result<(), Error> {
                Err(Error::i32_exit(code))
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "sock_accept",
            |_caller: Caller<'_, HostState>, _fd: i32, _flags: i32, _out: i32| -> i32 { ENOSYS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "sock_recv",
            |_caller: Caller<'_, HostState>,
             _fd: i32,
             _ri: i32,
             _ri_len: i32,
             _flags: i32,
             _ro_len: i32,
             _ro_flags: i32|
             -> i32 { ENOSYS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "sock_send",
            |_caller: Caller<'_, HostState>,
             _fd: i32,
             _si: i32,
             _si_len: i32,
             _flags: i32,
             _ret: i32|
             -> i32 { ENOSYS },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "sock_shutdown",
            |_caller: Caller<'_, HostState>, _fd: i32, _how: i32| -> i32 { ENOSYS },
        )
        .map_err(|e| e.to_string())?;

    Ok(linker)
}

// ---------------------------------------------------------------------------
// High-level Kite Plugin Hook Runner (exact JSON contract of Go's wasm.go)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize)]
pub struct HookSite {
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub base_url: String,
    pub language: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct HookPage {
    pub url: String,
    pub permalink: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub type_: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub taxonomies: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BuiltPage {
    #[serde(flatten)]
    pub page: HookPage,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub excerpt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
}

#[derive(Serialize)]
struct MarkdownInput<'a> {
    settings: &'a serde_json::Value,
    site: &'a HookSite,
    page: &'a HookPage,
    markdown: &'a str,
}

#[derive(Deserialize)]
struct MarkdownOutput {
    markdown: Option<String>,
}

#[derive(Serialize)]
struct HtmlInput<'a> {
    settings: &'a serde_json::Value,
    site: &'a HookSite,
    page: &'a HookPage,
    html: &'a str,
}

#[derive(Deserialize)]
struct HtmlOutput {
    html: Option<String>,
}

#[derive(Serialize)]
struct CompleteInput<'a> {
    settings: &'a serde_json::Value,
    site: &'a HookSite,
    pages: &'a [BuiltPage],
}

#[derive(Deserialize)]
struct CompleteOutput {
    #[serde(default)]
    files: Vec<EmittedFile>,
}

#[derive(Deserialize)]
struct EmittedFile {
    path: String,
    content: String,
}

/// One enabled plugin's compiled WASM hook runner.
pub struct PluginRunner {
    pub id: String,
    module: Arc<CompiledModule>,
    settings: serde_json::Value,
    site: HookSite,
    pub has_markdown: bool,
    pub has_html: bool,
    pub has_complete: bool,
}

impl PluginRunner {
    /// Opens an installed plugin's `plugin.wasm` if it declares hooks; returns
    /// `Ok(None)` for pure-injection plugins.
    pub fn open(
        root: &Path,
        id: &str,
        stored_settings: &BTreeMap<String, serde_json::Value>,
        site: HookSite,
    ) -> Result<Option<Self>, String> {
        let manifest = plugin::open(root, id)?;
        if manifest.hooks.is_empty() {
            return Ok(None);
        }
        let wasm_path = root.join(plugin::DIR).join(id).join(plugin::WASM);
        let bytes = std::fs::read(&wasm_path).map_err(|err| {
            format!(
                "plugin {id} declares hooks but has no {}: {err}",
                plugin::WASM
            )
        })?;
        let module =
            compile(&bytes).map_err(|err| format!("plugin {id}: {}: {err}", plugin::WASM))?;
        module
            .check_exports(&manifest.hooks)
            .map_err(|err| format!("plugin {id}: {err}"))?;

        let resolved = resolve_settings(&manifest.settings, stored_settings);
        let has_markdown = manifest.hooks.iter().any(|h| h == "transform_markdown");
        let has_html = manifest.hooks.iter().any(|h| h == "transform_html");
        let has_complete = manifest.hooks.iter().any(|h| h == "build_complete");

        Ok(Some(Self {
            id: id.to_owned(),
            module,
            settings: serde_json::Value::Object(resolved.into_iter().collect()),
            site,
            has_markdown,
            has_html,
            has_complete,
        }))
    }

    /// Runs `transform_markdown` on a single item's Markdown source.
    pub fn transform_markdown(&self, page: &HookPage, source: &str) -> Result<String, String> {
        if !self.has_markdown {
            return Ok(source.to_owned());
        }
        let input = serde_json::to_vec(&MarkdownInput {
            settings: &self.settings,
            site: &self.site,
            page,
            markdown: source,
        })
        .map_err(|e| format!("plugin {}: {e}", self.id))?;
        let out = self
            .module
            .call("transform_markdown", &input, PAGE_FUEL, false)
            .map_err(|e| format!("plugin {}: {e}", self.id))?;
        if out.is_empty() {
            return Ok(source.to_owned());
        }
        let decoded: MarkdownOutput = serde_json::from_slice(&out).map_err(|e| {
            format!(
                "plugin {}: transform_markdown answered with something other than JSON: {e}",
                self.id
            )
        })?;
        Ok(decoded.markdown.unwrap_or_else(|| source.to_owned()))
    }

    /// Runs `transform_html` on a rendered page's HTML.
    pub fn transform_html(&self, page: &HookPage, html: &str) -> Result<String, String> {
        if !self.has_html {
            return Ok(html.to_owned());
        }
        let input = serde_json::to_vec(&HtmlInput {
            settings: &self.settings,
            site: &self.site,
            page,
            html,
        })
        .map_err(|e| format!("plugin {}: {e}", self.id))?;
        let out = self
            .module
            .call("transform_html", &input, PAGE_FUEL, false)
            .map_err(|e| format!("plugin {}: {e}", self.id))?;
        if out.is_empty() {
            return Ok(html.to_owned());
        }
        let decoded: HtmlOutput = serde_json::from_slice(&out).map_err(|e| {
            format!(
                "plugin {}: transform_html answered with something other than JSON: {e}",
                self.id
            )
        })?;
        Ok(decoded.html.unwrap_or_else(|| html.to_owned()))
    }

    /// Runs `build_complete` once per site build and returns `(output_path, bytes)`
    /// scoped strictly under `plugins/<id>/`.
    pub fn build_complete(&self, pages: &[BuiltPage]) -> Result<Vec<(String, Vec<u8>)>, String> {
        if !self.has_complete {
            return Ok(Vec::new());
        }
        let input = serde_json::to_vec(&CompleteInput {
            settings: &self.settings,
            site: &self.site,
            pages,
        })
        .map_err(|e| format!("plugin {}: {e}", self.id))?;
        let out = self
            .module
            .call("build_complete", &input, SITE_FUEL, true)
            .map_err(|e| format!("plugin {}: {e}", self.id))?;
        if out.is_empty() {
            return Ok(Vec::new());
        }
        let decoded: CompleteOutput = serde_json::from_slice(&out).map_err(|e| {
            format!(
                "plugin {}: build_complete answered with something other than JSON: {e}",
                self.id
            )
        })?;
        let mut emitted = Vec::with_capacity(decoded.files.len());
        for f in decoded.files {
            let dest = within(&self.id, &f.path)?;
            emitted.push((dest, f.content.into_bytes()));
        }
        Ok(emitted)
    }
}

/// Resolves plugin settings against its manifest schema defaults.
fn resolve_settings(
    schema: &kite_site::schema::Schema,
    stored: &BTreeMap<String, serde_json::Value>,
) -> BTreeMap<String, serde_json::Value> {
    fn collect_defaults(
        fields: &[kite_site::schema::Field],
        stored: &BTreeMap<String, serde_json::Value>,
        out: &mut BTreeMap<String, serde_json::Value>,
    ) {
        for field in fields {
            if field.kind == kite_site::schema::field_type::SECTION {
                collect_defaults(&field.fields, stored, out);
                continue;
            }
            if let Some(val) = stored.get(&field.key) {
                out.insert(field.key.clone(), val.clone());
            } else if let Some(def) = &field.default {
                out.insert(field.key.clone(), crate::render::inject::json_of(def));
            }
        }
    }
    let mut out = BTreeMap::new();
    collect_defaults(schema, stored, &mut out);
    for (k, v) in stored {
        out.entry(k.clone()).or_insert_with(|| v.clone());
    }
    out
}

/// Validates that a `build_complete` emitted path stays inside `plugins/<id>/`.
pub fn within(id: &str, name: &str) -> Result<String, String> {
    if name.is_empty() || name.contains('\\') || name.starts_with('/') {
        return Err(format!(
            "build_complete wrote {name:?}, which is not a path under {}/{id}/",
            plugin::DIR
        ));
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in name.split('/') {
        match seg {
            "" | "." => continue,
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!(
                        "build_complete wrote {name:?}, which is not a path under {}/{id}/",
                        plugin::DIR
                    ));
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err(format!(
            "build_complete wrote {name:?}, which is not a path under {}/{id}/",
            plugin::DIR
        ));
    }
    Ok(format!("{}/{id}/{}", plugin::DIR, parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_refuses_path_escape_and_accepts_nested_paths() {
        assert_eq!(
            within("search", "index.json").unwrap(),
            "plugins/search/index.json"
        );
        assert_eq!(
            within("search", "sub/data.json").unwrap(),
            "plugins/search/sub/data.json"
        );
        assert!(within("search", "").is_err());
        assert!(within("search", ".").is_err());
        assert!(within("search", "..").is_err());
        assert!(within("search", "../../outside.json").is_err());
        assert!(within("search", "/etc/passwd").is_err());
        assert!(within("search", r"a\b.json").is_err());
    }

    #[test]
    fn host_state_alloc_read_write_and_cap() {
        let mut s = HostState::new();
        let off = s.alloc_bytes(b"hello world").unwrap();
        assert_eq!(s.block_len(off), 11);
        assert_eq!(s.read_slice(off, 5), Some(&b"hello"[..]));
        assert_eq!(s.read_slice(off + 6, 5), Some(&b"world"[..]));
        s.write_slice(off, b"HELLO");
        assert_eq!(s.read_block(off), Some(&b"HELLO world"[..]));
        s.free(off);
        assert_eq!(s.block_len(off), 0);
        // Oversized allocation is refused cleanly.
        assert!(s.alloc((MAX_HOST_ALLOC_BYTES as u64) + 1).is_err());
    }

    /// Encodes a minimal valid WASM binary from section `(id, payload)` pairs.
    fn encode_wasm(sections: &[(u8, Vec<u8>)]) -> Vec<u8> {
        fn push_u32(out: &mut Vec<u8>, mut v: u32) {
            loop {
                let mut byte = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    byte |= 0x80;
                }
                out.push(byte);
                if v == 0 {
                    break;
                }
            }
        }
        let mut out = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
        for (id, payload) in sections {
            out.push(*id);
            push_u32(&mut out, payload.len() as u32);
            out.extend_from_slice(payload);
        }
        out
    }

    fn wasm_str(out: &mut Vec<u8>, s: &str) {
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    }

    /// Builds a tiny valid WASM module exporting `transform_markdown() -> i32`
    /// that returns a static JSON payload via `extism:host/env` `alloc` +
    /// `store_u8` + `output_set`.
    fn static_output_wasm(export_name: &str, json_out: &[u8]) -> Vec<u8> {
        // Types:
        // 0: (i64) -> (i64)          [alloc]
        // 1: (i64, i32) -> ()        [store_u8]
        // 2: (i64, i64) -> ()        [output_set]
        // 3: () -> (i32)             [hook]
        let type_sec = vec![
            4, // 4 types
            0x60, 1, 0x7e, 1, 0x7e, // type 0
            0x60, 2, 0x7e, 0x7f, 0, // type 1
            0x60, 2, 0x7e, 0x7e, 0, // type 2
            0x60, 0, 1, 0x7f, // type 3
        ];
        // Imports: alloc (fn 0), store_u8 (fn 1), output_set (fn 2)
        let mut imp_sec = vec![3];
        for (name, ty) in [("alloc", 0u8), ("store_u8", 1), ("output_set", 2)] {
            wasm_str(&mut imp_sec, "extism:host/env");
            wasm_str(&mut imp_sec, name);
            imp_sec.push(0x00); // func import
            imp_sec.push(ty);
        }
        // Function section: 1 defined func (fn 3) of type 3
        let func_sec = vec![1, 3];
        // Export section: export_name -> fn 3
        let mut exp_sec = vec![1];
        wasm_str(&mut exp_sec, export_name);
        exp_sec.push(0x00);
        exp_sec.push(3);
        // Code section:
        // local 0: i64 (ptr)
        // ptr = alloc(len)
        // for (i, b) in json_out: store_u8(ptr + i, b)
        // output_set(ptr, len)
        // return 0
        fn push_s64(out: &mut Vec<u8>, mut v: i64) {
            loop {
                let mut byte = (v & 0x7f) as u8;
                v >>= 7;
                let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
                if !done {
                    byte |= 0x80;
                }
                out.push(byte);
                if done {
                    break;
                }
            }
        }
        let mut body = vec![
            1, 1, 0x7e, // 1 local of type i64
            0x42, // i64.const len
        ];
        push_s64(&mut body, json_out.len() as i64);
        body.extend_from_slice(&[
            0x10, 0, // call alloc
            0x21, 0, // local.set 0
        ]);
        for (i, &b) in json_out.iter().enumerate() {
            body.extend_from_slice(&[0x20, 0, 0x42]);
            push_s64(&mut body, i as i64);
            body.extend_from_slice(&[0x7c, 0x41]); // i64.add, i32.const
            push_s64(&mut body, b as i64);
            body.extend_from_slice(&[0x10, 1]); // call store_u8
        }
        body.extend_from_slice(&[0x20, 0, 0x42]);
        push_s64(&mut body, json_out.len() as i64);
        body.extend_from_slice(&[
            0x10, 2, // call output_set
            0x41, 0,    // i32.const 0
            0x0b, // end
        ]);
        let mut code_sec = vec![1];
        let mut len = body.len() as u32;
        loop {
            let mut byte = (len & 0x7f) as u8;
            len >>= 7;
            if len != 0 {
                byte |= 0x80;
            }
            code_sec.push(byte);
            if len == 0 {
                break;
            }
        }
        code_sec.extend_from_slice(&body);
        encode_wasm(&[
            (1, type_sec),
            (2, imp_sec),
            (3, func_sec),
            (7, exp_sec),
            (10, code_sec),
        ])
    }

    /// Builds a WASM module whose `transform_markdown` loops forever.
    fn spin_wasm() -> Vec<u8> {
        let type_sec = vec![1, 0x60, 0, 1, 0x7f];
        let func_sec = vec![1, 0];
        let mut exp_sec = vec![1];
        wasm_str(&mut exp_sec, "transform_markdown");
        exp_sec.push(0x00);
        exp_sec.push(0);
        // loop (void) br 0 end; i32.const 0; end
        let body = vec![0, 0x03, 0x40, 0x0c, 0x00, 0x0b, 0x41, 0x00, 0x0b];
        let mut code_sec = vec![1, body.len() as u8];
        code_sec.extend_from_slice(&body);
        encode_wasm(&[(1, type_sec), (3, func_sec), (7, exp_sec), (10, code_sec)])
    }

    /// Builds a WASM module whose `transform_markdown` calls `extism:host/env.http_request`.
    fn fetch_wasm() -> Vec<u8> {
        let type_sec = vec![
            2, 0x60, 2, 0x7e, 0x7e, 1, 0x7e, // type 0: (i64, i64) -> i64
            0x60, 0, 1, 0x7f, // type 1: () -> i32
        ];
        let mut imp_sec = vec![1];
        wasm_str(&mut imp_sec, "extism:host/env");
        wasm_str(&mut imp_sec, "http_request");
        imp_sec.push(0x00);
        imp_sec.push(0);
        let func_sec = vec![1, 1];
        let mut exp_sec = vec![1];
        wasm_str(&mut exp_sec, "transform_markdown");
        exp_sec.push(0x00);
        exp_sec.push(1);
        let body = vec![0, 0x42, 0, 0x42, 0, 0x10, 0, 0x1a, 0x41, 0, 0x0b];
        let mut code_sec = vec![1, body.len() as u8];
        code_sec.extend_from_slice(&body);
        encode_wasm(&[
            (1, type_sec),
            (2, imp_sec),
            (3, func_sec),
            (7, exp_sec),
            (10, code_sec),
        ])
    }

    fn temp_plugin_dir(wasm: &[u8], hooks: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let pdir = dir.path().join(plugin::DIR).join("demo");
        std::fs::create_dir_all(&pdir).unwrap();
        let hooks_yaml: String = hooks.iter().map(|h| format!("  - {h}\n")).collect();
        std::fs::write(
            pdir.join(plugin::MANIFEST),
            format!("apiVersion: kite/plugin/v1\nid: demo\nname: Demo\nversion: 1.0.0\nhooks:\n{hooks_yaml}"),
        )
        .unwrap();
        std::fs::write(pdir.join(plugin::WASM), wasm).unwrap();
        dir
    }

    #[test]
    fn validate_module_checks_bytes_and_exports() {
        let bytes = static_output_wasm("transform_markdown", br#"{"markdown":"hi"}"#);
        let module = compile(&bytes).unwrap();
        module
            .check_exports(&["transform_markdown".to_owned()])
            .unwrap();

        let err = module
            .check_exports(&["transform_html".to_owned()])
            .unwrap_err();
        assert!(err.contains("transform_html"), "{err}");

        assert!(compile(b"not wasm").is_err());
    }

    #[test]
    fn wasm_runner_executes_markdown_and_enforces_sandbox() {
        let dir = temp_plugin_dir(
            &static_output_wasm("transform_markdown", br#"{"markdown":"rewritten!"}"#),
            &["transform_markdown"],
        );
        let runner = PluginRunner::open(dir.path(), "demo", &BTreeMap::new(), HookSite::default())
            .unwrap()
            .unwrap();
        let out = runner
            .transform_markdown(&HookPage::default(), "original")
            .unwrap();
        assert_eq!(out, "rewritten!");

        // Infinite loop hits fuel limit without hanging.
        let spin_dir = temp_plugin_dir(&spin_wasm(), &["transform_markdown"]);
        let spin_runner = PluginRunner::open(
            spin_dir.path(),
            "demo",
            &BTreeMap::new(),
            HookSite::default(),
        )
        .unwrap()
        .unwrap();
        let err = spin_runner
            .transform_markdown(&HookPage::default(), "x")
            .unwrap_err();
        assert!(err.contains("plugin demo"), "{err}");
        assert!(err.contains("CPU"), "{err}");

        // HTTP request is refused cleanly.
        let fetch_dir = temp_plugin_dir(&fetch_wasm(), &["transform_markdown"]);
        let fetch_runner = PluginRunner::open(
            fetch_dir.path(),
            "demo",
            &BTreeMap::new(),
            HookSite::default(),
        )
        .unwrap()
        .unwrap();
        let err = fetch_runner
            .transform_markdown(&HookPage::default(), "x")
            .unwrap_err();
        assert!(err.contains("plugin demo"), "{err}");
        assert!(err.contains("not allowed"), "{err}");
    }

    #[test]
    fn real_go_testguest_end_to_end() {
        let Ok(path) = std::env::var("KITE_TESTGUEST_WASM") else {
            return;
        };
        let wasm_bytes = std::fs::read(&path).expect("read KITE_TESTGUEST_WASM");

        // 1. Validate exports + reject missing export.
        let module = compile(&wasm_bytes).unwrap();
        module
            .check_exports(&[
                "transform_markdown".to_owned(),
                "transform_html".to_owned(),
                "build_complete".to_owned(),
            ])
            .unwrap();
        assert!(
            module
                .check_exports(&["transform_nothing".to_owned()])
                .is_err()
        );

        let dir = temp_plugin_dir(
            &wasm_bytes,
            &["transform_markdown", "transform_html", "build_complete"],
        );
        let site = HookSite {
            title: "Notes".to_owned(),
            ..HookSite::default()
        };
        let mut settings = BTreeMap::new();
        settings.insert("sign".to_owned(), serde_json::json!("seen"));

        let runner = PluginRunner::open(dir.path(), "demo", &settings, site.clone())
            .unwrap()
            .unwrap();

        // 2. transform_markdown rewrites :kite: and leaves untouched text alone.
        let page = HookPage {
            url: "/posts/hello/".to_owned(),
            permalink: "https://example.com/posts/hello/".to_owned(),
            kind: "single".to_owned(),
            title: "Hello".to_owned(),
            id: "01J8KQ2P3R4S5T6V7W8X9YZ000".to_owned(),
            type_: "post".to_owned(),
            ..HookPage::default()
        };
        assert_eq!(
            runner.transform_markdown(&page, "Look, :kite:!").unwrap(),
            "Look, a kite at /posts/hello/!"
        );
        assert_eq!(
            runner.transform_markdown(&page, "Nothing to see.").unwrap(),
            "Nothing to see."
        );

        // 3. transform_html injects signed meta tag.
        let html = runner
            .transform_html(&page, "<html><head></head><body></body></html>")
            .unwrap();
        assert!(
            html.contains(r#"<meta name="signed" content="seen single /posts/hello/"></head>"#),
            "{html}"
        );

        // 4. Concurrency across threads.
        std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let runner = &runner;
                    s.spawn(move || {
                        let url = format!("/posts/{i}/");
                        let p = HookPage {
                            url: url.clone(),
                            kind: "single".to_owned(),
                            ..HookPage::default()
                        };
                        let out = runner.transform_html(&p, "<head></head>").unwrap();
                        assert!(out.contains(&url), "{out}");
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap();
            }
        });

        // 5. build_complete emits index.json + deterministic chance.txt across 2 runs.
        let pages = vec![
            BuiltPage {
                page: page.clone(),
                excerpt: String::new(),
                text: "Cherry trees\nThey bloom.".to_owned(),
            },
            BuiltPage {
                page: HookPage {
                    url: "/".to_owned(),
                    kind: "home".to_owned(),
                    title: "Notes".to_owned(),
                    ..HookPage::default()
                },
                excerpt: String::new(),
                text: String::new(),
            },
        ];
        let run1: BTreeMap<String, Vec<u8>> =
            runner.build_complete(&pages).unwrap().into_iter().collect();
        let run2: BTreeMap<String, Vec<u8>> =
            runner.build_complete(&pages).unwrap().into_iter().collect();
        let idx: Vec<serde_json::Value> =
            serde_json::from_slice(run1.get("plugins/demo/index.json").unwrap()).unwrap();
        assert_eq!(idx.len(), 1);
        assert_eq!(idx[0]["url"], "/posts/hello/");
        assert_eq!(idx[0]["text"], "Cherry trees\nThey bloom.");
        assert_eq!(
            run1.get("plugins/demo/chance.txt"),
            run2.get("plugins/demo/chance.txt"),
            "deterministic WASI clock + random must produce identical files"
        );

        // 6. Escape path refused.
        let mut esc_settings = BTreeMap::new();
        esc_settings.insert("mode".to_owned(), serde_json::json!("escape"));
        let esc = PluginRunner::open(dir.path(), "demo", &esc_settings, site.clone())
            .unwrap()
            .unwrap();
        let err = esc.build_complete(&pages).unwrap_err();
        assert!(err.contains("../../outside.json"), "{err}");

        // 7. Fail, fetch, and spin modes all fail cleanly naming the plugin.
        for (mode, want) in [
            ("fail", "refused on purpose"),
            ("fetch", "not allowed"),
            ("spin", "CPU"),
        ] {
            let mut s = BTreeMap::new();
            s.insert("mode".to_owned(), serde_json::json!(mode));
            let r = PluginRunner::open(dir.path(), "demo", &s, site.clone())
                .unwrap()
                .unwrap();
            let err = r.transform_markdown(&page, "text").unwrap_err();
            assert!(
                err.contains("plugin demo") && err.contains(want),
                "mode={mode}: {err}"
            );
        }
    }

    #[test]
    fn build_and_live_site_run_wasm_hooks_and_publish_assets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("content/posts")).unwrap();
        std::fs::write(
            root.join("kite.yaml"),
            "site:\n  title: Test\n  baseURL: https://example.com\nplugins:\n  enabled:\n    - demo\n",
        )
        .unwrap();
        std::fs::write(
            root.join("content/posts/hello.md"),
            "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ001\ntitle: Hello\nstatus: published\npublishedAt: 2025-01-01T00:00:00Z\n---\n\nOriginal body\n",
        )
        .unwrap();

        let pdir = root.join(plugin::DIR).join("demo");
        std::fs::create_dir_all(pdir.join(plugin::ASSETS)).unwrap();
        std::fs::write(
            pdir.join(plugin::MANIFEST),
            "apiVersion: kite/plugin/v1\nid: demo\nname: Demo\nversion: 1.0.0\nhooks:\n  - build_complete\n",
        )
        .unwrap();
        let wasm_bytes = static_output_wasm(
            "build_complete",
            br#"{"files":[{"path":"index.json","content":"[{\"ok\":true}]"}]}"#,
        );
        std::fs::write(pdir.join(plugin::WASM), &wasm_bytes).unwrap();
        std::fs::write(
            pdir.join(plugin::ASSETS).join("widget.js"),
            "console.log(1);",
        )
        .unwrap();

        // 1. Static build emits both plugin assets and `build_complete` files.
        let out_dir = root.join("public");
        crate::build::perform(root, Some(&out_dir), false).unwrap();
        assert_eq!(
            std::fs::read_to_string(out_dir.join("plugins/demo/widget.js")).unwrap(),
            "console.log(1);"
        );
        assert_eq!(
            std::fs::read_to_string(out_dir.join("plugins/demo/index.json")).unwrap(),
            r#"[{"ok":true}]"#
        );

        // 2. Live preview `Site` serves both `build_complete` extras and plugin assets.
        let site = crate::render::site::Site::open(root).unwrap();
        let extra = site.extra("/plugins/demo/index.json").unwrap();
        assert_eq!(extra.content_type, "application/json; charset=utf-8");
        assert_eq!(extra.body.as_ref(), br#"[{"ok":true}]"#);
        let asset = site.static_file("/plugins/demo/widget.js").unwrap();
        assert_eq!(asset.body.as_ref(), b"console.log(1);");
    }
}
