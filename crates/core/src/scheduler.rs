use crate::config::{CompressionMode, OptimizeConfig};
use crate::engine::{OptimizeOutcome, optimize_file_with_output};
use crate::io_safe::resolve_batch_output_paths;
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Unique identifier for a queued optimization job.
pub type JobId = u64;

/// Input descriptor for a single background optimization task.
#[derive(Debug, Clone)]
pub struct JobRequest {
    pub id: JobId,
    pub path: PathBuf,
    pub root_dir: Option<PathBuf>,
}

/// Real-time lifecycle events emitted from the background scheduler to the UI thread.
#[derive(Debug, Clone)]
pub enum JobEvent {
    Started { id: JobId },
    Finished { id: JobId, outcome: OptimizeOutcome },
    Failed { id: JobId, error: String },
    Cancelled { id: JobId },
    BatchCompleted { cancelled: bool },
}

/// Handle to an active optimization batch running on a shared `rayon` thread pool.
pub struct BatchHandle {
    cancel_flag: Arc<AtomicBool>,
    events_rx: Receiver<JobEvent>,
    done_signal: Arc<(Mutex<bool>, Condvar)>,
    join_handle: Option<JoinHandle<()>>,
}

impl BatchHandle {
    /// Requests graceful cancellation of remaining queued tasks.
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }

    /// Cancels remaining queued tasks and waits up to `timeout` for in-flight writes to settle
    /// cleanly on shutdown, preventing stray `.oxtmp` artifacts.
    pub fn cancel_and_wait(&mut self, timeout: Duration) {
        self.cancel();
        let (lock, cvar) = &*self.done_signal;
        let deadline = Instant::now() + timeout;
        let mut finished = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !*finished {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (guard, wait_res) = cvar
                .wait_timeout(finished, remaining)
                .unwrap_or_else(|e| e.into_inner());
            finished = guard;
            if wait_res.timed_out() {
                break;
            }
        }
        let is_done = *finished;
        drop(finished);

        if is_done && let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }

    /// Non-blocking iterator draining all currently available events for the UI frame.
    pub fn try_iter(&self) -> impl Iterator<Item = JobEvent> + '_ {
        self.events_rx.try_iter()
    }
}

/// Lightweight RAII semaphore bounding concurrent in-flight files in lossy mode so high-core CPUs
/// do not decode 16+ large RGBA images simultaneously while inner `imagequant`/`oxipng` passes
/// still utilize the entire shared `rayon` pool.
struct ConcurrencyLimiter {
    state: Mutex<usize>,
    cvar: Condvar,
}

impl ConcurrencyLimiter {
    fn new(max_inflight: usize) -> Self {
        Self {
            state: Mutex::new(max_inflight.max(1)),
            cvar: Condvar::new(),
        }
    }

    fn acquire(&self) -> LimiterPermit<'_> {
        let mut avail = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while *avail == 0 {
            avail = self.cvar.wait(avail).unwrap_or_else(|e| e.into_inner());
        }
        *avail -= 1;
        LimiterPermit { limiter: self }
    }
}

struct LimiterPermit<'a> {
    limiter: &'a ConcurrencyLimiter,
}

impl Drop for LimiterPermit<'_> {
    fn drop(&mut self) {
        let mut avail = self.limiter.state.lock().unwrap_or_else(|e| e.into_inner());
        *avail += 1;
        self.limiter.cvar.notify_one();
    }
}

/// Spawns a non-blocking optimization batch using a dedicated `rayon::ThreadPool`.
///
/// Pre-resolves collision-free destination paths across the batch and runs the outer file loop,
/// `imagequant`, and `oxipng`'s internal rayon passes inside the same pool to prevent oversubscription.
pub fn start_batch(
    jobs: Vec<JobRequest>,
    cfg: OptimizeConfig,
    on_notify: Arc<dyn Fn() + Send + Sync>,
) -> Result<BatchHandle, std::io::Error> {
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let done_signal = Arc::new((Mutex::new(false), Condvar::new()));
    let (tx, rx) = mpsc::channel::<JobEvent>();

    let cancel_bg = Arc::clone(&cancel_flag);
    let done_bg = Arc::clone(&done_signal);
    let threads = cfg.effective_threads();

    let join_handle = thread::Builder::new()
        .name("oxislim-scheduler".to_string())
        .spawn(move || {
            run_batch_worker(jobs, cfg, threads, cancel_bg, tx, on_notify);
            let (lock, cvar) = &*done_bg;
            let mut finished = lock.lock().unwrap_or_else(|e| e.into_inner());
            *finished = true;
            cvar.notify_all();
        })?;

    Ok(BatchHandle {
        cancel_flag,
        events_rx: rx,
        done_signal,
        join_handle: Some(join_handle),
    })
}

fn emit(tx: &Sender<JobEvent>, notify: &Arc<dyn Fn() + Send + Sync>, event: JobEvent) {
    let _ = tx.send(event);
    notify();
}

fn run_batch_worker(
    jobs: Vec<JobRequest>,
    cfg: OptimizeConfig,
    threads: usize,
    cancel: Arc<AtomicBool>,
    tx: Sender<JobEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    // Pre-compute collision-free output paths so concurrent workers in flat directory mode
    // never race on or silently overwrite duplicate filenames.
    let path_pairs: Vec<(PathBuf, Option<PathBuf>)> = jobs
        .iter()
        .map(|j| (j.path.clone(), j.root_dir.clone()))
        .collect();
    let planned_outputs = match resolve_batch_output_paths(&path_pairs, &cfg) {
        Ok(paths) => paths,
        Err(err) => {
            let msg = err.to_string();
            for job in jobs {
                emit(
                    &tx,
                    &notify,
                    JobEvent::Failed {
                        id: job.id,
                        error: msg.clone(),
                    },
                );
            }
            emit(&tx, &notify, JobEvent::BatchCompleted { cancelled: false });
            return;
        }
    };

    let planned_jobs: Vec<(JobRequest, PathBuf)> = jobs.into_iter().zip(planned_outputs).collect();

    // Bound simultaneous in-flight RGBA decodes in lossy mode to keep peak RAM & random disk I/O low.
    let lossy_limiter =
        (cfg.mode == CompressionMode::Lossy).then(|| ConcurrencyLimiter::new(threads.clamp(1, 4)));

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("oxislim-worker-{i}"))
        .build();

    let run_work = || {
        planned_jobs.into_par_iter().for_each(|(job, output_path)| {
            if cancel.load(Ordering::SeqCst) {
                emit(&tx, &notify, JobEvent::Cancelled { id: job.id });
                return;
            }

            let _permit = lossy_limiter.as_ref().map(ConcurrencyLimiter::acquire);

            if cancel.load(Ordering::SeqCst) {
                emit(&tx, &notify, JobEvent::Cancelled { id: job.id });
                return;
            }

            emit(&tx, &notify, JobEvent::Started { id: job.id });

            match optimize_file_with_output(
                &job.path,
                job.root_dir.as_deref(),
                Some(&output_path),
                &cfg,
            ) {
                Ok(outcome) => {
                    emit(
                        &tx,
                        &notify,
                        JobEvent::Finished {
                            id: job.id,
                            outcome,
                        },
                    );
                }
                Err(err) => {
                    emit(
                        &tx,
                        &notify,
                        JobEvent::Failed {
                            id: job.id,
                            error: err.to_string(),
                        },
                    );
                }
            }
        });
    };

    match pool {
        Ok(pool) => pool.install(run_work),
        Err(_) => run_work(),
    }

    let was_cancelled = cancel.load(Ordering::SeqCst);
    emit(
        &tx,
        &notify,
        JobEvent::BatchCompleted {
            cancelled: was_cancelled,
        },
    );
}
