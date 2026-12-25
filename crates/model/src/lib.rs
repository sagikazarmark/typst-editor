#![doc = include_str!("../README.md")]

mod args;
mod edit;
pub mod editor;
mod emit;
pub mod model;
mod project;
pub mod rules;
mod table;
#[cfg(test)]
mod tests;
pub mod value;

pub use emit::{EmitReport, Mode, emit, emit_with_report, normalize};
pub use model::Document;
pub use project::project;
