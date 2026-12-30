//! Background rendering. The UI states which pages it wants, most urgent
//! first.

use crate::render::{Bitmap, Layer, PageSource, Renderer};
use crate::Result;
use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

/// Which part of the window wants the page. Earlier ones are served first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    Live,
    Editor,
    Thumbs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JobId {
    pub purpose: Purpose,
    /// Changes when older results stop being useful, so that late ones can be
    /// dropped.
    pub set: u64,
    pub layer: Layer,
    pub page: usize,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone)]
pub struct Job {
    pub id: JobId,
    pub source: Arc<PageSource>,
}

#[derive(Default)]
struct State {
    /// One list per purpose, most urgent last.
    waiting: [Vec<Job>; 3],
    running: HashSet<JobId>,
    closed: bool,
}

pub struct RenderQueue {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl RenderQueue {
    /// `done` runs on a worker thread.
    pub fn new(
        threads: usize,
        renderer: Arc<Renderer>,
        done: impl Fn(JobId, Result<Bitmap>) + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let done = Arc::new(done);
        for _ in 0..threads.max(1) {
            let (shared, renderer, done) =
                (shared.clone(), renderer.clone(), done.clone());
            std::thread::spawn(move || {
                let (state, wake) = &*shared;
                loop {
                    let job = {
                        let mut s = state.lock().unwrap();
                        loop {
                            if s.closed {
                                return;
                            }
                            if let Some(job) =
                                s.waiting.iter_mut().find_map(Vec::pop)
                            {
                                s.running.insert(job.id);
                                break job;
                            }
                            s = wake.wait(s).unwrap();
                        }
                    };
                    let result = renderer.render(
                        &job.source,
                        job.id.layer,
                        job.id.width,
                        job.id.height,
                    );
                    done(job.id, result);
                    state.lock().unwrap().running.remove(&job.id);
                }
            });
        }
        Self { shared }
    }

    /// Replace what is still waiting for `purpose`. Pages already being
    /// rendered are left to finish.
    pub fn set_wanted(&self, purpose: Purpose, most_urgent_first: Vec<Job>) {
        let (state, wake) = &*self.shared;
        let mut s = state.lock().unwrap();
        let State {
            waiting, running, ..
        } = &mut *s;
        let waiting = &mut waiting[purpose as usize];
        *waiting = most_urgent_first;
        waiting.reverse();
        waiting.retain(|j| !running.contains(&j.id));
        wake.notify_all();
    }
}

impl Drop for RenderQueue {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().closed = true;
        self.shared.1.notify_all();
    }
}
