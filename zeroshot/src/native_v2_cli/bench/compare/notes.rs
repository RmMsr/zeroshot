//! The last section of the card, the only place for its warnings and notes.
use super::Comparison;
use super::conditions::{ConditionsContrast, PartContrast};
use super::gradings::{Configuration, GradingsContrast, Group};
use crate::native_v2_cli::bench::grading::GraderKind;
use crate::native_v2_cli::bench::parts::PartValue;
use crate::native_v2_cli::bench::text::{
    INCOMPLETE, UNCERTAIN, UNKNOWN, count, escape, part_rows, part_value, quoted, short_digest,
};

impl Comparison {
    /// What the document says about both sides comes first, then what only the card needs.
    pub(super) fn all_notes(&self) -> Vec<String> {
        let mut notes: Vec<_> = self.warnings.iter().map(|it| warning(it)).collect();
        notes.extend(self.notes.iter().cloned());
        let unknown: Vec<_> = self
            .measurements
            .iter()
            .filter(|measured| measured.contrast.is_unknown())
            .map(|measured| measured.measurement)
            .collect();
        if !unknown.is_empty() {
            notes.push(format!("Unknown on both sides: {}", unknown.join(", ")));
        }
        let mut sides = self.measurements.iter().map(|it| &it.contrast.sides);
        if sides.any(|sides| sides.baseline.incomplete || sides.compared.incomplete) {
            notes.push(INCOMPLETE.to_owned());
        }
        notes.extend(self.conditions.notes());
        if let Some(gradings) = &self.gradings {
            notes.extend(gradings.notes());
        }
        notes
    }
}

fn warning(text: &str) -> String {
    format!("Warning: {text}")
}

fn listed(ids: &[String]) -> String {
    let ids: Vec<_> = ids.iter().map(|id| escape(id)).collect();
    ids.join(", ")
}

fn is_left_to_harness(part: &PartContrast) -> bool {
    let mut values = part.values.baseline.iter().chain(&part.values.compared);
    values.any(|counted| counted.value == PartValue::HarnessDefault)
}

impl ConditionsContrast {
    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let parts: Vec<_> = part_rows(&self.unconfirmed, &self.efforts)
            .into_iter()
            .map(|(name, part)| {
                if is_left_to_harness(part) {
                    format!("{name} ({})", part_value(&PartValue::HarnessDefault))
                } else {
                    name
                }
            })
            .collect();
        if !parts.is_empty() {
            let reason = if self.unconfirmed.iter().any(is_left_to_harness) {
                UNCERTAIN.to_owned()
            } else {
                format!("a value is {UNKNOWN}")
            };
            notes.push(format!(
                "Cannot be confirmed as equal, because {reason}: {}",
                parts.join(", ")
            ));
        }
        for (side, ids) in self.unknown_samples.named() {
            if !ids.is_empty() {
                notes.push(format!(
                    "Conditions unknown for {} of {side}: {}",
                    count(ids.len(), "sample"),
                    listed(ids)
                ));
            }
        }
        notes
    }
}

impl GradingsContrast {
    fn notes(&self) -> Vec<String> {
        let mut notes: Vec<_> = self.groups.iter().flat_map(Group::notes).collect();
        for (side, ids) in self.samples_without_result.named() {
            if !ids.is_empty() {
                notes.push(format!(
                    "Gradings are not compared for {} of {side} without a grading result: {}",
                    count(ids.len(), "sample"),
                    listed(ids)
                ));
            }
        }
        notes.extend(self.hint.map(str::to_owned));
        notes
    }
}

impl Configuration {
    /// The kind and the short digest.
    pub(super) fn name(&self) -> String {
        let kind = match self.kind {
            GraderKind::Check => "check",
            GraderKind::Review => "review",
        };
        format!("{kind} {}", short_digest(self.fingerprint.as_str()))
    }

    /// The name, and the command of a check.
    pub(super) fn text(&self) -> String {
        let mut text = self.name();
        if let Some(command) = &self.command {
            let arguments: Vec<_> = command.as_slice().iter().map(|it| quoted(it)).collect();
            text.push_str(&format!("  [{}]", arguments.join(", ")));
        }
        text
    }
}

impl Group {
    fn notes(&self) -> Vec<String> {
        let grader = self.configuration.name();
        let warnings = self.warnings.iter();
        let mut notes: Vec<_> = warnings
            .map(|text| warning(&format!("{grader}: {text}")))
            .collect();
        let unknown = &self.configuration.unknown_parts;
        if !unknown.is_empty() {
            notes.push(format!(
                "{grader}: cannot be confirmed as equal, because the value is unknown: {}",
                listed(unknown)
            ));
        }
        let efforts: Vec<_> = part_rows(
            &self.configuration.unconfirmed_efforts,
            &self.configuration.efforts,
        )
        .iter()
        .map(|(name, effort)| format!("{name} is {}", part_value(&effort.value)))
        .collect();
        if !efforts.is_empty() {
            notes.push(format!(
                "{grader}: cannot be confirmed as equal: {}",
                efforts.join(", ")
            ));
        }
        notes
    }
}
