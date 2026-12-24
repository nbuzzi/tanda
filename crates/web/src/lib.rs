//! What the bytes of the web mean: requests and answers of HTTP/1.1, routes, forms, cookies, and WebSocket.
#![deny(unsafe_code)]

pub mod conn;
pub mod cookie;
pub mod form;
pub mod frame;
pub mod handshake;
pub mod hash;
pub mod request;
pub mod response;
pub mod route;

#[cfg(test)]
mod tests;
