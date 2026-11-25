//! Whole-kernel verification by modular extraction, assume/guarantee contracts,
//! parallel per-module verification, composition, and 64-core scale caching.
#![forbid(unsafe_code)]

pub mod compose;
pub mod interface;
pub mod module_extract;
pub mod scale;
#[cfg(test)]
mod tests;
pub mod verify_module;

pub use interface::{check_composition, InterfaceContract};
pub use module_extract::{extract, ModuleGraph};
pub use scale::{CacheKey, ScaleManager};
