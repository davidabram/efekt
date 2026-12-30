//! Checks that the compiler rejects incomplete environments and unsound tasks.

#[test]
fn requirements_are_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/complete_environment.rs");
    cases.compile_fail("tests/ui/missing_environment.rs");
    cases.compile_fail("tests/ui/missing_service.rs");
    cases.compile_fail("tests/ui/undeclared_nested_requirement.rs");
    cases.compile_fail("tests/ui/undeclared_requirement.rs");
    cases.compile_fail("tests/ui/wrong_implementation.rs");
}

#[test]
fn spawning_is_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/spawn_send.rs");
    cases.compile_fail("tests/ui/spawn_borrowed_environment.rs");
    cases.compile_fail("tests/ui/spawn_generic_async_fn.rs");
    cases.compile_fail("tests/ui/spawn_missing_service.rs");
    cases.compile_fail("tests/ui/spawn_non_send_service.rs");
}
