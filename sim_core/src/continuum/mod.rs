//! Cooling, finite-extensibility material laboratory and mixed-dimensional continuum.
pub mod contact;
mod linear;
pub mod material;
pub mod mesh;
pub mod solver;
pub mod thermal;
pub use solver::Simulation;
pub mod render;
pub mod self_contact;
pub mod topology;
pub mod worker;
