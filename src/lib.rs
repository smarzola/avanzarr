#![forbid(unsafe_code)]

pub mod auth;
pub mod brokerage;
pub mod cli;
pub mod domain;
pub mod error;
pub mod operation;
pub mod presentation;
pub mod secrets;
pub mod service;
pub mod transport;

pub use error::{Error, Result};
