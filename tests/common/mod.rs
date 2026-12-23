// Shared non-vacuity oracle assertions for integration tests (#2056).
// Each test crate compiles `common` independently, so constructors used by only
// a subset of suites carry `#[allow(dead_code)]`.

#[derive(Debug, Clone)]
pub struct OracleNonVacuityReport {
    pub oracle_name: &'static str,
    pub comparisons: u64,
    pub cache_hits: u64,
    pub cache_invalidations: u64,
    pub positive_controls_fired: u64,
    pub negative_controls_rejected: u64,
    pub not_covered: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct OracleRequirements {
    pub require_comparisons: bool,
    pub require_cache_hits: bool,
    pub require_cache_invalidations: bool,
    pub require_positive_controls: bool,
    pub require_negative_controls: bool,
    pub require_not_covered_declared: bool,
}

impl OracleRequirements {
    #[allow(dead_code)]
    pub const fn cache_oracle() -> Self {
        Self {
            require_comparisons: true,
            require_cache_hits: true,
            require_cache_invalidations: true,
            require_positive_controls: true,
            require_negative_controls: true,
            require_not_covered_declared: true,
        }
    }

    #[allow(dead_code)]
    pub const fn controls_oracle() -> Self {
        // Controls CLI intentionally runs without cache persistence, so cache
        // hit/invalidation counters are not required for controls oracles.
        Self {
            require_comparisons: true,
            require_cache_hits: false,
            require_cache_invalidations: false,
            require_positive_controls: true,
            require_negative_controls: true,
            require_not_covered_declared: true,
        }
    }
}

impl OracleNonVacuityReport {
    pub fn validate(&self, req: &OracleRequirements) -> Result<String, Vec<String>> {
        let mut violations = Vec::new();
        if self.oracle_name.trim().is_empty() {
            violations.push("oracle_name must not be empty".to_string());
        }
        if req.require_comparisons && self.comparisons == 0 {
            violations.push("comparisons must be > 0 (vacuous oracle)".to_string());
        }
        if req.require_cache_hits && self.cache_hits == 0 {
            violations.push("cache_hits must be > 0 (cache hit path never fired)".to_string());
        }
        if req.require_cache_invalidations && self.cache_invalidations == 0 {
            violations.push(
                "cache_invalidations must be > 0 (invalidation path never fired)".to_string(),
            );
        }
        if req.require_positive_controls && self.positive_controls_fired == 0 {
            violations.push(
                "positive_controls_fired must be > 0 (known positive control never accepted)"
                    .to_string(),
            );
        }
        if req.require_negative_controls && self.negative_controls_rejected == 0 {
            violations.push(
                "negative_controls_rejected must be > 0 (known negative control never rejected)"
                    .to_string(),
            );
        }
        if req.require_not_covered_declared {
            if self.not_covered.is_empty() {
                violations.push(
                    "not_covered must declare uncovered lanes instead of claiming silent completeness"
                        .to_string(),
                );
            } else if self.not_covered.iter().any(|lane| lane.trim().is_empty()) {
                violations.push("not_covered must not contain blank lane names".to_string());
            }
        }

        if violations.is_empty() {
            Ok(format!(
                "[oracle-non-vacuity] {}: comparisons={} cache_hits={} cache_invalidations={} positive_controls={} negative_controls={} not_covered=[{}]",
                self.oracle_name,
                self.comparisons,
                self.cache_hits,
                self.cache_invalidations,
                self.positive_controls_fired,
                self.negative_controls_rejected,
                self.not_covered.join(", "),
            ))
        } else {
            Err(violations)
        }
    }

    pub fn assert_non_vacuous(&self, req: &OracleRequirements) -> String {
        match self.validate(req) {
            Ok(summary) => {
                eprintln!("{summary}");
                summary
            }
            Err(violations) => panic!(
                "oracle `{}` failed non-vacuity check:\n- {}",
                self.oracle_name,
                violations.join("\n- ")
            ),
        }
    }
}

pub fn assert_validator_rejects_vacuous_reports() {
    let baseline = OracleNonVacuityReport {
        oracle_name: "self_test",
        comparisons: 2,
        cache_hits: 1,
        cache_invalidations: 1,
        positive_controls_fired: 1,
        negative_controls_rejected: 1,
        not_covered: &["uncovered_lane_example"],
    };
    let cache_req = OracleRequirements::cache_oracle();
    assert!(
        baseline.validate(&cache_req).is_ok(),
        "valid baseline report must pass"
    );

    let empty_name = OracleNonVacuityReport {
        oracle_name: "  ",
        ..baseline.clone()
    };
    assert!(
        empty_name.validate(&cache_req).is_err(),
        "blank oracle_name must fail non-vacuity"
    );

    let zero_comparisons = OracleNonVacuityReport {
        comparisons: 0,
        ..baseline.clone()
    };
    assert!(
        zero_comparisons.validate(&cache_req).is_err(),
        "zero comparisons must fail non-vacuity"
    );

    let zero_hits = OracleNonVacuityReport {
        cache_hits: 0,
        ..baseline.clone()
    };
    assert!(
        zero_hits.validate(&cache_req).is_err(),
        "zero cache hits must fail cache oracle non-vacuity"
    );

    let zero_invalidations = OracleNonVacuityReport {
        cache_invalidations: 0,
        ..baseline.clone()
    };
    assert!(
        zero_invalidations.validate(&cache_req).is_err(),
        "zero cache invalidations must fail cache oracle non-vacuity"
    );

    let zero_positive = OracleNonVacuityReport {
        positive_controls_fired: 0,
        ..baseline.clone()
    };
    assert!(
        zero_positive.validate(&cache_req).is_err(),
        "zero positive controls must fail non-vacuity"
    );

    let zero_negative = OracleNonVacuityReport {
        negative_controls_rejected: 0,
        ..baseline.clone()
    };
    assert!(
        zero_negative.validate(&cache_req).is_err(),
        "zero negative controls must fail non-vacuity"
    );

    let missing_not_covered = OracleNonVacuityReport {
        not_covered: &[],
        ..baseline.clone()
    };
    assert!(
        missing_not_covered.validate(&cache_req).is_err(),
        "missing not_covered declaration must fail non-vacuity"
    );

    let blank_not_covered = OracleNonVacuityReport {
        not_covered: &[" "],
        ..baseline.clone()
    };
    assert!(
        blank_not_covered.validate(&cache_req).is_err(),
        "blank not_covered entry must fail non-vacuity"
    );

    let controls_req = OracleRequirements::controls_oracle();
    let controls_zero_cache = OracleNonVacuityReport {
        cache_hits: 0,
        cache_invalidations: 0,
        ..baseline.clone()
    };
    assert!(
        controls_zero_cache.validate(&controls_req).is_ok(),
        "controls oracle does not require cache counters"
    );
    let controls_zero_negative = OracleNonVacuityReport {
        cache_hits: 0,
        cache_invalidations: 0,
        negative_controls_rejected: 0,
        ..baseline
    };
    assert!(
        controls_zero_negative.validate(&controls_req).is_err(),
        "controls oracle must reject zero negative controls"
    );
}
