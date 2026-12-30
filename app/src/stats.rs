//! `--bench`: turns pages automatically and measures the time between frames.

use crate::{with_state, State};
use slint::{ComponentHandle, RenderingState, Timer, TimerMode};
use std::cell::RefCell;
use std::time::{Duration, Instant};

const TURNS: u32 = 16;
const WARM_UP: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_millis(900);

#[derive(Default)]
struct Stats {
    enabled: bool,
    turns: u32,
    /// Frames are only counted while a page is moving.
    moving: Option<(Instant, Instant)>,
    last_frame: Option<Instant>,
    frames: Vec<f32>,
}

thread_local!(static STATS: RefCell<Stats> = RefCell::default());

/// Called at the start of every page turn.
pub fn turned(turn_time_ms: u64) {
    STATS.with_borrow_mut(|s| {
        if s.enabled {
            let now = Instant::now();
            s.moving = Some((now, now + Duration::from_millis(turn_time_ms)));
            s.last_frame = None;
        }
    });
}

fn frame() {
    STATS.with_borrow_mut(|s| {
        let now = Instant::now();
        if s.moving.is_some_and(|(from, to)| from <= now && now <= to) {
            if let Some(last) = s.last_frame {
                s.frames.push((now - last).as_secs_f32() * 1000.0);
            }
            s.last_frame = Some(now);
        }
    });
}

pub fn start(state: &State) -> Timer {
    STATS.with_borrow_mut(|s| s.enabled = true);
    let notifier = state.live.as_ref().map(|l| {
        l.window.window().set_rendering_notifier(|state, _| {
            if matches!(state, RenderingState::AfterRendering) {
                frame();
            }
        })
    });
    if matches!(notifier, Some(Err(_))) {
        eprintln!("This renderer can't report frames");
    }
    let timer = Timer::default();
    let begin = Instant::now();
    timer.start(TimerMode::Repeated, EVERY, move || {
        if begin.elapsed() < WARM_UP {
            return;
        }
        let turns = STATS.with_borrow_mut(|s| {
            s.turns += 1;
            s.turns
        });
        if turns <= TURNS {
            with_state(|s| s.turn(true));
        } else {
            report();
            with_state(State::exit);
            STATS.with_borrow_mut(|s| s.enabled = false);
        }
    });
    timer
}

fn report() {
    STATS.with_borrow_mut(|s| {
        s.frames.sort_by(f32::total_cmp);
        let n = s.frames.len();
        if n == 0 {
            return println!(
                "No frames were measured: is the song long enough to turn \
                 pages?"
            );
        }
        let at = |q: f32| s.frames[((n - 1) as f32 * q) as usize];
        println!(
            "{n} frames while turning pages: median {:.1} ms, p95 {:.1} ms, \
             p99 {:.1} ms, worst {:.1} ms",
            at(0.5),
            at(0.95),
            at(0.99),
            at(1.0)
        );
    });
}
