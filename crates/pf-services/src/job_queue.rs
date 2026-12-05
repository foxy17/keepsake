//! Ticketed FIFO job queue running jobs on tokio's blocking pool.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// How long a finished job's result stays readable.
const DONE_TTL: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq)]
pub enum JobStatus<T> {
    /// 1-based position in the line of waiting jobs.
    Queued {
        position: u32,
    },
    Running,
    Done(T),
}

#[derive(Debug)]
pub struct QueueFull;

type Job<T> = Box<dyn FnOnce() -> T + Send>;

enum Entry<T> {
    Queued,
    Running,
    Done(T),
}

struct State<T> {
    /// Waiting jobs, oldest first.
    queue: VecDeque<(String, Job<T>)>,
    entries: HashMap<String, Entry<T>>,
    /// Finished tickets in completion order, for expiry.
    done_order: VecDeque<(Instant, String)>,
    running: usize,
}

impl<T> State<T> {
    fn prune_done(&mut self, now: Instant) {
        while let Some((at, _)) = self.done_order.front() {
            if now.saturating_duration_since(*at) < DONE_TTL {
                break;
            }
            if let Some((_, ticket)) = self.done_order.pop_front() {
                self.entries.remove(&ticket);
            }
        }
    }
}

/// Runs at most `workers` jobs at once on `spawn_blocking`, holds up to `capacity` more in
/// line, and keeps each result for 10 minutes. A job that panics is forgotten: its ticket
/// reads as unknown.
pub struct JobQueue<T> {
    workers: usize,
    capacity: usize,
    state: Arc<Mutex<State<T>>>,
}

impl<T: Clone + Send + 'static> JobQueue<T> {
    /// `capacity` is the most jobs waiting in line (running jobs not counted).
    /// `workers` below 1 is treated as 1.
    pub fn new(workers: usize, capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            workers: workers.max(1),
            capacity,
            state: Arc::new(Mutex::new(State {
                queue: VecDeque::new(),
                entries: HashMap::new(),
                done_order: VecDeque::new(),
                running: 0,
            })),
        })
    }

    /// Queues `job` and returns its 32-hex-char ticket. Must be called inside a tokio runtime.
    pub fn submit(&self, job: Box<dyn FnOnce() -> T + Send>) -> Result<String, QueueFull> {
        let ticket = new_ticket();
        let mut st = self.state.lock();
        st.prune_done(Instant::now());
        if st.running < self.workers {
            st.running += 1;
            st.entries.insert(ticket.clone(), Entry::Running);
            drop(st);
            let state = Arc::clone(&self.state);
            let first = ticket.clone();
            tokio::task::spawn_blocking(move || work(state, first, job));
        } else if st.queue.len() >= self.capacity {
            return Err(QueueFull);
        } else {
            st.entries.insert(ticket.clone(), Entry::Queued);
            st.queue.push_back((ticket.clone(), job));
        }
        Ok(ticket)
    }

    /// `None` for unknown, expired or panicked tickets.
    pub fn status(&self, ticket: &str) -> Option<JobStatus<T>> {
        let mut st = self.state.lock();
        st.prune_done(Instant::now());
        match st.entries.get(ticket)? {
            Entry::Queued => {
                let idx = st.queue.iter().position(|(t, _)| t == ticket)?;
                Some(JobStatus::Queued {
                    position: u32::try_from(idx + 1).unwrap_or(u32::MAX),
                })
            }
            Entry::Running => Some(JobStatus::Running),
            Entry::Done(v) => Some(JobStatus::Done(v.clone())),
        }
    }

    /// Jobs waiting plus jobs running.
    pub fn pending(&self) -> usize {
        let st = self.state.lock();
        st.queue.len() + st.running
    }

    #[cfg(test)]
    fn prune_done(&self, now: Instant) {
        self.state.lock().prune_done(now);
    }
}

/// One worker: runs `job`, then keeps taking the oldest waiting job until the line is empty.
fn work<T>(state: Arc<Mutex<State<T>>>, mut ticket: String, mut job: Job<T>) {
    loop {
        let result = catch_unwind(AssertUnwindSafe(job));
        let mut st = state.lock();
        match result {
            Ok(value) => {
                st.entries.insert(ticket.clone(), Entry::Done(value));
                st.done_order.push_back((Instant::now(), ticket));
            }
            Err(_) => {
                st.entries.remove(&ticket);
            }
        }
        match st.queue.pop_front() {
            Some((next_ticket, next_job)) => {
                st.entries.insert(next_ticket.clone(), Entry::Running);
                ticket = next_ticket;
                job = next_job;
            }
            None => {
                st.running -= 1;
                return;
            }
        }
    }
}

fn new_ticket() -> String {
    let bytes: [u8; 16] = rand::random();
    let mut s = String::with_capacity(32);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Polls until `status(ticket)` satisfies `pred`, or panics after 5 s.
    async fn wait_for<T: Clone + Send + std::fmt::Debug + 'static>(
        q: &JobQueue<T>,
        ticket: &str,
        pred: impl Fn(&Option<JobStatus<T>>) -> bool,
    ) -> Option<JobStatus<T>> {
        for _ in 0..500 {
            let s = q.status(ticket);
            if pred(&s) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out; last status {:?}", q.status(ticket));
    }

    /// A job that blocks until the returned sender is used (or dropped).
    fn gated(value: u32) -> (Box<dyn FnOnce() -> u32 + Send>, mpsc::Sender<()>) {
        let (tx, rx) = mpsc::channel::<()>();
        let job = Box::new(move || {
            let _ = rx.recv();
            value
        });
        (job, tx)
    }

    #[tokio::test]
    async fn runs_jobs_and_returns_results() {
        let q = JobQueue::<u32>::new(2, 8);
        let t = q.submit(Box::new(|| 7)).unwrap();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        let s = wait_for(&q, &t, |s| matches!(s, Some(JobStatus::Done(_)))).await;
        assert_eq!(s, Some(JobStatus::Done(7)));
        // Done results stay readable.
        assert_eq!(q.status(&t), Some(JobStatus::Done(7)));
        assert_eq!(q.pending(), 0);
    }

    #[tokio::test]
    async fn tickets_are_unique() {
        let q = JobQueue::<u32>::new(1, 64);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            assert!(seen.insert(q.submit(Box::new(|| 1)).unwrap()));
        }
    }

    #[tokio::test]
    async fn reports_fifo_positions() {
        let q = JobQueue::<u32>::new(1, 8);
        let (a, release_a) = gated(1);
        let (b, release_b) = gated(2);
        let ta = q.submit(a).unwrap();
        let tb = q.submit(b).unwrap();
        let tc = q.submit(Box::new(|| 3)).unwrap();
        assert_eq!(q.status(&ta), Some(JobStatus::Running));
        assert_eq!(q.status(&tb), Some(JobStatus::Queued { position: 1 }));
        assert_eq!(q.status(&tc), Some(JobStatus::Queued { position: 2 }));
        assert_eq!(q.pending(), 3);

        release_a.send(()).unwrap();
        wait_for(&q, &tb, |s| s == &Some(JobStatus::Running)).await;
        assert_eq!(q.status(&ta), Some(JobStatus::Done(1)));
        assert_eq!(q.status(&tc), Some(JobStatus::Queued { position: 1 }));
        assert_eq!(q.pending(), 2);

        release_b.send(()).unwrap();
        let s = wait_for(&q, &tc, |s| matches!(s, Some(JobStatus::Done(_)))).await;
        assert_eq!(s, Some(JobStatus::Done(3)));
        assert_eq!(q.pending(), 0);
    }

    #[tokio::test]
    async fn full_queue_is_rejected() {
        let q = JobQueue::<u32>::new(1, 2);
        let (a, release_a) = gated(1);
        let ta = q.submit(a).unwrap();
        q.submit(Box::new(|| 2)).unwrap();
        let tc = q.submit(Box::new(|| 3)).unwrap();
        assert!(q.submit(Box::new(|| 4)).is_err());
        assert_eq!(q.pending(), 3);

        release_a.send(()).unwrap();
        wait_for(&q, &tc, |s| matches!(s, Some(JobStatus::Done(_)))).await;
        assert_eq!(q.status(&ta), Some(JobStatus::Done(1)));
        // Room again once the line drains.
        q.submit(Box::new(|| 5)).unwrap();
    }

    #[tokio::test]
    async fn workers_run_in_parallel() {
        let q = JobQueue::<u32>::new(2, 8);
        let (a, release_a) = gated(1);
        let (b, release_b) = gated(2);
        let ta = q.submit(a).unwrap();
        let tb = q.submit(b).unwrap();
        assert_eq!(q.status(&ta), Some(JobStatus::Running));
        assert_eq!(q.status(&tb), Some(JobStatus::Running));
        drop(release_a);
        drop(release_b);
        wait_for(&q, &tb, |s| matches!(s, Some(JobStatus::Done(_)))).await;
    }

    #[tokio::test]
    async fn unknown_ticket_is_none() {
        let q = JobQueue::<u32>::new(1, 2);
        assert_eq!(q.status("0123456789abcdef0123456789abcdef"), None);
        assert_eq!(q.status(""), None);
    }

    #[tokio::test]
    async fn panicking_job_does_not_kill_worker() {
        let q = JobQueue::<u32>::new(1, 8);
        let tp = q.submit(Box::new(|| panic!("boom"))).unwrap();
        let tl = q.submit(Box::new(|| 9)).unwrap();
        let s = wait_for(&q, &tl, |s| matches!(s, Some(JobStatus::Done(_)))).await;
        assert_eq!(s, Some(JobStatus::Done(9)));
        assert_eq!(q.status(&tp), None);
        assert_eq!(q.pending(), 0);
    }

    #[tokio::test]
    async fn done_results_expire_after_ten_minutes() {
        let q = JobQueue::<u32>::new(1, 8);
        let t = q.submit(Box::new(|| 7)).unwrap();
        wait_for(&q, &t, |s| matches!(s, Some(JobStatus::Done(_)))).await;
        let now = std::time::Instant::now();
        q.prune_done(now + Duration::from_secs(599));
        assert_eq!(q.status(&t), Some(JobStatus::Done(7)));
        q.prune_done(now + Duration::from_secs(601));
        assert_eq!(q.status(&t), None);
    }
}
