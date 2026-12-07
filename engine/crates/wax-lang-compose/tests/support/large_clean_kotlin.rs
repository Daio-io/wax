use std::fmt::Write as _;

pub fn source() -> String {
    let mut source = String::from(
        r#"
package com.example

annotation class Composable

fun PrimaryButton() {}
"#,
    );
    for index in 0..256 {
        writeln!(
            source,
            r#"
private fun helper{index}(value: Int): Int {{
    if (value > 0) {{
        if (value > 1) {{
            return value + {index}
        }}
    }}
    return value
}}"#,
        )
        .expect("write Kotlin declaration");
    }
    source.push_str(
        r#"
@Composable
public fun TrailingButton() {
    /* café */ PrimaryButton()
}

@Composable
public fun TrailingScreen() {
    TrailingButton()
}

"#,
    );
    source
}
