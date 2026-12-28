//! A small persistent worker pool for the audio engine: the tracks of one block rendered
//! across the cores, as Logic spreads its tracks over its audio threads.
//!
//! The workers are spawned once (`start`, never from the audio callback) and then wait for
//! work: a short spin, a few yields, then a park. `Pool::run` hands out the block's jobs by an
//! atomic counter (the calling thread takes jobs too) and returns once every job is done; no
//! locks and no allocation on that path. One block at a time: a second caller while a run is
//! under way (an offline bounce during playback) runs its jobs on its own thread.

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// At most this many workers (besides the calling thread).
pub const MAX_WORKERS: usize = 6;

/// How long an idle worker spins before it yields, and yields before it parks (short, so a
/// waiting worker never starves the audio thread or the UI on a small CPU).
const SPIN: Duration = Duration::from_micros(30);
const YIELD: Duration = Duration::from_micros(120);

type Job<'a> = &'a (dyn Fn(usize) + Sync);

pub struct Pool {
    /// (generation << 32) | (jobs << 16) | next job.
    claim: AtomicU64,
    /// The current run's job (a pointer to the caller's `&dyn Fn`, alive until `run` returns).
    job: AtomicPtr<Job<'static>>,
    done: AtomicUsize,
    busy: AtomicBool,
    threads: OnceLock<Vec<std::thread::Thread>>,
}

static POOL: OnceLock<Option<&'static Pool>> = OnceLock::new();

/// The pool if it was started with workers (None: render serially).
pub fn get() -> Option<&'static Pool> {
    POOL.get().copied().flatten()
}

/// Starts the pool once: `workers` threads (capped at MAX_WORKERS). With 0 (a one-core
/// machine), or when no worker thread can be spawned, there is no pool and `get` stays None.
/// `init` runs first on each worker (e.g. to raise its scheduling priority).
pub fn start(workers: usize, init: Option<fn()>) -> Option<&'static Pool> {
    *POOL.get_or_init(|| {
        let p = build(workers, init);
        (p.workers() > 0).then_some(p)
    })
}

/// A pool of its own with `workers` threads (as many as could be spawned; it lives on).
pub fn build(workers: usize, init: Option<fn()>) -> &'static Pool {
    let n = workers.min(MAX_WORKERS);
    let p: &'static Pool = Box::leak(Box::new(Pool { claim: AtomicU64::new(0), job: AtomicPtr::new(std::ptr::null_mut()), done: AtomicUsize::new(0), busy: AtomicBool::new(false), threads: OnceLock::new() }));
    let mut threads = Vec::with_capacity(n);
    for k in 0..n {
        let spawned = std::thread::Builder::new().name(format!("audio-worker-{k}")).spawn(move || {
            flush_denormals();
            if let Some(f) = init {
                f();
            }
            p.worker();
        });
        // (a thread that can't be spawned: fewer workers, none at worst)
        match spawned {
            Ok(h) => threads.push(h.thread().clone()),
            Err(_) => break,
        }
    }
    let _ = p.threads.set(threads);
    p
}

/// Flush-to-zero and denormals-are-zero on this thread: reverb and filter tails decaying
/// into denormal numbers otherwise cost many times the CPU (older machines most). x86 /
/// x86_64 (SSE's MXCSR FTZ + DAZ) and aarch64 (FPCR FZ); elsewhere nothing.
#[inline]
pub fn flush_denormals() {
    #[cfg(any(target_arch = "x86_64", all(target_arch = "x86", target_feature = "sse")))]
    // SAFETY: reads and writes this thread's SSE control register only
    unsafe {
        let mut csr = 0u32;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr as *mut u32, options(nostack, preserves_flags));
        if csr & 0x8040 != 0x8040 {
            csr |= 0x8040;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &csr as *const u32, options(nostack, readonly, preserves_flags));
        }
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: sets this thread's FPCR.FZ only
    unsafe {
        let mut f: u64;
        std::arch::asm!("mrs {}, fpcr", out(reg) f, options(nomem, nostack, preserves_flags));
        if f & (1 << 24) == 0 {
            f |= 1 << 24;
            std::arch::asm!("msr fpcr, {}", in(reg) f, options(nomem, nostack, preserves_flags));
        }
    }
}

/// The worker count for this machine: one fewer than its cores, capped (one core: none, two:
/// one). LG_AUDIO_WORKERS sets it (0: always serial).
pub fn default_workers() -> usize {
    workers_for(std::thread::available_parallelism().map_or(1, |n| n.get()), std::env::var("LG_AUDIO_WORKERS").ok().and_then(|v| v.trim().parse().ok()))
}

fn workers_for(cores: usize, forced: Option<usize>) -> usize {
    forced.unwrap_or(cores.saturating_sub(1)).min(MAX_WORKERS)
}

impl Pool {
    pub fn workers(&self) -> usize {
        self.threads.get().map_or(0, Vec::len)
    }

    /// Runs `f(0)`, `f(1)` … `f(n - 1)`, each once, across the workers and this thread;
    /// returns when all have finished.
    pub fn run(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        if n == 0 {
            return;
        }
        if n > 0xFFFF || self.busy.swap(true, Ordering::Acquire) {
            (0..n).for_each(f);
            return;
        }
        let job: Job<'_> = f;
        // (the pointer is only followed by a worker that claimed one of this run's jobs, and
        // this run waits for all of them)
        self.job.store(&job as *const Job<'_> as *mut Job<'static>, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
        let g = (self.claim.load(Ordering::Relaxed) >> 32).wrapping_add(1) & 0xFFFF_FFFF;
        self.claim.store((g << 32) | ((n as u64) << 16), Ordering::Release);
        for t in self.threads.get().into_iter().flatten() {
            t.unpark();
        }
        self.take_jobs(g as u32);
        let t0 = Instant::now();
        let mut k = 0u32;
        while self.done.load(Ordering::Acquire) < n {
            k = k.wrapping_add(1);
            if k % 64 != 0 || t0.elapsed() < SPIN {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        self.busy.store(false, Ordering::Release);
    }

    /// Takes this run's jobs (`g`: its generation) until none are left.
    fn take_jobs(&self, g: u32) {
        loop {
            let c = self.claim.load(Ordering::Acquire);
            let (cg, n, i) = ((c >> 32) as u32, (c >> 16) & 0xFFFF, c & 0xFFFF);
            if cg != g || i >= n {
                return;
            }
            if self.claim.compare_exchange_weak(c, c + 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
                continue;
            }
            // SAFETY: job `i` of generation `g` is claimed, so that run is still waiting and its
            // `job` pointer (stored before the claim word) is alive.
            let f = unsafe { *self.job.load(Ordering::Acquire) };
            // (a panicking job must not leave the caller waiting)
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(i as usize)));
            self.done.fetch_add(1, Ordering::Release);
        }
    }

    fn worker(&self) {
        let mut seen = (self.claim.load(Ordering::Acquire) >> 32) as u32;
        loop {
            let t0 = Instant::now();
            let mut k = 0u32;
            let g = loop {
                let g = (self.claim.load(Ordering::Acquire) >> 32) as u32;
                if g != seen {
                    break g;
                }
                k = k.wrapping_add(1);
                if k % 64 != 0 {
                    std::hint::spin_loop();
                    continue;
                }
                let idle = t0.elapsed();
                if idle < SPIN {
                    std::hint::spin_loop();
                } else if idle < YIELD {
                    std::thread::yield_now();
                } else {
                    // (`run` unparks after publishing, so a wake-up is never missed)
                    std::thread::park();
                }
            };
            seen = g;
            self.take_jobs(g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn denormals_flush_to_zero() {
        std::thread::spawn(|| {
            let tiny = std::hint::black_box(1e-30f32);
            assert!(tiny * std::hint::black_box(1e-10f32) != 0.0, "denormal before");
            flush_denormals();
            let x = std::hint::black_box(1e-30f32) * std::hint::black_box(1e-10f32);
            if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
                assert_eq!(x, 0.0);
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn small_machines_get_few_workers_or_none() {
        assert_eq!(workers_for(1, None), 0);
        assert_eq!(workers_for(2, None), 1);
        assert_eq!(workers_for(8, None), MAX_WORKERS.min(7));
        assert_eq!(workers_for(64, None), MAX_WORKERS);
        assert_eq!(workers_for(8, Some(0)), 0);
    }

    #[test]
    fn no_workers_runs_everything_on_the_caller() {
        let p = build(0, None);
        assert_eq!(p.workers(), 0);
        let me = std::thread::current().id();
        let hits: Vec<AtomicU32> = (0..10).map(|_| AtomicU32::new(0)).collect();
        p.run(10, &|i| {
            assert_eq!(std::thread::current().id(), me);
            hits[i].fetch_add(1, Ordering::Relaxed);
        });
        assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
    }

    #[test]
    fn one_worker_as_on_two_cores() {
        let p = build(1, None);
        assert_eq!(p.workers(), 1);
        let total = AtomicU32::new(0);
        for _ in 0..500 {
            p.run(5, &|_| {
                total.fetch_add(1, Ordering::Relaxed);
            });
        }
        assert_eq!(total.load(Ordering::Relaxed), 2500);
    }

    #[test]
    fn every_job_runs_once_per_run() {
        let p = build(3, None);
        assert!(p.workers() >= 1);
        let hits: Vec<AtomicU32> = (0..40).map(|_| AtomicU32::new(0)).collect();
        for round in 0..2000 {
            let n = 1 + round % 40;
            p.run(n, &|i| {
                hits[i].fetch_add(1, Ordering::Relaxed);
            });
        }
        // job i ran in every round with more than i jobs
        for (i, h) in hits.iter().enumerate() {
            let want = (0..2000).filter(|r| 1 + r % 40 > i).count() as u32;
            assert_eq!(h.load(Ordering::Relaxed), want, "job {i}");
        }
    }

    #[test]
    fn results_match_serial_and_survive_idle_parking() {
        let p = build(3, None);
        let work = |i: usize| (0..2000).fold(i as f32, |a, k| (a * 1.0001 + k as f32).sin());
        let want: Vec<f32> = (0..24).map(work).collect();
        for pause in [0u64, 2, 0, 5] {
            std::thread::sleep(Duration::from_millis(pause));
            let out: Vec<AtomicU32> = (0..24).map(|_| AtomicU32::new(0)).collect();
            p.run(24, &|i| out[i].store(work(i).to_bits(), Ordering::Relaxed));
            let got: Vec<f32> = out.iter().map(|x| f32::from_bits(x.load(Ordering::Relaxed))).collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn a_second_caller_runs_its_jobs_itself() {
        let p = build(3, None);
        let total = AtomicU32::new(0);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    for _ in 0..300 {
                        p.run(8, &|_| {
                            total.fetch_add(1, Ordering::Relaxed);
                        });
                    }
                });
            }
        });
        assert_eq!(total.load(Ordering::Relaxed), 3 * 300 * 8);
    }

    #[test]
    fn a_panicking_job_does_not_hang_the_run() {
        let p = build(3, None);
        let ran = AtomicU32::new(0);
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        p.run(6, &|i| {
            ran.fetch_add(1, Ordering::Relaxed);
            if i == 2 {
                panic!("job 2");
            }
        });
        std::panic::set_hook(prev);
        assert_eq!(ran.load(Ordering::Relaxed), 6);
    }
}
