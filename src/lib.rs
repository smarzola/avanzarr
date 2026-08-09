#![forbid(unsafe_code)]

pub mod auth;
pub mod error;
pub mod operation;
pub mod secrets;
pub mod transport;

pub use error::{Error, Result};
