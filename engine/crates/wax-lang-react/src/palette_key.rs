pub(crate) fn integer_segment(value: f64) -> Option<String> {
    (value.is_finite() && value >= 0.0 && value.fract() == 0.0).then(|| value.to_string())
}
