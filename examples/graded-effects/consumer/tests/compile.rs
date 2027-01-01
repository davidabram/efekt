//! Checks contracts that depend on several other crates.

#[test]
fn contracts_are_checked_across_crates() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/downstream.rs");
    cases.compile_fail("tests/ui/budget_exceeded.rs");
    cases.compile_fail("tests/ui/count_mismatch.rs");
    cases.compile_fail("tests/ui/lifetimes.rs");
    cases.compile_fail("tests/ui/loops.rs");
    cases.compile_fail("tests/ui/outcomes.rs");
    cases.compile_fail("tests/ui/same_name.rs");
    cases.compile_fail("tests/ui/stored_outcomes.rs");
    cases.compile_fail("tests/ui/undeclared_effect.rs");
    cases.compile_fail("tests/ui/unknown_effect.rs");
}
