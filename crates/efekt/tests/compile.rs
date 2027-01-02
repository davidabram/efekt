//! Checks what the compiler accepts and rejects.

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
    cases.compile_fail("tests/ui/effect_not_send.rs");
    cases.compile_fail("tests/ui/graded_not_send.rs");
    cases.compile_fail("tests/ui/send_environment_is_not_sync.rs");
    cases.compile_fail("tests/ui/send_rc_across_suspension.rs");
    cases.compile_fail("tests/ui/send_rc_captured.rs");
}

#[test]
fn services_are_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/service_forms.rs");
    cases.pass("tests/ui/service_hygiene.rs");
    cases.pass("tests/ui/service_send.rs");
    cases.pass("tests/ui/service_send_conditional_parameters.rs");
    cases.pass("tests/ui/service_send_parameter_lints.rs");
    cases.pass("tests/ui/service_send_single_line.rs");
    cases.compile_fail("tests/ui/service_misuse.rs");
    cases.compile_fail("tests/ui/service_name_conflict.rs");
    cases.compile_fail("tests/ui/service_send_local_implementation.rs");
    cases.compile_fail("tests/ui/service_send_denied_lint.rs");
    cases.compile_fail("tests/ui/service_send_local_receiver.rs");
    cases.compile_fail("tests/ui/service_send_mutable_receiver.rs");
    cases.compile_fail("tests/ui/service_send_unused_braces.rs");
    cases.compile_fail("tests/ui/service_send_wrong_output.rs");
    cases.compile_fail("tests/ui/service_wrong_signature.rs");
}

#[test]
fn effectful_functions_are_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/effect_forms.rs");
    cases.pass("tests/ui/effect_hygiene.rs");
    cases.pass("tests/ui/effect_requirements.rs");
    cases.pass("tests/ui/effect_standard_macros.rs");
    cases.compile_fail("tests/ui/effect_misuse.rs");
    cases.compile_fail("tests/ui/effect_missing_service.rs");
    cases.compile_fail("tests/ui/effect_nested_misuse.rs");
    cases.compile_fail("tests/ui/effect_requirements_misuse.rs");
    cases.compile_fail("tests/ui/effect_unknown_service.rs");
    cases.compile_fail("tests/ui/effect_wrong_types.rs");
}

#[test]
fn contracts_are_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/graded_forms.rs");
    cases.pass("tests/ui/graded_lifetime_forms.rs");
    cases.pass("tests/ui/graded_loop_forms.rs");
    cases.pass("tests/ui/graded_outcome_forms.rs");
    cases.compile_fail("tests/ui/graded_adapter_names.rs");
    cases.compile_fail("tests/ui/graded_ambiguous_label.rs");
    cases.compile_fail("tests/ui/graded_ambiguous_lifetimes.rs");
    cases.compile_fail("tests/ui/graded_budget_exceeded.rs");
    cases.compile_fail("tests/ui/graded_bypass.rs");
    cases.compile_fail("tests/ui/graded_count_mismatch.rs");
    cases.compile_fail("tests/ui/graded_elided_lifetimes.rs");
    cases.compile_fail("tests/ui/graded_lifetime_variance.rs");
    cases.compile_fail("tests/ui/graded_lifetimes.rs");
    cases.compile_fail("tests/ui/graded_loops.rs");
    cases.compile_fail("tests/ui/graded_generics.rs");
    cases.compile_fail("tests/ui/graded_misuse.rs");
    cases.compile_fail("tests/ui/graded_outcome_misuse.rs");
    cases.compile_fail("tests/ui/graded_outcomes.rs");
    cases.compile_fail("tests/ui/graded_overflowing_literals.rs");
    cases.compile_fail("tests/ui/graded_own_computation.rs");
    cases.compile_fail("tests/ui/graded_reserved_names.rs");
    cases.compile_fail("tests/ui/graded_pattern_names.rs");
    cases.compile_fail("tests/ui/graded_piecewise_misuse.rs");
    cases.compile_fail("tests/ui/graded_stored_outcomes.rs");
    cases.compile_fail("tests/ui/graded_stored_paths.rs");
    cases.compile_fail("tests/ui/graded_symbolic_counts.rs");
    cases.compile_fail("tests/ui/graded_symbolic_forged.rs");
    cases.compile_fail("tests/ui/graded_symbolic_labels.rs");
    cases.compile_fail("tests/ui/graded_symbolic_misuse.rs");
    cases.compile_fail("tests/ui/graded_symbolic_slices.rs");
    cases.compile_fail("tests/ui/graded_undeclared_effect.rs");
    cases.compile_fail("tests/ui/graded_unknown_effect.rs");
}

#[cfg(feature = "alloc")]
#[test]
fn only_vectors_that_cannot_change_have_a_length() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/graded_vectors.rs");
}

/// Every function in these programs can violate its contract when it runs.
#[test]
fn functions_that_can_violate_their_contract_do_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/graded_ambiguous_accessor.rs");
    cases.compile_fail("tests/ui/graded_compound_assignment_order.rs");
    cases.compile_fail("tests/ui/graded_conditional_compilation.rs");
    cases.compile_fail("tests/ui/graded_flat_outcomes.rs");
    cases.compile_fail("tests/ui/graded_outcome_names.rs");
    cases.compile_fail("tests/ui/graded_stored_names.rs");
    cases.compile_fail("tests/ui/graded_adapters.rs");
    cases.compile_fail("tests/ui/graded_dataflow.rs");
    cases.compile_fail("tests/ui/graded_invalid_number.rs");
    cases.compile_fail("tests/ui/graded_labels.rs");
    cases.compile_fail("tests/ui/graded_length_cases.rs");
    cases.compile_fail("tests/ui/graded_length_evidence.rs");
    cases.compile_fail("tests/ui/graded_lengths.rs");
    cases.compile_fail("tests/ui/graded_macro_names.rs");
    cases.compile_fail("tests/ui/graded_macros.rs");
    cases.compile_fail("tests/ui/graded_patterns.rs");
    cases.compile_fail("tests/ui/graded_piecewise.rs");
}

#[test]
fn environments_are_checked_at_compile_time() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/ui/environment_forms.rs");
    cases.compile_fail("tests/ui/environment_duplicate_alias.rs");
    cases.compile_fail("tests/ui/environment_misuse.rs");
    cases.compile_fail("tests/ui/environment_missing_service.rs");
    cases.compile_fail("tests/ui/environment_wrong_implementation.rs");
    cases.compile_fail("tests/ui/environment_wrong_service.rs");
}

#[test]
fn documented_limitations_still_apply() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/limitation_effect_output_borrows_environment.rs");
    cases.compile_fail("tests/ui/limitation_output_borrows_environment.rs");
    cases.compile_fail("tests/ui/limitation_service_extends_service.rs");
    cases.compile_fail("tests/ui/limitation_stored_outcomes.rs");
}
