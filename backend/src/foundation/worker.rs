//! Where everything that may block runs: files, the database, downloads, every call to the `Machine`.
//!
//! The async side waits for a limited time only. Work that passes its limit is abandoned, not stopped: a
//! blocked thread cannot be. Work that had not begun by then never does. A family has three threads at most,
//! hung ones included, so that it never takes those of the others; when all three hang it answers "busy" at
//! once.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use tokio::sync::Semaphore;

use super::errors::{Error, Result};

/// Threads for blocking work, given to the runtime at start.
pub const BLOCKING_THREADS: usize = 16;
/// Threads one family may hold, whether its work runs or hangs.
// ponytail: five families hung together still leave one thread only; a pool per family if that is ever seen.
const FAMILY_THREADS: usize = 3;

/// Work that is long by nature. Each kind has its own small number of places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slow {
    /// Encoding takes a whole core.
    Pictures,
    /// Argon2 takes 64 MB each time.
    Passwords,
    Installs,
    Downloads,
}

type Hung = Arc<Mutex<HashMap<&'static str, usize>>>;

pub struct Workers {
    hung: Hung,
    families: Mutex<HashMap<&'static str, Arc<Semaphore>>>,
    pictures: Arc<Semaphore>,
    passwords: Arc<Semaphore>,
    installs: Arc<Semaphore>,
    downloads: Arc<Semaphore>,
}

impl Default for Workers {
    fn default() -> Self {
        let places = |count| Arc::new(Semaphore::new(count));
        Self {
            hung: Hung::default(),
            families: Mutex::default(),
            pictures: places(1),
            passwords: places(1),
            installs: places(1),
            downloads: places(2),
        }
    }
}

impl Workers {
    /// Runs `work` on a blocking thread and waits `limit` at most, the wait for a thread included.
    ///
    /// `family` names what hangs together, usually the concern of `Machine` that is asked. Work that writes
    /// and must not do so after its limit takes a `Deadline`.
    pub async fn run<T, E>(
        &self,
        family: &'static str,
        limit: Duration,
        work: impl FnOnce() -> std::result::Result<T, E> + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
        E: Into<Error> + Send + 'static,
    {
        const RUNNING: u8 = 0;
        const FINISHED: u8 = 1;
        const ABANDONED: u8 = 2;

        let busy = || Error::unavailable(format!("The PC does not answer about {family}. Try again."));
        if count(&self.hung, family, 0) >= FAMILY_THREADS {
            return Err(busy());
        }
        let end = tokio::time::Instant::now() + limit;
        let place = match tokio::time::timeout_at(end, self.places_of(family).acquire_owned()).await {
            Ok(place) => place?,
            Err(_) => return Err(busy()),
        };
        let state = Arc::new(AtomicU8::new(RUNNING));
        let (of_work, hung) = (state.clone(), self.hung.clone());
        // Also when the work panics or never begins: a thread that is free again is not a hung one.
        let guard = OnDrop(move || {
            if of_work.swap(FINISHED, Ordering::SeqCst) == ABANDONED {
                count(&hung, family, -1);
            }
        });
        let mut task = tokio::task::spawn_blocking(move || {
            let _held = (guard, place);
            work().map_err(Into::into)
        });
        match tokio::time::timeout_at(end, &mut task).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(panic)) => Err(Error::Failed(anyhow::anyhow!("{family}: {panic}"))),
            Err(_) => {
                // Only work still waiting for a thread obeys.
                task.abort();
                // Counted first: the work may end, and count itself out, at any moment.
                count(&self.hung, family, 1);
                if state.swap(ABANDONED, Ordering::SeqCst) == FINISHED {
                    count(&self.hung, family, -1);
                }
                log::warn!("{family}: no answer after {limit:?}, not waited for any more");
                Err(Error::refused(
                    StatusCode::GATEWAY_TIMEOUT,
                    format!("The PC did not answer in time about {family}. Try again."),
                ))
            }
        }
    }

    fn places_of(&self, family: &'static str) -> Arc<Semaphore> {
        let mut families = self.families.lock().unwrap_or_else(PoisonError::into_inner);
        families.entry(family).or_insert_with(|| Arc::new(Semaphore::new(FAMILY_THREADS))).clone()
    }

    /// The same for long work: waits for a place first, without a limit. An abandoned piece keeps its place
    /// until it really ends.
    pub async fn run_slow<T, E>(
        &self,
        kind: Slow,
        limit: Duration,
        work: impl FnOnce() -> std::result::Result<T, E> + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
        E: Into<Error> + Send + 'static,
    {
        let (family, places) = match kind {
            Slow::Pictures => ("pictures", &self.pictures),
            Slow::Passwords => ("passwords", &self.passwords),
            Slow::Installs => ("installs", &self.installs),
            Slow::Downloads => ("downloads", &self.downloads),
        };
        let place = places.clone().acquire_owned().await?;
        self.run(family, limit, move || {
            let _place = place;
            work()
        })
        .await
    }
}

/// Adds `change` to the hung work of a family and gives the sum.
fn count(hung: &Hung, family: &'static str, change: isize) -> usize {
    let mut hung = hung.lock().unwrap_or_else(PoisonError::into_inner);
    let number = hung.entry(family).or_default();
    *number = number.saturating_add_signed(change);
    *number
}

struct OnDrop<F: FnMut()>(F);

impl<F: FnMut()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// The moment after which a piece of work may no longer write.
///
/// A launch prepares files with a limit, then starts the emulator. A worker that comes late must not write
/// under the running game: it writes only through `commit`, and the launch calls `close` before the start.
#[derive(Debug, Clone)]
pub struct Deadline {
    end: Instant,
    is_closed: Arc<Mutex<bool>>,
}

impl Deadline {
    pub fn after(limit: Duration) -> Self {
        Self { end: Instant::now() + limit, is_closed: Arc::default() }
    }

    /// Runs the write, unless it is too late. `None`: nothing was written.
    pub fn commit<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        let is_closed = self.is_closed.lock().unwrap_or_else(PoisonError::into_inner);
        (!*is_closed && Instant::now() < self.end).then(write)
    }

    /// Waits for a write in progress. After this no write can begin.
    pub fn close(&self) {
        *self.is_closed.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{atomic::AtomicUsize, mpsc},
        thread,
    };

    use super::*;

    const SHORT: Duration = Duration::from_millis(20);
    const LONG: Duration = Duration::from_secs(5);

    fn fine() -> Result<u8> {
        Ok(7)
    }

    #[tokio::test]
    async fn work_that_ends_in_time_gives_its_answer() {
        assert_eq!(Workers::default().run("files", LONG, fine).await.unwrap(), 7);
    }

    #[tokio::test]
    async fn a_family_that_hangs_answers_busy_and_leaves_the_others_alone() {
        let workers = Workers::default();
        let mut releases = Vec::new();
        let hanging = Arc::new(AtomicUsize::new(0));
        // On a busy PC the limit may pass before the work begins: it is given up, and asked again.
        while hanging.load(Ordering::SeqCst) < FAMILY_THREADS {
            let (release, wait) = mpsc::channel::<()>();
            releases.push(release);
            let begun = hanging.clone();
            let hung = workers.run("wifi", SHORT, move || {
                begun.fetch_add(1, Ordering::SeqCst);
                let _ = wait.recv();
                fine()
            });
            assert!(hung.await.is_err());
        }
        let Err(Error::Refused { status, .. }) = workers.run("wifi", LONG, fine).await else {
            panic!("the family should be busy");
        };
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(workers.run("audio", LONG, fine).await.unwrap(), 7);

        drop(releases);
        let end = Instant::now() + LONG;
        while workers.run("wifi", LONG, fine).await.is_err() {
            assert!(Instant::now() < end, "the family never came back");
            tokio::time::sleep(SHORT).await;
        }
    }

    #[tokio::test]
    async fn work_that_panics_is_an_error_and_not_a_hung_thread() {
        let workers = Workers::default();
        for _ in 0..=FAMILY_THREADS {
            let work = || -> Result<u8> { panic!("a fault") };
            assert!(matches!(workers.run("files", LONG, work).await, Err(Error::Failed(_))));
        }
        assert_eq!(workers.run("files", LONG, fine).await.unwrap(), 7);
    }

    #[test]
    fn nothing_is_written_after_the_deadline() {
        let deadline = Deadline::after(LONG);
        assert_eq!(deadline.commit(|| 1), Some(1));
        deadline.close();
        assert_eq!(deadline.commit(|| 1), None);
        assert_eq!(Deadline::after(Duration::ZERO).commit(|| 1), None);
    }

    #[test]
    fn closing_waits_for_the_write_in_progress() {
        let deadline = Deadline::after(LONG);
        let (started, wait) = mpsc::channel();
        let of_worker = deadline.clone();
        let worker = thread::spawn(move || {
            of_worker.commit(|| {
                started.send(()).unwrap();
                thread::sleep(SHORT);
                Instant::now()
            })
        });
        wait.recv().unwrap();
        deadline.close();
        let closed = Instant::now();
        assert!(worker.join().unwrap().unwrap() <= closed);
    }

    fn small_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(BLOCKING_THREADS)
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn many_calls_at_once_of_a_family_that_hangs_leave_threads_to_the_others() {
        let runtime = small_runtime();
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let workers = Arc::new(Workers::default());
        let answer = runtime.block_on(async {
            for _ in 0..BLOCKING_THREADS * 2 {
                let (workers, wait) = (workers.clone(), wait.clone());
                tokio::spawn(async move {
                    let hang = move || {
                        let _ = wait.lock().unwrap_or_else(PoisonError::into_inner).recv();
                        fine()
                    };
                    workers.run("wifi", LONG, hang).await
                });
            }
            tokio::time::sleep(SHORT).await;
            workers.run("audio", Duration::from_secs(1), fine).await
        });
        drop(release);
        assert_eq!(answer.unwrap(), 7);
    }

    #[test]
    fn work_given_up_before_it_began_never_runs() {
        let runtime = small_runtime();
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        // Every thread is taken, by others than the family asked below.
        for _ in 0..BLOCKING_THREADS {
            let wait = wait.clone();
            runtime.spawn_blocking(move || {
                let _ = wait.lock().unwrap_or_else(PoisonError::into_inner).recv();
            });
        }
        let has_run = Arc::new(AtomicU8::new(0));
        let of_work = has_run.clone();
        let workers = Workers::default();
        let answer = runtime.block_on(workers.run("files", SHORT, move || {
            of_work.store(1, Ordering::SeqCst);
            fine()
        }));
        assert!(answer.is_err());
        drop(release);
        assert_eq!(runtime.block_on(workers.run("files", LONG, fine)).unwrap(), 7);
        assert_eq!(has_run.load(Ordering::SeqCst), 0, "its caller was told that it failed");
        // Its thread counts it out on its own time, maybe after the answer above.
        let end = Instant::now() + LONG;
        while count(&workers.hung, "files", 0) > 0 {
            assert!(Instant::now() < end, "it still counts as hung");
            thread::sleep(Duration::from_millis(1));
        }
    }
}
