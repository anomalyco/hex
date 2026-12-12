//! Meeting and dictation clock times, following the OS's 12-hour or 24-hour
//! clock preference.

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
use super::{ENGLISH, current};

#[cfg(test)]
thread_local! {
    static TEST_HOUR_CYCLE: Cell<Option<rune::HourCycle>> = const { Cell::new(None) };
}

/// Overrides the OS hour cycle on the current test thread; `None` restores the
/// deterministic default (12-hour in English, 24-hour elsewhere).
#[cfg(test)]
pub(crate) fn set_test_hour_cycle(cycle: Option<rune::HourCycle>) {
    TEST_HOUR_CYCLE.set(cycle);
}

#[cfg(not(test))]
fn uses_24_hour() -> bool {
    rune::system_hour_cycle().is_24_hour()
}

#[cfg(test)]
fn uses_24_hour() -> bool {
    match TEST_HOUR_CYCLE.get() {
        Some(cycle) => cycle.is_24_hour(),
        None => current() != ENGLISH,
    }
}

/// A clock time formatted in the user's OS 12-hour or 24-hour cycle:
/// `1:05 PM` or `13:05`.
pub(crate) fn clock_time(hour: u32, minute: u32) -> String {
    if uses_24_hour() {
        twenty_four_hour_clock(hour, minute)
    } else {
        twelve_hour_clock(hour, minute)
    }
}

/// `1:05 PM`: 12-hour clock, for reading legacy default titles regardless of
/// the current OS hour cycle.
pub(crate) fn twelve_hour_clock(hour: u32, minute: u32) -> String {
    let period = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        hour => hour,
    };
    format!("{hour}:{minute:02} {period}")
}

/// `13:05`: 24-hour clock, for reading legacy default titles regardless of the
/// current OS hour cycle.
pub(crate) fn twenty_four_hour_clock(hour: u32, minute: u32) -> String {
    format!("{hour:02}:{minute:02}")
}
