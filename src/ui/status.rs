//! What the window says about a run.

use std::time::Duration;

use rust_runjs::compile::Language;
use rust_runjs::run::Outcome;

use super::command::Command;
use super::playground::RunState;
use super::session::Settings;

pub fn language(language: Language) -> &'static str {
    match language {
        Language::JavaScript => "JavaScript",
        Language::TypeScript => "TypeScript",
    }
}

pub fn describe(state: &RunState) -> String {
    match state {
        RunState::NeverRan => "Not run yet".to_owned(),
        RunState::Running { .. } => "Running".to_owned(),
        RunState::Stopped => "Stopped".to_owned(),
        RunState::Finished { outcome, elapsed } => {
            let how = match outcome {
                Outcome::Completed => "Finished in",
                Outcome::TimedOut => "Timed out after",
                Outcome::TooMuchOutput => "Too much output after",
            };
            format!("{how} {}", duration(*elapsed))
        }
    }
}

fn duration(elapsed: Duration) -> String {
    match elapsed.as_millis() {
        0 => "under 1 ms".to_owned(),
        millis @ 1..1000 => format!("{millis} ms"),
        _ => format!("{:.1} s", elapsed.as_secs_f32()),
    }
}

/// What to say when the last run did not get to its end by itself.
pub fn cut_short(state: &RunState) -> Option<&'static str> {
    match state {
        RunState::Finished {
            outcome: Outcome::TimedOut,
            ..
        } => Some(
            "The code was stopped because it kept running past the time limit without a pause. \
             Look for a loop that never ends, or raise the limit in Settings.",
        ),
        RunState::Finished {
            outcome: Outcome::TooMuchOutput,
            ..
        } => Some(
            "The code was stopped because it logged more than can be shown. \
             Look for a console call inside a long loop.",
        ),
        _ => None,
    }
}

/// What to say in place of the results when there are none.
pub fn nothing_to_show(state: &RunState, settings: &Settings) -> Option<String> {
    match state {
        RunState::NeverRan if settings.auto_run => None,
        RunState::NeverRan => Some(format!(
            "Press {} to run this code.",
            Command::Run.shortcut()
        )),
        RunState::Finished {
            outcome: Outcome::Completed,
            ..
        } => Some(if settings.auto_log {
            "Nothing to show yet. Type an expression, or call console.log().".to_owned()
        } else {
            "Nothing was logged. Values of expressions are turned off in Settings.".to_owned()
        }),
        RunState::Stopped => Some("Stopped before there was anything to show.".to_owned()),
        RunState::Running { .. } | RunState::Finished { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        let text = |micros| duration(Duration::from_micros(micros));
        assert_eq!(text(400), "under 1 ms");
        assert_eq!(text(12_700), "12 ms");
        assert_eq!(text(1_240_000), "1.2 s");
    }

    #[test]
    fn only_runs_that_were_cut_short_get_a_notice() {
        let finished = |outcome| RunState::Finished {
            outcome,
            elapsed: Duration::ZERO,
        };
        assert!(cut_short(&finished(Outcome::TimedOut)).is_some());
        assert!(cut_short(&finished(Outcome::TooMuchOutput)).is_some());
        assert!(cut_short(&finished(Outcome::Completed)).is_none());
        assert!(cut_short(&RunState::Stopped).is_none());
    }
}
