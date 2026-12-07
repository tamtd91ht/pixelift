//! Pixelift image engine.
//!
//! Linear-light, deterministic, recipe-driven photo editing. The original file is never
//! modified: an edit is a [`recipe::Recipe`] rendered over an immutable source.
//!
//! - [`source`]: the single decode entry point, the in-memory raster, resampling
//! - [`ops`]: the edit operations and their published schema
//! - [`pipeline`]: rendering a recipe, whole or in memory-bounded strips
//! - [`analyze`]: measurements, diagnosis hints and the offline auto-enhance planner
//! - [`composite`]: blending a generative model's output back over the original pixels
//! - [`matte`]: soft masks and refining a model's subject matte to the photo's edges
//! - [`layer`]: placing a cut-out subject into a photo; new, blurred or transparent backgrounds
//! - [`inpaint`]: the window a fill model sees and blending its answer back
//! - [`export`]: writing files with profile and metadata
//! - [`runtime`]: what the current machine can run

pub mod analyze;
pub mod color;
pub mod composite;
pub mod error;
pub mod export;
pub mod filters;
pub mod inpaint;
pub mod layer;
pub mod matte;
pub mod ops;
pub mod pipeline;
pub mod recipe;
pub mod runtime;
pub mod source;

pub use error::{Error, Result};
pub use recipe::{Recipe, Step};
pub use source::{Raster, Source};

/// Long edge of the interactive preview, in pixels.
pub const PREVIEW_LONG_EDGE: usize = 1600;
