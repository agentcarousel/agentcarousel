//! Internal interfaces for observing one agent attempt.

pub(crate) mod contracts;

pub(crate) mod observations;
pub mod permissions;

pub(crate) mod execution;
pub(crate) mod recorder;

#[cfg(test)]
mod tests;

pub(crate) mod project;
