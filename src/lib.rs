pub mod core;
pub mod database;
pub mod ipc;
pub mod platform;
pub mod ui;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
