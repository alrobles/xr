use proptest::prelude::*;
use xr_mcp::check_source_with_timings;
use xr_mcp::server::handle_mcp_jsonrpc;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn check_source_never_panics_on_arbitrary_input(s in ".*") {
        let _ = check_source_with_timings("fuzz.xr", &s, 1);
    }

    #[test]
    fn handle_mcp_jsonrpc_never_panics_on_arbitrary_input(s in ".*") {
        let _ = handle_mcp_jsonrpc(&s);
    }
}

#[test]
fn handles_unicode_nul_deep_nesting_and_malformed_types_without_panic() {
    let cases = [
        "",
        "\0\0\0",
        "0::<\0",
        "0::<?\0",
        "f <- function(x: Vec<1>) x",
        "f <- function(x: DataFrame<{1}>) x",
        "María José <- function(x <: ) <: UnknownType { {{{{{[[[[[(((((",
        "x <- '🚀🔥👨‍👩‍👧‍👦'\n(((((((()))))))",
        &"(".repeat(256),
        &"x <- x + 1\n".repeat(100),
    ];
    for case in cases {
        let _ = check_source_with_timings("María José/fuzz.xr", case, 1);
    }
}
