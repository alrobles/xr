//! Parser rules for Extended R (`xr`) gradual type annotations and type declarations.

use crate::diagnostics;
use crate::lexer::RReLexContext;
use crate::parser::RParser;
use crate::parser::Scope;
use crate::syntax::binding_power::BindingPower;
use crate::syntax::braced_statements::parse_braced_statements;
use crate::syntax::call::parse_call_arguments;
use crate::syntax::expr::parse_expression;
use crate::syntax::restrictions::BinaryEqualsAssign;
use air_r_syntax::RSyntaxKind::*;
use air_r_syntax::T;
use biome_parser::CompletedMarker;
use biome_parser::Parser;
use biome_parser::ParserProgress;
use biome_parser::prelude::NthToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NewlinePolicy {
    Allow,
    ForbidUnparenthesized,
}

fn check_newline_guard(p: &mut RParser, policy: NewlinePolicy, code_msg: &str) {
    if policy == NewlinePolicy::ForbidUnparenthesized && p.has_preceding_line_break() {
        p.error(p.err_builder(code_msg, p.cur_range()));
    }
}

/// Parses `: TypeExpr` for formal parameters, return types, and `for` loop variables.
pub(crate) fn parse_colon_type_annotation(p: &mut RParser) -> CompletedMarker {
    let m = p.start();
    p.bump(T![:]);
    parse_type_expr(p, NewlinePolicy::Allow);
    m.complete(p, XR_TYPE_ANNOTATION)
}

/// Parses a function return type `: TypeExpr` followed by a mandatory `{ ... }` block.
pub(crate) fn parse_function_return_and_body(p: &mut RParser) {
    if p.at(T![:]) {
        parse_colon_type_annotation(p);
        if p.at(T!['{']) {
            parse_braced_statements(p);
        } else {
            p.error(p.err_builder(
                "[XR0003] Return type annotation requires a braced '{ ... }' function body",
                p.cur_range(),
            ));
            let _ = parse_expression(p, BindingPower::LOWEST, BinaryEqualsAssign::Allow);
        }
    } else if p.at(T![->]) || p.at(T![<:]) {
        let found = if p.at(T![->]) { "->" } else { "<:" };
        p.error(p.err_builder(
            format!("[XR0005] Use ':' instead of '{found}' for function return type annotation"),
            p.cur_range(),
        ));
        let ann = p.start();
        p.bump_any();
        parse_type_expr(p, NewlinePolicy::Allow);
        ann.complete(p, XR_TYPE_ANNOTATION);
        if p.at(T!['{']) {
            parse_braced_statements(p);
        } else {
            p.error(p.err_builder(
                "[XR0003] Return type annotation requires a braced '{ ... }' function body",
                p.cur_range(),
            ));
            let _ = parse_expression(p, BindingPower::LOWEST, BinaryEqualsAssign::Allow);
        }
    } else {
        crate::syntax::body::parse_body_expression(p)
            .or_add_diagnostic(p, diagnostics::expected_function_body);
    }
}

/// Parses `Ident <: InlineTypeExpr (<- | =) Expr`.
pub(crate) fn parse_local_typed_bind(
    p: &mut RParser,
    lhs: CompletedMarker,
    binary_equals_assign: BinaryEqualsAssign,
) -> CompletedMarker {
    let is_ident = lhs.kind(p) == R_IDENTIFIER;
    let lhs_range = lhs.range(p);
    let m = lhs.precede(p);
    if !is_ident {
        p.error_in_order(p.err_builder(
            "[XR0001] Local typed binding '<:' requires an identifier on the left-hand side",
            lhs_range,
        ));
    }

    let ann = p.start();
    p.bump(T![<:]);
    parse_type_expr(p, NewlinePolicy::ForbidUnparenthesized);
    ann.complete(p, XR_TYPE_ANNOTATION);

    check_newline_guard(
        p,
        NewlinePolicy::ForbidUnparenthesized,
        "[XR0002] Unparenthesized newline is forbidden inside '<:' inline type annotation",
    );

    if p.eat(T![<-]) {
        // standard left assignment
    } else if p.at(T![=]) {
        if binary_equals_assign == BinaryEqualsAssign::Deny {
            p.error(p.err_builder(
                "[XR0004] '=' assignment is not allowed in local typed binding inside conditions or call arguments",
                p.cur_range(),
            ));
        }
        p.bump(T![=]);
    } else {
        p.error(diagnostics::expected_token(p, T![<-]));
    }

    parse_expression(p, BindingPower::BINARY_LEFT_ASSIGN, binary_equals_assign)
        .or_add_diagnostic(p, diagnostics::expected_expression);

    m.complete(p, XR_LOCAL_TYPE_BIND)
}

/// Returns `true` when at the start of `type Ident ... = TypeExpr ;?`.
pub(crate) fn is_type_decl_start(p: &mut RParser) -> bool {
    p.cur() == IDENT
        && p.cur_text() == "type"
        && p.nth(1) == IDENT
        && !p.has_nth_preceding_line_break(1)
}

/// Parses top-level `type Ident TypeParams? = TypeExpr ;?`.
pub(crate) fn parse_type_decl(p: &mut RParser) -> CompletedMarker {
    let m = p.start();
    p.bump(IDENT); // `type`
    p.expect(IDENT);

    if p.at(T![<]) {
        parse_type_param_list(p);
    }

    p.expect(T![=]);
    parse_type_expr(p, NewlinePolicy::Allow);

    if !p.has_preceding_line_break() {
        p.eat(T![;]);
    }

    m.complete(p, XR_TYPE_DECL)
}

fn parse_type_param_list(p: &mut RParser) {
    p.bump(T![<]);
    let mut progress = ParserProgress::default();
    let mut first = true;
    while !p.at(T![EOF]) && !p.at(T![>]) && !p.at(T![>=]) {
        progress.assert_progressing(p);
        if !first && !p.eat(T![,]) {
            p.error(diagnostics::expected_token(p, T![,]));
            break;
        }
        first = false;
        if !p.eat(IDENT) {
            p.error(diagnostics::expected_token(p, IDENT));
            break;
        }
    }
    expect_closing_angle(p, NewlinePolicy::Allow);
}

/// Returns `true` when at `::<` turbofish generic instantiation.
pub(crate) fn is_turbofish_call_start(p: &mut RParser) -> bool {
    p.at(T![::]) && p.nth(1) == T![<]
}

/// Parses `Expr ::< InlineTypeArgList > ( ArgList? )`.
pub(crate) fn parse_turbofish_call(p: &mut RParser, lhs: CompletedMarker) -> CompletedMarker {
    let call_m = lhs.precede(p);
    let tf_m = p.start();
    p.bump(T![::]);

    check_newline_guard(
        p,
        NewlinePolicy::ForbidUnparenthesized,
        "[XR0002] Unparenthesized newline is forbidden in turbofish '::<...>(...)' call",
    );
    p.bump(T![<]);

    let mut progress = ParserProgress::default();
    let mut first = true;
    while !p.at(T![EOF]) && !p.at(T![>]) && !p.at(T![>=]) {
        progress.assert_progressing(p);
        check_newline_guard(
            p,
            NewlinePolicy::ForbidUnparenthesized,
            "[XR0002] Unparenthesized newline is forbidden inside turbofish '::<...>' type arguments",
        );
        if !first && !p.eat(T![,]) {
            p.error(diagnostics::expected_token(p, T![,]));
            break;
        }
        first = false;
        let before = p.cur_range().start();
        parse_type_expr(p, NewlinePolicy::ForbidUnparenthesized);
        if p.cur_range().start() == before {
            break;
        }
    }

    expect_closing_angle(p, NewlinePolicy::ForbidUnparenthesized);
    tf_m.complete(p, XR_TURBOFISH_TYPE_ARGS);

    check_newline_guard(
        p,
        NewlinePolicy::ForbidUnparenthesized,
        "[XR0002] Unparenthesized newline is forbidden between '::<...>' and '('",
    );

    if p.at(T!['(']) {
        parse_call_arguments(p);
    } else {
        p.error(diagnostics::expected_token(p, T!['(']));
    }

    call_m.complete(p, R_CALL)
}

pub(crate) fn parse_type_expr(p: &mut RParser, policy: NewlinePolicy) {
    let m = p.start();
    check_newline_guard(
        p,
        policy,
        "[XR0002] Unparenthesized newline is forbidden inside inline type expression",
    );

    if p.at(T!['(']) {
        p.with_scope(Scope::Parenthesis, |p| {
            p.bump(T!['(']);
            parse_type_expr(p, NewlinePolicy::Allow);
        });
        p.expect(T![')']);
    } else if p.at(T![null]) {
        p.bump(T![null]);
    } else if p.at(IDENT) {
        let name = p.cur_text().to_string();
        p.bump(IDENT);
        match name.as_str() {
            "DataFrame" if p.at(T![<]) => parse_dataframe_type(p, policy),
            "List" if p.at(T![<]) && p.nth(1) == T!['{'] => parse_dataframe_type(p, policy),
            "S3" if p.at(T![<]) => parse_s3_type(p, policy),
            "Formula" if p.at(T![<]) => parse_formula_type(p, policy),
            _ if p.at(T![<]) => parse_type_arg_list(p, policy),
            _ => {}
        }
    } else {
        p.error(diagnostics::expected_token(p, IDENT));
    }

    parse_nullability_suffix(p);
    m.complete(p, XR_TYPE_EXPR);
}

fn parse_nullability_suffix(p: &mut RParser) {
    if p.at(T![?]) && !p.has_preceding_line_break() {
        p.bump(T![?]);
        return;
    }
    if p.at(T![!])
        && !p.has_preceding_line_break()
        && p.nth(1) == IDENT
        && !p.has_nth_preceding_line_break(1)
        && matches!(p.nth_text(1), Some("na" | "finite"))
    {
        let bang_end = p.cur_range().end();
        if p.source_mut()
            .nth_range(1)
            .is_some_and(|r| r.start() == bang_end)
        {
            p.bump(T![!]);
            p.bump(IDENT);
        }
    }
}

fn parse_type_arg_list(p: &mut RParser, policy: NewlinePolicy) {
    check_newline_guard(
        p,
        policy,
        "[XR0002] Unparenthesized newline is forbidden inside inline type arguments",
    );
    p.bump(T![<]);
    let mut progress = ParserProgress::default();
    let mut first = true;
    while !p.at(T![EOF]) && !p.at(T![>]) && !p.at(T![>=]) {
        progress.assert_progressing(p);
        check_newline_guard(
            p,
            policy,
            "[XR0002] Unparenthesized newline is forbidden inside inline type arguments",
        );
        if !first && !p.eat(T![,]) {
            p.error(diagnostics::expected_token(p, T![,]));
            break;
        }
        first = false;
        let before = p.cur_range().start();
        parse_type_expr(p, policy);
        if p.cur_range().start() == before {
            break;
        }
    }
    expect_closing_angle(p, policy);
}

fn parse_formula_type(p: &mut RParser, policy: NewlinePolicy) {
    p.bump(T![<]);
    parse_type_expr(p, policy);
    p.expect(T![,]);
    parse_type_expr(p, policy);
    p.expect(T![,]);
    p.expect(T![in]);
    parse_type_expr(p, policy);
    expect_closing_angle(p, policy);
}

fn parse_dataframe_type(p: &mut RParser, policy: NewlinePolicy) {
    p.bump(T![<]);
    parse_row_schema_body(p, policy);
    expect_closing_angle(p, policy);
}

fn parse_s3_type(p: &mut RParser, policy: NewlinePolicy) {
    p.bump(T![<]);
    check_newline_guard(
        p,
        policy,
        "[XR0002] Unparenthesized newline is forbidden inside inline S3 type",
    );
    if matches!(
        p.cur(),
        R_DOUBLE_QUOTED_STRING_LITERAL | R_SINGLE_QUOTED_STRING_LITERAL | IDENT
    ) {
        p.bump_any();
    } else {
        p.error(diagnostics::expected_token(
            p,
            R_DOUBLE_QUOTED_STRING_LITERAL,
        ));
    }
    if p.eat(T![,]) {
        check_newline_guard(
            p,
            policy,
            "[XR0002] Unparenthesized newline is forbidden inside inline S3 schema",
        );
        parse_row_schema_body(p, policy);
    }
    expect_closing_angle(p, policy);
}

fn parse_row_schema_body(p: &mut RParser, policy: NewlinePolicy) {
    let schema = p.start();
    p.expect(T!['{']);

    let mut progress = ParserProgress::default();
    let mut first = true;
    while !p.at(T![EOF]) && !p.at(T!['}']) {
        progress.assert_progressing(p);
        check_newline_guard(
            p,
            policy,
            "[XR0002] Unparenthesized newline is forbidden inside inline DataFrame schema",
        );
        if !first && !p.eat(T![,]) {
            p.error(diagnostics::expected_token(p, T![,]));
            break;
        }
        first = false;
        if p.at(T!['}']) {
            break;
        }
        if p.at(IDENT) && p.cur_text().starts_with("..") {
            p.re_lex(RReLexContext::RowTailDots);
        }
        if p.at(T![..]) {
            let tail = p.start();
            p.bump(T![..]);
            if p.at(IDENT) && !p.has_preceding_line_break() {
                p.bump(IDENT);
            }
            tail.complete(p, XR_ROW_TAIL);
            break;
        }
        let before = p.cur_range().start();
        let field = p.start();
        p.expect(IDENT);
        p.expect(T![:]);
        parse_type_expr(p, policy);
        field.complete(p, XR_ROW_FIELD);
        if p.cur_range().start() == before {
            break;
        }
    }

    p.expect(T!['}']);
    schema.complete(p, XR_ROW_SCHEMA);
}

fn expect_closing_angle(p: &mut RParser, policy: NewlinePolicy) {
    check_newline_guard(
        p,
        policy,
        "[XR0002] Unparenthesized newline is forbidden before closing '>'",
    );
    if p.at(T![>=]) {
        p.re_lex(RReLexContext::SplitGreaterEqual);
    }
    p.expect(T![>]);
}

/// Returns `true` when positioned at `@native` (or `@attr`) in statement position.
pub(crate) fn is_native_attr_start(p: &mut RParser) -> bool {
    p.cur() == T![@] && p.nth(1) == IDENT && !p.has_nth_preceding_line_break(1)
}

/// Parses `@native` in statement position into an erasable `XR_TYPE_DECL` node.
pub(crate) fn parse_native_attr(p: &mut RParser) -> CompletedMarker {
    let m = p.start();
    p.bump(T![@]);
    p.bump(IDENT);
    m.complete(p, XR_TYPE_DECL)
}
