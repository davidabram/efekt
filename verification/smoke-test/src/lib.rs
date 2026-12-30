//! Checks that the Verus toolchain accepts a correct proof and rejects an incorrect one.

use vstd::prelude::*;

verus! {

/// Returns the largest element of a non-empty slice.
///
/// The ghost variable `witness` tracks the index of the current maximum. It exists only during
/// verification and proves that the result is an element of the slice.
pub fn max(values: &[u64]) -> (result: u64)
    requires
        values@.len() > 0,
    ensures
        values@.contains(result),
        forall|k: int| 0 <= k < values@.len() ==> values@[k] <= result,
{
    let mut result = values[0];
    let ghost mut witness: int = 0;
    let mut i: usize = 1;
    while i < values.len()
        invariant
            1 <= i <= values@.len(),
            0 <= witness < i,
            values@[witness] == result,
            forall|k: int| 0 <= k < i ==> values@[k] <= result,
        decreases values@.len() - i,
    {
        if values[i] > result {
            result = values[i];
            proof {
                witness = i as int;
            }
        }
        i += 1;
    }
    result
}

/// Promises more than its body delivers, so Verus must reject it.
#[cfg(feature = "invalid-postcondition")]
pub fn successor(n: u64) -> (result: u64)
    requires
        n < u64::MAX,
    ensures
        result > n + 1,
{
    n + 1
}

}
