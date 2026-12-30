//! Checks that the compiler accepts complete environments and rejects incomplete ones.

#[test]
fn requirements_are_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/complete_environment.rs");
    cases.compile_fail("tests/ui/missing_environment.rs");
    cases.compile_fail("tests/ui/missing_service.rs");
    cases.compile_fail("tests/ui/undeclared_requirement.rs");
    cases.compile_fail("tests/ui/wrong_implementation.rs");
}
