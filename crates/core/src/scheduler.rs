use crate::config::OptimizeConfig;
use crate::engine::{OptimizeOutcome, optimize_file};
use crossbeam_channel::{Receiver, Sender};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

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
}

impl BatchHandle {
    /// Requests graceful cancellation of remaining queued tasks.
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }

    /// Non-blocking iterator draining all currently available events for the UI frame.
    pub fn try_iter(&self) -> impl Iterator<Item = JobEvent> + '_ {
        self.events_rx.try_iter()
    }
}

/// Spawns a non-blocking optimization batch using a dedicated `rayon::ThreadPool`.
///
/// Running both the outer file loop and `oxipng`'s internal rayon passes inside the same pool
/// prevents thread oversubscription while keeping 1 core free for smooth UI repainting.
pub fn start_batch(
    jobs: Vec<JobRequest>,
    cfg: OptimizeConfig,
    on_notify: Arc<dyn Fn() + Send + Sync>,
) -> BatchHandle {
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let (tx, rx) = crossbeam_channel::unbounded::<JobEvent>();

    let cancel_bg = Arc::clone(&cancel_flag);
    let threads = cfg.effective_threads();

    thread::Builder::new()
        .name("oxislim-scheduler".to_string())
        .spawn(move || {
            run_batch_worker(jobs, cfg, threads, cancel_bg, tx, on_notify);
        })
        .expect("failed to spawn oxislim-scheduler thread");

    BatchHandle {
        cancel_flag,
        events_rx: rx,
    }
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
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("oxislim-worker-{i}"))
        .build();

    let run_work = || {
        jobs.into_par_iter().for_each(|job| {
            if cancel.load(Ordering::SeqCst) {
                emit(&tx, &notify, JobEvent::Cancelled { id: job.id });
                return;
            }

            emit(&tx, &notify, JobEvent::Started { id: job.id });

            match optimize_file(&job.path, job.root_dir.as_deref(), &cfg) {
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
