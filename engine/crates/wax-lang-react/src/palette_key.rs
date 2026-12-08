//! Helpers for matching numeric palette keys across React discovery and scans.

const MAX_EXACT_INTEGER: f64 = 9_007_199_254_740_992.0;

// Palette shade indices are small; reject values outside JS's exact integer range.
pub(crate) fn integer_segment(value: f64) -> Option<String> {
    (value.is_finite() && (0.0..MAX_EXACT_INTEGER).contains(&value) && value.fract() == 0.0)
        .then(|| value.to_string())
}
