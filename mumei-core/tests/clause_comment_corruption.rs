//! Regression tests: a `//` line comment inside a spec clause eats the rest of
//! the line — including the terminating `;` — and the token-level clause
//! collector used to run past the atom boundary, silently folding following
//! atoms' clause text into the corrupted clause. The collector must now fail
//! closed instead of producing a misattributed, corrupted spec.

use mumei_core::parser::{parse_module_checked, Item};

fn corrupted_source() -> String {
    // `// recipient_count` is a comment in mumei (there is no `//` division
    // operator), so the ensures line loses its terminating semicolon.
    "trusted atom transfer_cents(a: i64) -> i64 {
    requires: true;
    ensures: result == a;
    body: { 0 }
}

trusted atom split_cents(amount_cents: i64, recipient_count: i64) -> i64 {
    requires: recipient_count != 0;
    ensures: result == amount_cents // recipient_count;
    body: { 0 }
}

trusted atom post_payment(balances: i64) -> i64 {
    requires: true;
    ensures: result == transfer_cents(balances);
    body: { 0 }
}
"
    .to_string()
}

fn first_atom_ensures(source: &str) -> String {
    let items = parse_module_checked(source).expect("source should parse");
    items
        .iter()
        .find_map(|item| match item {
            Item::Atom(atom) if atom.name == "split_cents" => Some(atom.ensures.clone()),
            _ => None,
        })
        .expect("split_cents atom present")
}

#[test]
fn comment_eaten_semicolon_is_a_syntax_error() {
    let result = parse_module_checked(&corrupted_source());
    let failures = match result {
        Err(failures) => failures,
        Ok(_) => panic!("corrupted clause must not parse cleanly"),
    };
    let joined = failures.join("\n");
    assert!(
        joined.contains(';') || joined.to_lowercase().contains("semicolon"),
        "error should point at the missing semicolon:\n{joined}"
    );
}

#[test]
fn multiplication_clause_parses_verbatim() {
    let source = corrupted_source().replace("// recipient_count", "* recipient_count");
    let ensures = first_atom_ensures(&source);
    assert!(
        ensures.contains("amount_cents") && ensures.contains("recipient_count"),
        "ensures text should survive verbatim: {ensures}"
    );
    assert!(
        !ensures.contains("post_payment") && !ensures.contains("transfer_cents(balances)"),
        "ensures must not absorb following atoms: {ensures}"
    );
}

#[test]
fn multiline_clause_with_interior_comment_still_parses() {
    let source = "trusted atom mlc(x: i64, y: i64) -> i64 {
    requires: true;
    ensures: result == x + // trailing comment
        y;
    body: { 0 }
}
";
    let items = parse_module_checked(source).expect("multi-line clause should parse");
    let ensures = items
        .iter()
        .find_map(|item| match item {
            Item::Atom(atom) => Some(atom.ensures.clone()),
            _ => None,
        })
        .expect("atom present");
    assert!(
        ensures.contains('x') && ensures.contains('y'),
        "both operands survive the interior comment: {ensures}"
    );
}
