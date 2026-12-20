use super::design_conformance_case::DesignConformanceCase;
use super::design_system::all_design_presets_ref;
use super::types::ConformanceFinding;
use serde::Serialize;
use std::fmt::Write as _;

/// CI-facing conformance matrix across design presets and motion policies.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DesignConformanceMatrix {
    pub cases: Vec<DesignConformanceCase>,
}

impl DesignConformanceMatrix {
    pub fn all_presets() -> Self {
        let presets = all_design_presets_ref();
        let mut cases = Vec::with_capacity(presets.len() * 2);
        for (preset_id, system) in presets {
            let token_count = system.style_dictionary_token_count();
            for reduced_motion in [false, true] {
                cases.push(DesignConformanceCase {
                    preset_id,
                    reduced_motion,
                    report: system.conformance_report(reduced_motion),
                    motion: system.motion_spec(reduced_motion),
                    token_count,
                });
            }
        }
        Self { cases }
    }

    pub fn passed(&self) -> bool {
        self.cases.iter().all(DesignConformanceCase::passed)
    }

    /// Breaking-change gate across all presets and motion policies: panics
    /// with the markdown table on failure so CI logs the offending preset.
    ///
    /// # Panics
    ///
    /// Panics when any preset/motion case fails conformance.
    pub fn assert_all_pass(&self) {
        assert!(
            self.passed(),
            "design conformance gate failed:\n{}",
            self.to_markdown_table()
        );
    }

    pub fn findings(&self) -> Vec<(&DesignConformanceCase, &ConformanceFinding)> {
        let mut findings = Vec::new();
        for case in &self.cases {
            for finding in &case.report.findings {
                findings.push((case, finding));
            }
        }
        findings
    }

    pub fn to_markdown_table(&self) -> String {
        let mut output = String::with_capacity(128 + self.cases.len() * 64);
        output.push_str(
            "| preset | motion | tokens | status | findings |\n\
             | --- | --- | ---: | --- | --- |\n",
        );
        for case in &self.cases {
            let _ = write!(
                output,
                "| {} | {} | {} | {} | ",
                case.preset_id,
                case.motion_label(),
                case.token_count,
                if case.passed() { "pass" } else { "fail" },
            );
            if case.report.findings.is_empty() {
                output.push_str("none");
            } else {
                for (i, finding) in case.report.findings.iter().enumerate() {
                    if i > 0 {
                        output.push_str(", ");
                    }
                    output.push_str(finding.id);
                }
            }
            output.push_str(" |\n");
        }
        output
    }
}
