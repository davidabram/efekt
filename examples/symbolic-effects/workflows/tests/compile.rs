//! Workflows that the compiler rejects, although only the contracts of another crate say why.

#[test]
fn contracts_of_another_crate_are_checked() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
