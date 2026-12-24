//! What the bytes of the web mean: requests and answers of HTTP/1.1, routes, forms, cookies, and WebSocket.
#![deny(unsafe_code)]

pub mod form;
pub mod request;
pub mod response;

#[cfg(test)]
mod tests;
