//! Request limits with the generic cell rate algorithm (GCRA) over a
//! replaceable store.

mod client_ip;
mod middleware;
mod store;

pub use client_ip::{Network, client_ip};
pub use middleware::{IdentityResolver, Limiter, limit};
pub use store::{Breaker, Decision, Memory, Policy, Store, StoreError};
