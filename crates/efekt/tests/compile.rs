//! Checks that the compiler rejects incorrect uses of effects.

#[test]
fn incorrect_uses_do_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/error_mismatch.rs");
    cases.compile_fail("tests/ui/output_mismatch.rs");
    cases.compile_fail("tests/ui/run_twice.rs");
    cases.compile_fail("tests/ui/wrong_environment.rs");
}

#[test]
fn local_effects_are_not_send() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/send_environment_is_not_sync.rs");
    cases.compile_fail("tests/ui/send_rc_across_suspension.rs");
    cases.compile_fail("tests/ui/send_rc_captured.rs");
}

#[test]
fn documented_limitations_still_apply() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/limitation_output_borrows_environment.rs");
}
