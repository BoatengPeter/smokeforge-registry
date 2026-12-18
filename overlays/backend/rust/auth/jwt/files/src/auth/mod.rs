//! JWT authentication.

mod password;
mod repository;
mod routes;
mod service;
mod token;
mod user;
// smokeforge:anchor auth-modules

pub use routes::{CurrentUser, document, identity_resolver, login_routes, router};
pub use service::{AuthService, LoginOutcome, SecondFactor};
