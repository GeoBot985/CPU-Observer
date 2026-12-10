#[cfg(windows)]
pub mod capture;
pub mod decode;
pub mod lifecycle;
pub mod performance;
pub mod resolver;
#[cfg(windows)]
pub mod ui;

#[cfg(test)]
mod validation_contract_tests {
    const CPU01R_SCRIPT: &str = include_str!("../tools/validation/cpu01r.ps1");

    #[test]
    fn validation_script_writes_and_reports_the_same_evidence_filename() {
        let evidence_name = "cpu01-validation.json";
        assert_eq!(CPU01R_SCRIPT.matches(evidence_name).count(), 2);
        assert!(CPU01R_SCRIPT.contains("Set-Content -Encoding utf8 (Join-Path $evidence"));
        assert!(CPU01R_SCRIPT.contains("Write-Output (Join-Path $evidence"));
    }

    #[test]
    fn build_identity_is_embedded_from_the_current_cargo_build() {
        let build_id = env!("ETW_PROBE_BUILD_ID");
        assert!(!build_id.is_empty());
        assert!(build_id.ends_with(concat!("-", env!("CARGO_PKG_VERSION"))));
    }
}
pub mod ui_controls;

pub fn increment_label_count(counts: &mut std::collections::BTreeMap<String, u64>, label: &str) {
    *counts.entry(label.to_ascii_lowercase()).or_default() += 1;
}

#[cfg(test)]
mod label_tests {
    #[test]
    fn headless_json_label_counts_merge_case_variants() {
        let mut counts = std::collections::BTreeMap::new();
        super::increment_label_count(&mut counts, "USER32.dll");
        super::increment_label_count(&mut counts, "user32.dll");
        assert_eq!(counts.len(), 1);
        assert_eq!(counts.get("user32.dll"), Some(&2));
    }
}
