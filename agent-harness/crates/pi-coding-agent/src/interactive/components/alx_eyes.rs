//! The ALX eyes: the header logo (two eyes on the logo geometry, 11 cells wide and 3 lines tall)
//! and the animator that moves them with the agent's state. Port of the ALX patches 2 and 3 for
//! the TypeScript fork (`pi-logo.ts`, `alx-eyes.ts`).
//!
//! Each eye is a 5x6 pixel grid (stroke 1 px); two pixel rows share one text line via half blocks.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use pi_tui::is_apple_terminal_session;
use pi_tui::ui_loop::{self, TimerId};

use crate::theme::{ThemeColor, theme};

type Eye = [&'static str; 6];

const OPEN: Eye = ["#####", "#...#", "#...#", "#...#", "#.###", "#...."];
/// Lid lowered: the eye is one pixel shorter.
const HALF: Eye = ["     ", "#####", "#...#", "#...#", "#.###", "#...."];
/// Smaller eye sitting lower.
const SMALL: Eye = ["     ", "#### ", "#..# ", "#..# ", "#.## ", "#... "];
/// A flat line where the eye was (blink, wink).
const SHUT: Eye = ["     ", "     ", "     ", "#####", "     ", "     "];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expression {
    Open,
    Half,
    Wink,
    WinkLeft,
    Blink,
    Small,
    SmallLeft,
}

impl Expression {
    fn eyes(self) -> (Eye, Eye) {
        match self {
            Self::Open => (OPEN, OPEN),
            Self::Half => (HALF, HALF),
            Self::Wink => (OPEN, SHUT),
            Self::WinkLeft => (SHUT, OPEN),
            Self::Blink => (SHUT, SHUT),
            Self::Small => (OPEN, SMALL),
            Self::SmallLeft => (SMALL, OPEN),
        }
    }
}

/// Two pixel rows as one text line of half blocks; `mirror` flips the eye (right eye).
fn cells(upper: &str, lower: &str, mirror: bool) -> String {
    let (upper, lower): (Vec<u8>, Vec<u8>) = if mirror {
        (upper.bytes().rev().collect(), lower.bytes().rev().collect())
    } else {
        (upper.bytes().collect(), lower.bytes().collect())
    };
    upper
        .iter()
        .zip(&lower)
        .map(|(&up, &down)| match (up == b'#', down == b'#') {
            (true, true) => '█',
            (true, false) => '▀',
            (false, true) => '▄',
            _ => ' ',
        })
        .collect()
}

/// The logo as 3 lines, 11 columns wide: two eyes with a one column gap.
pub fn alx_logo_lines(expression: Expression) -> [String; 3] {
    let (left, right) = expression.eyes();
    [0, 2, 4].map(|row| {
        let line = format!("{} {}", cells(left[row], left[row + 1], false), cells(right[row], right[row + 1], true));
        theme().fg(ThemeColor::Text, &line)
    })
}

/// Apple Terminal draws gaps between rows, so it gets the text wordmark instead.
pub fn supports_alx_logo() -> bool {
    !is_apple_terminal_session()
}

/// Text fallback for the logo.
pub fn alx_wordmark() -> String {
    theme().bold(&theme().fg(ThemeColor::Text, "ALX"))
}

/// What the agent is doing, as far as the eyes care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Thinking,
    Working,
    Error,
    Done,
    Asleep,
}

type Frame = (Expression, u64);
use Expression::{Blink, Half, Open, Small, SmallLeft, Wink, WinkLeft};

const WAKE_UP: &[Frame] = &[(Blink, 300), (Half, 300), (Open, 0)];
/// Reading and thinking: the eyes look one way, then the other.
const THINKING: &[Frame] = &[(Small, 480), (Open, 260), (SmallLeft, 480), (Open, 260)];
/// Running a tool: a quick squint, like typing.
const WORKING: &[Frame] = &[(Half, 320), (Open, 320)];
/// Retry: a confused left-right-left, then back to thinking.
const ERROR: &[Frame] = &[(SmallLeft, 260), (Small, 260), (SmallLeft, 260), (Small, 260), (Half, 700)];
const DONE: &[Frame] = &[(Wink, 1200)];
const FALL_ASLEEP: &[Frame] = &[(Half, 1400), (Blink, 0)];
/// After this long without activity the eyes close.
const SLEEP_AFTER: Duration = Duration::from_secs(90);

/// Drives the expression from agent moods, with one UI-loop timer at a time.
pub struct Eyes {
    mood: Mood,
    current: Expression,
    timer: Option<TimerId>,
    last_activity: Instant,
    started: bool,
    seed: u64,
    on_change: Option<Rc<dyn Fn()>>,
}

pub type SharedEyes = Rc<RefCell<Eyes>>;

impl Eyes {
    pub fn new() -> SharedEyes {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.as_nanos() as u64)
            | 1;
        Rc::new(RefCell::new(Self {
            mood: Mood::Idle,
            current: Open,
            timer: None,
            last_activity: Instant::now(),
            started: false,
            seed,
            on_change: None,
        }))
    }

    pub fn expression(&self) -> Expression {
        self.current
    }

    /// Called when the expression changed and the header must redraw.
    pub fn set_on_change(&mut self, on_change: impl Fn() + 'static) {
        self.on_change = Some(Rc::new(on_change));
    }

    /// Uniform in `[min, max)` (xorshift; no need for a random crate).
    fn between(&mut self, min: f64, max: f64) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        min + (self.seed >> 11) as f64 / (1u64 << 53) as f64 * (max - min)
    }

    fn cancel(&mut self) {
        if let Some(id) = self.timer.take() {
            ui_loop::clear_timer(id);
        }
    }
}

/// Starts the wake-up blink, then idles.
pub fn start(eyes: &SharedEyes) {
    {
        let mut e = eyes.borrow_mut();
        e.started = true;
        e.last_activity = Instant::now();
    }
    show(eyes, Blink);
    play(eyes, WAKE_UP, false, 0, Some(idle));
}

/// Moves the eyes to a mood. A thinking or working mood that is already playing keeps its rhythm.
pub fn set_mood(eyes: &SharedEyes, mood: Mood) {
    {
        let mut e = eyes.borrow_mut();
        if !e.started || (e.mood == mood && matches!(mood, Mood::Thinking | Mood::Working)) {
            return;
        }
        e.mood = mood;
        e.last_activity = Instant::now();
    }
    match mood {
        Mood::Thinking => play(eyes, THINKING, true, 0, None),
        Mood::Working => play(eyes, WORKING, true, 0, None),
        Mood::Error => play(eyes, ERROR, false, 0, Some(|e: &SharedEyes| set_mood(e, Mood::Thinking))),
        Mood::Done => play(eyes, DONE, false, 0, Some(idle)),
        _ => idle(eyes),
    }
}

fn show(eyes: &SharedEyes, expression: Expression) {
    let notify = {
        let mut e = eyes.borrow_mut();
        if e.current == expression {
            return;
        }
        e.current = expression;
        e.on_change.clone()
    };
    if let Some(notify) = notify {
        notify();
    }
}

fn schedule(eyes: &SharedEyes, ms: f64, next: impl FnOnce() + 'static) {
    let mut e = eyes.borrow_mut();
    e.cancel();
    e.timer = Some(ui_loop::set_timeout(Duration::from_millis(ms as u64), next));
}

/// Plays frames in order; loops, or calls `then` after the last one.
fn play(eyes: &SharedEyes, frames: &'static [Frame], looped: bool, index: usize, then: Option<fn(&SharedEyes)>) {
    let Some(&(expression, ms)) = frames.get(index) else {
        if looped {
            play(eyes, frames, looped, 0, then);
        } else if let Some(then) = then {
            then(eyes);
        }
        return;
    };
    show(eyes, expression);
    if ms == 0 {
        return play(eyes, frames, looped, index + 1, then);
    }
    let weak = Rc::downgrade(eyes);
    schedule(eyes, ms as f64, move || {
        if let Some(eyes) = weak.upgrade() {
            eyes.borrow_mut().timer = None;
            play(&eyes, frames, looped, index + 1, then);
        }
    });
}

/// Open eyes that blink, wink or squint now and then, then fall asleep.
fn idle(eyes: &SharedEyes) {
    eyes.borrow_mut().mood = Mood::Idle;
    show(eyes, Open);
    let wait = eyes.borrow_mut().between(2500.0, 6500.0);
    let weak = Rc::downgrade(eyes);
    schedule(eyes, wait, move || {
        let Some(eyes) = weak.upgrade() else { return };
        let (asleep, roll) = {
            let mut e = eyes.borrow_mut();
            e.timer = None;
            (e.last_activity.elapsed() > SLEEP_AFTER, e.between(0.0, 1.0))
        };
        if asleep {
            eyes.borrow_mut().mood = Mood::Asleep;
            return play(&eyes, FALL_ASLEEP, false, 0, None);
        }
        let blink: &'static [Frame] = match roll {
            r if r < 0.72 => &[(Blink, 140)],
            r if r < 0.80 => &[(Blink, 120), (Open, 160), (Blink, 120)],
            r if r < 0.87 => &[(Wink, 650)],
            r if r < 0.93 => &[(WinkLeft, 650)],
            _ => &[(Half, 1000)],
        };
        play(&eyes, blink, false, 0, Some(idle));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interactive_components::test_support::plain;
    use crate::theme::tests::global_state;

    #[test]
    fn draws_the_eyes() {
        let _theme = global_state();
        assert_eq!(plain(&alx_logo_lines(Open)), ["█▀▀▀█ █▀▀▀█", "█   █ █   █", "█ ▀▀▀ ▀▀▀ █"]);
        assert_eq!(plain(&alx_logo_lines(Blink)), ["           ", "▄▄▄▄▄ ▄▄▄▄▄", "           "]);
    }
}
