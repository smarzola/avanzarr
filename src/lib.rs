#![forbid(unsafe_code)]

pub mod auth;
pub mod cli;
pub mod error;
pub mod operation;
pub mod secrets;
pub mod service;
pub mod transport;

pub use error::{Error, Result};
