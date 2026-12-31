//! Checks contracts that differ from what the functions do for one of the outcomes.

#[test]
fn incorrect_contracts_do_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/retries.rs");
    cases.compile_fail("tests/ui/transactions.rs");
    cases.compile_fail("tests/ui/workflows.rs");
}
