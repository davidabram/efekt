/// The return type of an effectful function.
///
/// Only [`Result`] implements it. `#[effect]` uses it to find the output and the error behind a type
/// alias, such as `std::io::Result<A>`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `Result`",
    label = "an effectful function returns a `Result<A, E>`"
)]
pub trait Outcome {
    /// The output of the effect.
    type Output;

    /// The error of the effect.
    type Error;
}

impl<A, E> Outcome for Result<A, E> {
    type Output = A;
    type Error = E;
}
