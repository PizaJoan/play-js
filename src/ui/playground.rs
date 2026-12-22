//! Runs a tab's code and keeps what came out.

use std::time::{Duration, Instant};

use rust_runjs::run::{Event, Options, Outcome, Run};

use super::results::Results;

/// How long to wait after the last edit before running.
const PAUSE: Duration = Duration::from_millis(250);

/// A run that takes longer than this is worth showing as one.
pub const SHORT_RUN: Duration = Duration::from_millis(150);

pub enum RunState {
    NeverRan,
    Running {
        run: Run,
        /// The results on screen are from this run, not from the one before it.
        answered: bool,
    },
    Finished {
        outcome: Outcome,
        elapsed: Duration,
    },
    Stopped,
}

pub struct Playground {
    pub state: RunState,
    pub results: Results,
    last_run: Option<(String, Options)>,
    last_start: Option<Instant>,
    last_change: Option<Instant>,
}

impl Playground {
    pub fn new() -> Self {
        Self {
            state: RunState::NeverRan,
            results: Results::default(),
            last_run: None,
            last_start: None,
            last_change: None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, RunState::Running { .. })
    }

    /// Running, and maybe done in a moment.
    pub fn just_started(&self) -> bool {
        let started = self.last_start.filter(|_| self.is_running());
        started.is_some_and(|started| started.elapsed() < SHORT_RUN)
    }

    pub fn changed(&mut self) {
        self.last_change = Some(Instant::now());
    }

    /// Time until this code should run by itself. `None` when it already did.
    pub fn due_in(&self, source: &str, options: &Options, now: Instant) -> Option<Duration> {
        if let Some((ran, with)) = &self.last_run
            && ran == source
            && with == options
        {
            return None;
        }
        let due = self.last_change.map_or(now, |change| change + PAUSE);
        Some(due.saturating_duration_since(now))
    }

    pub fn start(&mut self, source: &str, options: Options, wake: impl Fn() + Send + 'static) {
        self.last_run = Some((source.to_owned(), options.clone()));
        self.last_start = Some(Instant::now());
        self.state = RunState::Running {
            run: Run::start(source.to_owned(), options, wake),
            answered: false,
        };
    }

    pub fn stop(&mut self) {
        if self.is_running() {
            self.state = RunState::Stopped;
        }
    }

    pub fn poll(&mut self) {
        let RunState::Running { run, .. } = &self.state else {
            return;
        };
        for event in run.poll().collect::<Vec<_>>() {
            self.receive(event);
        }
    }

    fn receive(&mut self, event: Event) {
        let RunState::Running { answered, .. } = &mut self.state else {
            return;
        };
        if !*answered {
            *answered = true;
            self.results.clear();
        }
        match event {
            Event::Entry(entry) => self.results.push(entry),
            Event::Clear => self.results.clear(),
            Event::Finished { outcome, elapsed } => {
                self.state = RunState::Finished { outcome, elapsed };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rust_runjs::compile::Language;
    use rust_runjs::output::{Body, Entry, Level};

    use super::*;

    fn options() -> Options {
        Options {
            language: Language::JavaScript,
            auto_log: true,
            show_undefined: false,
            time_limit: Duration::from_secs(1),
        }
    }

    fn entry() -> Event {
        Event::Entry(Entry {
            line: Some(1),
            level: Level::Log,
            depth: 0,
            body: Body::Values(vec![]),
        })
    }

    #[test]
    fn old_results_stay_until_the_new_run_answers() {
        let mut playground = Playground::new();
        playground.start("", options(), || {});
        playground.receive(entry());
        playground.receive(entry());
        assert_eq!(playground.results.len(), 2);

        playground.start("", options(), || {});
        assert_eq!(playground.results.len(), 2);
        playground.receive(entry());
        assert_eq!(playground.results.len(), 1);

        playground.start("", options(), || {});
        playground.receive(Event::Finished {
            outcome: Outcome::Completed,
            elapsed: Duration::ZERO,
        });
        assert_eq!(playground.results.len(), 0);
        assert!(matches!(playground.state, RunState::Finished { .. }));
    }

    #[test]
    fn code_runs_once_after_a_pause() {
        let mut playground = Playground::new();
        let now = Instant::now();
        assert_eq!(
            playground.due_in("1", &options(), now),
            Some(Duration::ZERO)
        );

        playground.start("1", options(), || {});
        assert_eq!(playground.due_in("1", &options(), now), None);
        playground.stop();
        assert_eq!(playground.due_in("1", &options(), now), None);

        playground.changed();
        let left = playground.due_in("12", &options(), now).unwrap();
        assert!(left >= PAUSE && left < PAUSE * 2);
        let later = now + PAUSE * 2;
        assert_eq!(
            playground.due_in("12", &options(), later),
            Some(Duration::ZERO)
        );
        assert_eq!(playground.due_in("1", &options(), now), None);
    }
}
