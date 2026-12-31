// The OpenAPI schema is one large json! literal; it outgrew the default limit.
#![recursion_limit = "256"]

pub mod ai;
pub mod api;
pub mod config;
pub mod contracts;
pub mod core;
pub mod db;
pub mod sync_util;
pub mod telemetry;
pub mod worker;
