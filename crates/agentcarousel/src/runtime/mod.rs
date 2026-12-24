//! Internal interfaces for observing one agent attempt.

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Only the offline tests use these contracts so far"
    )
)]
pub(crate) mod contracts;

pub(crate) mod observations;
pub mod permissions;
