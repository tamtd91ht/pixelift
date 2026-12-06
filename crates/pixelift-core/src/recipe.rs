//! The edit recipe: the complete, replayable description of an edit.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ops::{self, OpSpec};

pub const RECIPE_VERSION: u32 = 1;

/// One operation with its parameters.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub op: String,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// 0 leaves the image untouched, 1 applies the operation fully.
    #[serde(default = "one")]
    pub strength: f32,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// One line tying the step to the diagnosis. Shown to the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Recipe {
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
    /// Seed for grain and dither, so a recipe always renders the same pixels.
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub steps: Vec<Step>,
}

fn version() -> u32 {
    RECIPE_VERSION
}

impl Default for Recipe {
    fn default() -> Self {
        Self::neutral(1)
    }
}

impl Step {
    pub fn neutral(spec: &OpSpec) -> Self {
        Self {
            op: spec.op.to_string(),
            params: spec.params.iter().map(|p| (p.name.to_string(), p.default)).collect(),
            strength: 1.0,
            enabled: true,
            why: None,
        }
    }

    /// Parameter value, falling back to the operation's default.
    pub fn get(&self, spec: &OpSpec, name: &str) -> f32 {
        let p = spec.params.iter().find(|p| p.name == name);
        let v = self.params.get(name).copied().or(p.map(|p| p.default)).unwrap_or(0.0);
        match p {
            Some(p) if v.is_finite() => v.clamp(p.min, p.max),
            Some(p) => p.default,
            None => 0.0,
        }
    }
}

impl Recipe {
    /// Every operation once, in schema order, at its neutral values.
    pub fn neutral(seed: u32) -> Self {
        Self { version: RECIPE_VERSION, intent: None, seed, steps: ops::schema().iter().map(Step::neutral).collect() }
    }

    /// Bring an arbitrary recipe (from a file, from Claude, from an old version) into the
    /// canonical shape: one step per known operation, schema order, values clamped to range.
    /// Unknown operations and unknown parameters are dropped; the names are returned so the
    /// caller can report them instead of failing silently.
    pub fn canonical(&self) -> (Recipe, Vec<String>) {
        let schema = ops::schema();
        let mut dropped = Vec::new();
        for s in &self.steps {
            match schema.iter().find(|o| o.op == s.op) {
                None => dropped.push(s.op.clone()),
                Some(spec) => {
                    for k in s.params.keys() {
                        if !spec.params.iter().any(|p| p.name == k) {
                            dropped.push(format!("{}.{}", s.op, k));
                        }
                    }
                }
            }
        }
        let steps = schema
            .iter()
            .map(|spec| match self.steps.iter().find(|s| s.op == spec.op) {
                None => Step::neutral(spec),
                Some(s) => Step {
                    op: spec.op.to_string(),
                    params: spec.params.iter().map(|p| (p.name.to_string(), s.get(spec, p.name))).collect(),
                    strength: if s.strength.is_finite() { s.strength.clamp(0.0, 1.0) } else { 1.0 },
                    enabled: s.enabled,
                    why: s.why.clone().filter(|w| !w.trim().is_empty()),
                },
            })
            .collect();
        (Recipe { version: RECIPE_VERSION, intent: self.intent.clone(), seed: self.seed, steps }, dropped)
    }

    /// True when rendering this recipe returns the source unchanged.
    pub fn is_identity(&self) -> bool {
        self.steps.iter().all(|s| !ops::is_active(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_recipe_is_identity_and_canonical() {
        let r = Recipe::neutral(7);
        assert!(r.is_identity());
        let (c, dropped) = r.canonical();
        assert_eq!(c, r);
        assert!(dropped.is_empty());
    }

    #[test]
    fn canonical_clamps_and_reports_unknowns() {
        let json = r#"{"steps":[
            {"op":"exposure","params":{"ev":99,"bogus":1}},
            {"op":"teleport","params":{}},
            {"op":"vibrance","params":{"amount":"NaN"},"strength":5}
        ]}"#;
        // "NaN" as a string is a type error, so use a parseable variant for the vibrance step.
        let json = json.replace("\"NaN\"", "0.2");
        let r: Recipe = serde_json::from_str(&json).expect("parse");
        let (c, dropped) = r.canonical();
        let ev = c.steps.iter().find(|s| s.op == "exposure").expect("exposure").params["ev"];
        assert!(ev <= 3.0);
        assert!(dropped.contains(&"teleport".to_string()) && dropped.contains(&"exposure.bogus".to_string()));
        let vib = c.steps.iter().find(|s| s.op == "vibrance").expect("vibrance");
        assert_eq!(vib.strength, 1.0);
        assert_eq!(c.steps.len(), ops::schema().len());
    }
}
