#![forbid(unsafe_code)]

//! Polled session state used to cancel voice sessions on lock and sleep.

/// Observation since the previous poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemStateSample {
    /// Screen locked, or this login session is not on the console / receiving input.
    pub locked: bool,
    /// The machine slept at least once since the previous sample.
    pub slept: bool,
}

/// Implemented by `macos::system::SystemStateProbe` and `windows::system::SystemStateProbe`.
/// Must be cheap (< 1 ms) and callable from any one thread; no run loop or window required.
pub trait SystemStateSource: Send {
    fn sample(&mut self) -> SystemStateSample;
}
