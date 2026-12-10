//! Pure async HTTP and SSE client for the Capy public API.
//!
//! Base URL: `https://api.capy.ai/api/v1`. This crate owns authentication,
//! request/response models, pagination, retries, and event-stream reduction.
//! It has zero terminal dependencies: rendering, keymaps, and terminal
//! protocols belong to the `capy-ai` binary.

#![forbid(unsafe_code)]

pub mod auth;
pub mod client;
pub mod endpoints;
pub mod error;
pub mod models;
pub mod pagination;
pub mod stream;

pub use auth::ApiKey;
pub use client::{CapyClient, CapyClientBuilder};
pub use error::ApiError;
pub use pagination::{ForwardPageParams, Page, PageParams, TranscriptPageParams, collect_all};
pub use stream::{
    EventStream, RawSseFrame, RunCompletion, SseParser, StreamEvent, StreamFrame, StreamOptions,
    TranscriptReducer,
};

/// Base URL of the Capy public API.
pub const API_BASE_URL: &str = "https://api.capy.ai/api/v1";
