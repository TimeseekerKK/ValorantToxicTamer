//! Data shared by the desktop session, wheel and future MCP transport.
#![forbid(unsafe_code)]

mod library;
pub mod sender;
mod session;
mod settings;
mod wheel;

pub use library::*;
pub use session::*;
pub use settings::*;
pub use wheel::*;
