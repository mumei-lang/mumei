use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use z3::{SatResult, Solver};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

static CACHE_KEYS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static RECURSIVE_FUNCTIONS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static QUERY_CACHE_ENABLED: OnceLock<bool> = OnceLock::new();
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static STORES: AtomicU64 = AtomicU64::new(0);
static BYPASSED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub stores: u64,
    pub bypassed: u64,
}

pub(crate) enum Lookup {
    Hit,
    Miss(String),
    Bypassed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenKind {
    Open,
    Close,
    Symbol,
    String,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    text: String,
}

#[derive(Clone, Debug)]
enum SExpr {
    Atom(Token),
    List(Vec<SExpr>),
}

struct CanonicalQuery {
    text: String,
    symbols: HashSet<String>,
    recursive_definitions: HashSet<String>,
}

pub fn enabled() -> bool {
    *QUERY_CACHE_ENABLED.get_or_init(|| {
        std::env::var("MUMEI_QUERY_CACHE")
            .ok()
            .is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "on"
                )
            })
    })
}

pub fn stats() -> QueryCacheStats {
    QueryCacheStats {
        hits: HITS.load(Ordering::Relaxed),
        misses: MISSES.load(Ordering::Relaxed),
        stores: STORES.load(Ordering::Relaxed),
        bypassed: BYPASSED.load(Ordering::Relaxed),
    }
}

pub fn reset_stats() {
    HITS.store(0, Ordering::Relaxed);
    MISSES.store(0, Ordering::Relaxed);
    STORES.store(0, Ordering::Relaxed);
    BYPASSED.store(0, Ordering::Relaxed);
}

pub(crate) fn register_recursive_function_name(name: &str) {
    recursive_functions()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(name.to_string());
}

pub(crate) fn lookup_enabled(solver: &Solver<'_>) -> Lookup {
    let smt2 = solver.to_string();
    let Some(query) = canonicalize_smt2(&smt2) else {
        BYPASSED.fetch_add(1, Ordering::Relaxed);
        return Lookup::Bypassed;
    };
    if has_unprinted_recursive_definition(&query) {
        BYPASSED.fetch_add(1, Ordering::Relaxed);
        return Lookup::Bypassed;
    }

    let key = query_key(&query.text);
    if cache_keys()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(&key)
    {
        HITS.fetch_add(1, Ordering::Relaxed);
        return Lookup::Hit;
    }

    if has_marker(&key) {
        cache_keys()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key);
        HITS.fetch_add(1, Ordering::Relaxed);
        return Lookup::Hit;
    }

    MISSES.fetch_add(1, Ordering::Relaxed);
    Lookup::Miss(key)
}

pub(crate) fn store_unsat(key: &str, result: SatResult) {
    if result != SatResult::Unsat {
        return;
    }

    let inserted = cache_keys()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(key.to_string());
    if !inserted {
        return;
    }

    if let Some(root) = cache_root() {
        let _ = write_marker(&root, key);
    }
    STORES.fetch_add(1, Ordering::Relaxed);
}

fn cache_keys() -> &'static Mutex<HashSet<String>> {
    CACHE_KEYS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn recursive_functions() -> &'static Mutex<HashSet<String>> {
    RECURSIVE_FUNCTIONS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn cache_root() -> Option<PathBuf> {
    if let Some(proof_store) = std::env::var_os("MUMEI_PROOF_STORE") {
        let proof_store = PathBuf::from(proof_store);
        let parent = proof_store.parent().unwrap_or_else(|| Path::new("."));
        return Some(parent.join("query-cache"));
    }

    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".mumei/query-cache"))
}

fn marker_path(root: &Path, key: &str) -> PathBuf {
    root.join(&key[..2]).join(key)
}

fn marker_contents(key: &str) -> String {
    format!("mumei-query-cache/v1\n{key}\n")
}

fn has_marker(key: &str) -> bool {
    let Some(root) = cache_root() else {
        return false;
    };
    let path = marker_path(&root, key);
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return false;
    };
    if !metadata.file_type().is_file() {
        return false;
    }
    fs::read_to_string(path).is_ok_and(|contents| contents == marker_contents(key))
}

fn create_cache_dirs(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

fn write_marker(root: &Path, key: &str) -> std::io::Result<()> {
    let destination = marker_path(root, key);
    let parent = destination.parent().expect("marker path has a parent");
    create_cache_dirs(parent)?;
    if has_marker_at(&destination, key) {
        return Ok(());
    }

    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".{key}.{}.{}.tmp", std::process::id(), sequence));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);

    let result = (|| {
        let mut file = options.open(&temporary)?;
        file.write_all(marker_contents(key).as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, &destination)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn has_marker_at(path: &Path, key: &str) -> bool {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    metadata.file_type().is_file()
        && fs::read_to_string(path).is_ok_and(|contents| contents == marker_contents(key))
}

fn query_key(canonical_smt2: &str) -> String {
    let (major, minor, build, revision) = crate::verification::linked_z3_version();
    let z3_version = format!("{major}.{minor}.{build}.{revision}");
    let mut hasher = Sha256::new();
    hasher.update(b"mumei-query-cache/v1\0");
    hasher.update(crate::resolver::VERIFIER_POLICY_VERSION.to_be_bytes());
    hasher.update(b"\0");
    hasher.update(z3_version.as_bytes());
    hasher.update(b"\0");
    // Timeout and tactic parameters are intentionally excluded: an Unsat result
    // remains valid for the identical formula regardless of the search strategy.
    hasher.update(canonical_smt2.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn canonicalize_smt2(input: &str) -> Option<CanonicalQuery> {
    if input.contains('…') {
        return None;
    }
    let tokens = tokenize(input)?;
    if tokens
        .iter()
        .any(|token| token.kind == TokenKind::Symbol && token.text == "...")
    {
        return None;
    }
    let (declarations, recursive_definitions) = declared_symbols(&tokens)?;
    let mut forms = parse_forms(&tokens)?;
    let symbols = tokens
        .iter()
        .filter_map(token_symbol_name)
        .collect::<HashSet<_>>();
    let mut renames = HashMap::new();
    for (index, declaration) in declarations.into_iter().enumerate() {
        renames.insert(declaration, format!("|q!{index}|"));
    }
    // Avoid capture by an existing binder, sort, or datatype symbol using a
    // canonical target name. Such queries remain sound cache misses.
    if (0..renames.len()).any(|index| symbols.contains(&format!("q!{index}"))) {
        return None;
    }

    for form in &mut forms {
        rewrite_top_level(form, &renames);
    }
    let mut canonical_tokens = Vec::new();
    for form in &forms {
        render_s_expr(form, &mut canonical_tokens);
    }
    let text = canonical_tokens.join(" ");

    Some(CanonicalQuery {
        text,
        symbols,
        recursive_definitions,
    })
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            byte if byte.is_ascii_whitespace() => index += 1,
            b';' => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'(' => {
                tokens.push(Token {
                    kind: TokenKind::Open,
                    text: "(".to_string(),
                });
                index += 1;
            }
            b')' => {
                tokens.push(Token {
                    kind: TokenKind::Close,
                    text: ")".to_string(),
                });
                index += 1;
            }
            b'|' => {
                let start = index;
                index += 1;
                let mut closed = false;
                while index < bytes.len() {
                    match bytes[index] {
                        b'\\' if index + 1 < bytes.len() => index += 2,
                        b'|' => {
                            index += 1;
                            closed = true;
                            break;
                        }
                        _ => index += 1,
                    }
                }
                if !closed {
                    return None;
                }
                tokens.push(Token {
                    kind: TokenKind::Symbol,
                    text: input[start..index].to_string(),
                });
            }
            b'"' => {
                let start = index;
                index += 1;
                let mut closed = false;
                while index < bytes.len() {
                    if bytes[index] == b'"' {
                        if index + 1 < bytes.len() && bytes[index + 1] == b'"' {
                            index += 2;
                        } else {
                            index += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        index += 1;
                    }
                }
                if !closed {
                    return None;
                }
                tokens.push(Token {
                    kind: TokenKind::String,
                    text: input[start..index].to_string(),
                });
            }
            _ => {
                let start = index;
                while index < bytes.len()
                    && !bytes[index].is_ascii_whitespace()
                    && !matches!(bytes[index], b'(' | b')' | b';')
                {
                    index += 1;
                }
                if start == index {
                    return None;
                }
                tokens.push(Token {
                    kind: TokenKind::Symbol,
                    text: input[start..index].to_string(),
                });
            }
        }
    }

    Some(tokens)
}

fn declared_symbols(tokens: &[Token]) -> Option<(Vec<String>, HashSet<String>)> {
    let mut declarations = Vec::new();
    let mut seen = HashSet::new();
    let mut recursive_definitions = HashSet::new();
    let mut index = 0;

    while index < tokens.len() {
        if tokens[index].kind != TokenKind::Open {
            return None;
        }
        let end = matching_close(tokens, index)?;
        let command = tokens.get(index + 1).and_then(token_symbol_name);
        match command.as_deref() {
            Some("declare-fun")
            | Some("declare-const")
            | Some("define-fun")
            | Some("define-fun-rec") => {
                let name_token = tokens.get(index + 2)?;
                let name = token_symbol_name(name_token)?;
                if seen.insert(name.clone()) {
                    declarations.push(name.clone());
                }
                if command.as_deref() == Some("define-fun-rec") {
                    recursive_definitions.insert(name);
                }
            }
            Some("define-funs-rec") => {
                let signatures = index + 2;
                if tokens.get(signatures)?.kind != TokenKind::Open {
                    return None;
                }
                let signatures_end = matching_close(tokens, signatures)?;
                let mut signature = signatures + 1;
                while signature < signatures_end {
                    if tokens[signature].kind != TokenKind::Open {
                        return None;
                    }
                    let name_token = tokens.get(signature + 1)?;
                    let name = token_symbol_name(name_token)?;
                    if seen.insert(name.clone()) {
                        declarations.push(name.clone());
                    }
                    recursive_definitions.insert(name);
                    signature = matching_close(tokens, signature)? + 1;
                }
            }
            _ => {}
        }
        index = end + 1;
    }

    Some((declarations, recursive_definitions))
}

fn matching_close(tokens: &[Token], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(start) {
        match token.kind {
            TokenKind::Open => depth += 1,
            TokenKind::Close => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            TokenKind::Symbol | TokenKind::String => {}
        }
    }
    None
}

fn token_symbol_name(token: &Token) -> Option<String> {
    if token.kind != TokenKind::Symbol {
        return None;
    }
    if let Some(name) = token
        .text
        .strip_prefix('|')
        .and_then(|name| name.strip_suffix('|'))
    {
        return Some(name.to_string());
    }
    Some(token.text.clone())
}

fn parse_forms(tokens: &[Token]) -> Option<Vec<SExpr>> {
    let mut index = 0;
    let mut forms = Vec::new();
    while index < tokens.len() {
        forms.push(parse_s_expr(tokens, &mut index)?);
    }
    Some(forms)
}

fn parse_s_expr(tokens: &[Token], index: &mut usize) -> Option<SExpr> {
    let token = tokens.get(*index)?;
    match token.kind {
        TokenKind::Open => {
            *index += 1;
            let mut items = Vec::new();
            while tokens.get(*index)?.kind != TokenKind::Close {
                items.push(parse_s_expr(tokens, index)?);
            }
            *index += 1;
            Some(SExpr::List(items))
        }
        TokenKind::Symbol | TokenKind::String => {
            *index += 1;
            Some(SExpr::Atom(token.clone()))
        }
        TokenKind::Close => None,
    }
}

fn s_expr_symbol(expr: &SExpr) -> Option<String> {
    match expr {
        SExpr::Atom(token) => token_symbol_name(token),
        SExpr::List(_) => None,
    }
}

fn binder_names(expr: &SExpr) -> HashSet<String> {
    let mut names = HashSet::new();
    let SExpr::List(bindings) = expr else {
        return names;
    };
    for binding in bindings {
        let SExpr::List(parts) = binding else {
            continue;
        };
        if let Some(name) = parts.first().and_then(s_expr_symbol) {
            names.insert(name);
        }
    }
    names
}

fn rewrite_symbol(expr: &mut SExpr, renames: &HashMap<String, String>, bound: &HashSet<String>) {
    let SExpr::Atom(token) = expr else {
        return;
    };
    let Some(name) = token_symbol_name(token) else {
        return;
    };
    if !bound.contains(&name) {
        if let Some(replacement) = renames.get(&name) {
            token.text = replacement.clone();
        }
    }
}

fn rewrite_top_level(form: &mut SExpr, renames: &HashMap<String, String>) {
    let SExpr::List(items) = form else {
        return;
    };
    let command = items.first().and_then(s_expr_symbol);
    match command.as_deref() {
        Some("declare-fun") | Some("declare-const") => {
            if let Some(name) = items.get_mut(1) {
                rewrite_symbol(name, renames, &HashSet::new());
            }
        }
        Some("define-fun") | Some("define-fun-rec") => {
            if let Some(name) = items.get_mut(1) {
                rewrite_symbol(name, renames, &HashSet::new());
            }
            let bound = items.get(2).map(binder_names).unwrap_or_default();
            if let Some(body) = items.get_mut(4) {
                rewrite_expression(body, renames, &bound);
            }
        }
        Some("define-funs-rec") => {
            let mut parameter_names = Vec::new();
            if let Some(SExpr::List(signatures)) = items.get_mut(1) {
                for signature in signatures {
                    let SExpr::List(parts) = signature else {
                        continue;
                    };
                    if let Some(name) = parts.first_mut() {
                        rewrite_symbol(name, renames, &HashSet::new());
                    }
                    parameter_names.push(parts.get(1).map(binder_names).unwrap_or_default());
                }
            }
            if let Some(SExpr::List(bodies)) = items.get_mut(2) {
                for (body, bound) in bodies.iter_mut().zip(parameter_names.iter()) {
                    rewrite_expression(body, renames, bound);
                }
            }
        }
        Some("assert") => {
            let bound = HashSet::new();
            for expression in items.iter_mut().skip(1) {
                rewrite_expression(expression, renames, &bound);
            }
        }
        _ => {}
    }
}

fn rewrite_expression(
    expr: &mut SExpr,
    renames: &HashMap<String, String>,
    bound: &HashSet<String>,
) {
    match expr {
        SExpr::Atom(_) => rewrite_symbol(expr, renames, bound),
        SExpr::List(items) => {
            let command = items.first().and_then(s_expr_symbol);
            match command.as_deref() {
                Some("forall") | Some("exists") | Some("lambda") => {
                    let mut nested = bound.clone();
                    if let Some(binders) = items.get(1) {
                        nested.extend(binder_names(binders));
                    }
                    if let Some(body) = items.get_mut(2) {
                        rewrite_expression(body, renames, &nested);
                    }
                }
                Some("let") => {
                    let mut names = HashSet::new();
                    if let Some(SExpr::List(bindings)) = items.get_mut(1) {
                        for binding in bindings {
                            let SExpr::List(parts) = binding else {
                                continue;
                            };
                            if let Some(name) = parts.first().and_then(s_expr_symbol) {
                                names.insert(name);
                            }
                            if let Some(value) = parts.get_mut(1) {
                                rewrite_expression(value, renames, bound);
                            }
                        }
                    }
                    let mut nested = bound.clone();
                    nested.extend(names);
                    if let Some(body) = items.get_mut(2) {
                        rewrite_expression(body, renames, &nested);
                    }
                }
                Some("!") => {
                    if let Some(term) = items.get_mut(1) {
                        rewrite_expression(term, renames, bound);
                    }
                }
                Some("as") => {
                    if let Some(identifier) = items.get_mut(1) {
                        rewrite_symbol(identifier, renames, bound);
                    }
                }
                Some("_") => {
                    if items.get(1).and_then(s_expr_symbol).as_deref() == Some("as-array") {
                        if let Some(function) = items.get_mut(2) {
                            rewrite_symbol(function, renames, bound);
                        }
                    }
                }
                _ => {
                    for item in items {
                        rewrite_expression(item, renames, bound);
                    }
                }
            }
        }
    }
}

fn render_s_expr(expr: &SExpr, tokens: &mut Vec<String>) {
    match expr {
        SExpr::Atom(token) => tokens.push(token.text.clone()),
        SExpr::List(items) => {
            tokens.push("(".to_string());
            for item in items {
                render_s_expr(item, tokens);
            }
            tokens.push(")".to_string());
        }
    }
}

fn has_unprinted_recursive_definition(query: &CanonicalQuery) -> bool {
    // RecFuncDecl::add_def stores semantics in the Z3 context; a declaration
    // without its recursive body in the printed script is not a complete key.
    recursive_functions()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .any(|name| query.symbols.contains(name) && !query.recursive_definitions.contains(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use z3::ast::{Ast, Int};
    use z3::{Config, Context, DatatypeBuilder, RecFuncDecl, Sort};

    #[test]
    fn alpha_equivalent_queries_have_the_same_key() {
        let left = "(declare-const |left x| Int) (assert (> |left x| 0))";
        let right = "; alpha-renamed\n(declare-const right Int)\n(assert (> right 0))";
        assert_eq!(
            canonicalize_smt2(left).unwrap().text,
            canonicalize_smt2(right).unwrap().text
        );
        assert_eq!(
            query_key(&canonicalize_smt2(left).unwrap().text),
            query_key(&canonicalize_smt2(right).unwrap().text)
        );
    }

    #[test]
    fn different_formulas_have_different_keys() {
        let left = canonicalize_smt2("(declare-const x Int) (assert (> x 0))").unwrap();
        let right = canonicalize_smt2("(declare-const y Int) (assert (>= y 0))").unwrap();
        assert_ne!(query_key(&left.text), query_key(&right.text));
    }

    #[test]
    fn all_function_declaration_forms_are_alpha_renamed() {
        let left = "(declare-fun f (Int) Int) (declare-const c Int) (define-fun d ((x Int)) Int (+ x 1)) (define-fun-rec r ((x Int)) Int (ite (= x 0) 0 (r (- x 1)))) (define-funs-rec ((g ((x Int)) Int) (h ((x Int)) Int)) ((h x) (g x))) (assert (= (f c) (+ (d (r 1)) (g 2))))";
        let right = "(declare-fun a (Int) Int) (declare-const b Int) (define-fun e ((x Int)) Int (+ x 1)) (define-fun-rec s ((x Int)) Int (ite (= x 0) 0 (s (- x 1)))) (define-funs-rec ((t ((x Int)) Int) (u ((x Int)) Int)) ((u x) (t x))) (assert (= (a b) (+ (e (s 1)) (t 2))))";
        assert_eq!(
            canonicalize_smt2(left).unwrap().text,
            canonicalize_smt2(right).unwrap().text
        );
    }

    #[test]
    fn quantifier_let_and_function_binders_are_not_renamed() {
        let input = "(declare-const x Int) (define-fun f ((x Int)) Int (+ x 1)) (assert (and (= x 0) (forall ((x Int)) (let ((x 1)) (= x 1)))))";
        let canonical = canonicalize_smt2(input).unwrap().text;
        assert!(canonical.contains("( define-fun |q!1| ( ( x Int ) ) Int ( + x 1 ) )"));
        assert!(canonical.contains("( = |q!0| 0 )"));
        assert!(canonical.contains("( forall ( ( x Int ) ) ( let ( ( x 1 ) ) ( = x 1 ) ) )"));
    }

    #[test]
    fn canonical_name_collisions_bypass_instead_of_capturing_binders() {
        let input = "(declare-const x Int) (assert (forall ((|q!0| Int)) (= x |q!0|)))";
        assert!(canonicalize_smt2(input).is_none());
    }

    #[test]
    fn sort_names_are_not_alpha_renamed_with_function_symbols() {
        let input = "(declare-sort S 0) (declare-fun g (S) S) (declare-const value S) (assert (= (g value) value))";
        let canonical = canonicalize_smt2(input).unwrap().text;
        assert!(canonical.contains("( declare-sort S 0 )"));
        assert!(canonical.contains("( declare-fun |q!0| ( S ) S )"));
        assert!(canonical.contains("( declare-const |q!1| S )"));
    }

    #[test]
    fn tokenizer_preserves_quoted_symbols_and_string_literals_and_skips_comments() {
        let input = r#"; fake (declare-const comment_symbol Int)
(declare-const |x y| Int)
(assert (= |x y| "|x y| ; (not a comment)"))
"#;
        let canonical = canonicalize_smt2(input).unwrap().text;
        assert!(canonical.contains("|q!0|"));
        assert!(canonical.contains(r#""|x y| ; (not a comment)""#));
        assert!(!canonical.contains("comment_symbol"));
    }

    #[test]
    fn builtins_and_sorts_are_not_renamed() {
        let canonical = canonicalize_smt2("(declare-fun f (Int) Int) (assert (= (+ (f 1) 2) 3))")
            .unwrap()
            .text;
        assert!(canonical.contains("Int"));
        assert!(canonical.contains("( + ( |q!0| 1 ) 2 )"));
        assert!(canonical.contains("assert"));
    }

    #[test]
    fn registered_recursive_function_without_printed_definition_bypasses_cache() {
        let name = "query_cache_unprinted_rec_fn_test";
        register_recursive_function_name(name);
        let smt2 = format!("(declare-fun {name} (Int) Int) (assert (= ({name} 0) 0))");
        let query = canonicalize_smt2(&smt2).unwrap();
        assert!(has_unprinted_recursive_definition(&query));
    }

    #[test]
    fn solver_text_includes_recursive_function_definition() {
        let config = Config::new();
        let context = Context::new(&config);
        let solver = Solver::new(&context);
        let int_sort = Sort::int(&context);
        let name = "query_cache_rec_fn_test";
        let function = RecFuncDecl::new(&context, name, &[&int_sort], &int_sort);
        let x = Int::new_const(&context, "query_cache_rec_x");
        let application = function.apply(&[&x]).as_int().unwrap();
        function.add_def(&[&x], &x);
        solver.assert(&application._eq(&x));

        let smt2 = solver.to_string();
        assert!(
            smt2.contains("define-fun-rec") || smt2.contains("define-funs-rec"),
            "Solver::to_string() omitted the RecFuncDecl definition body: {smt2}"
        );
        register_recursive_function_name(name);
        let query = canonicalize_smt2(&smt2).unwrap();
        assert!(query.recursive_definitions.contains(name));
        assert!(!has_unprinted_recursive_definition(&query));
    }

    #[test]
    fn solver_text_includes_datatype_declarations() {
        let config = Config::new();
        let context = Context::new(&config);
        let datatype = DatatypeBuilder::new(&context, "query_cache_color")
            .variant("Red", vec![])
            .variant("Blue", vec![])
            .finish();
        let solver = Solver::new(&context);
        let red = datatype.variants[0].constructor.apply(&[]);
        solver.assert(&red._eq(&red));

        let smt2 = solver.to_string();
        assert!(
            smt2.contains("declare-datatypes") || smt2.contains("declare-datatype"),
            "Solver::to_string() omitted the datatype declaration: {smt2}"
        );
        assert!(
            smt2.contains("Red") && smt2.contains("Blue"),
            "Solver::to_string() omitted datatype constructors: {smt2}"
        );
    }

    #[test]
    fn solver_printer_preserves_deep_and_wide_queries() {
        let deep_key = |leaf: &str| {
            let config = Config::new();
            let context = Context::new(&config);
            let solver = Solver::new(&context);
            let mut term = leaf.to_string();
            for _ in 0..200 {
                term = format!("(ite (= deep_guard 0) 1 {term})");
            }
            solver.from_string(format!(
                "(declare-const deep_guard Int) (assert (= {term} 0))"
            ));
            let printed = solver.to_string();
            let tokens = tokenize(&printed).expect("tokenize deep solver output");
            assert!(!printed.contains('…'));
            assert!(!tokens
                .iter()
                .any(|token| { token.kind == TokenKind::Symbol && token.text == "..." }));
            let ite_count = tokens.iter().filter(|token| token.text == "ite").count();
            assert!(
                ite_count >= 200,
                "expected at least 200 nested ites, got {ite_count}: {printed}"
            );
            query_key(&canonicalize_smt2(&printed).unwrap().text)
        };
        assert_ne!(deep_key("0"), deep_key("1"));

        let declarations = (0..5000)
            .map(|index| format!("(declare-const wide_{index} Int)"))
            .collect::<Vec<_>>()
            .join(" ");
        let common = (0..4999)
            .map(|index| format!("(= wide_{index} 0)"))
            .collect::<Vec<_>>()
            .join(" ");
        let wide_key = |last: &str| {
            let config = Config::new();
            let context = Context::new(&config);
            let solver = Solver::new(&context);
            let source = format!("{declarations} (assert (and {common} {last}))");
            solver.from_string(source);
            let printed = solver.to_string();
            let tokens = tokenize(&printed).expect("tokenize wide solver output");
            assert!(!printed.contains('…'));
            assert!(!tokens
                .iter()
                .any(|token| { token.kind == TokenKind::Symbol && token.text == "..." }));
            assert!(
                tokens.iter().filter(|token| token.text == "=").count() >= 5000,
                "wide expression was elided: {} bytes",
                printed.len()
            );
            query_key(&canonicalize_smt2(&printed).unwrap().text)
        };
        assert_ne!(wide_key("(= wide_4999 0)"), wide_key("(= wide_4999 1)"));
    }

    #[test]
    fn truncated_printer_markers_bypass_canonicalization() {
        assert!(canonicalize_smt2("(assert (= x ...))").is_none());
        assert!(canonicalize_smt2("(assert (= x 0)) …").is_none());
        assert!(canonicalize_smt2("(assert (= |...| \"...\"))").is_some());
        assert!(canonicalize_smt2("(assert (= x 0)) ; ...").is_some());
        assert!(canonicalize_smt2("(assert (= x \"…\"))").is_none());
    }

    #[test]
    fn non_unsat_results_are_not_stored() {
        let key = "query-cache-unit-test-non-unsat-result";
        store_unsat(key, SatResult::Sat);
        store_unsat(key, SatResult::Unknown);
        assert!(!cache_keys()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(key));
    }
}
