//! Everything the Pico and the laptop must agree on. No hardware here, so it is all testable.
#![no_std]

pub mod can;
pub mod request;
pub mod update;
pub mod wire;
