use crate::parser::{parse_body_expr_checked, Atom, Expr, Stmt};
use crate::structural_termination::assess_structural_termination;
use crate::trust_boundary::is_alias_of_extern;
use crate::verification::ModuleEnv;

pub const KNOWN_NORETURN_FFI: &[&str] = &[
    "abort",
    "exit",
    "_exit",
    "_Exit",
    "quick_exit",
    "__assert_fail",
    "pthread_exit",
    "longjmp",
    "siglongjmp",
];

fn is_known_noreturn_extern(name: &str, env: &ModuleEnv) -> Option<String> {
    let qualified_name = name.replace('.', "::");
    let alias_atom = env
        .atoms
        .get(name)
        .or_else(|| env.atoms.get(&qualified_name));

    env.extern_blocks
        .iter()
        .flat_map(|block| &block.functions)
        .find(|function| {
            (function.name == name
                || function.name == qualified_name
                || alias_atom.is_some_and(|atom| is_alias_of_extern(atom, function)))
                && KNOWN_NORETURN_FFI.contains(&function.name.as_str())
        })
        .map(|function| function.name.clone())
}

pub fn noreturn_ffi_in_closure(atom: &Atom, env: &ModuleEnv) -> Vec<String> {
    let assessment = assess_structural_termination(atom, env);
    let mut names = std::iter::once(atom.name.as_str())
        .chain(assessment.closure.iter().map(String::as_str))
        .filter_map(|name| is_known_noreturn_extern(name, env))
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}

fn direct_noreturn_call(expr: &Expr, env: &ModuleEnv) -> Option<String> {
    match expr {
        Expr::Call(name, _) => is_known_noreturn_extern(name, env),
        _ => None,
    }
}

fn top_level_noreturn_call(stmt: &Stmt, env: &ModuleEnv) -> Option<String> {
    match stmt {
        Stmt::Let { value, .. } => direct_noreturn_call(value, env),
        Stmt::Expr(expr, _) => direct_noreturn_call(expr, env),
        _ => None,
    }
}

pub fn unconditional_noreturn_ffi_call(atom: &Atom, env: &ModuleEnv) -> Option<String> {
    let body = parse_body_expr_checked(&atom.body_expr).ok()?;
    match &body {
        Stmt::Block(statements, _) => statements
            .iter()
            .find_map(|stmt| top_level_noreturn_call(stmt, env)),
        stmt => top_level_noreturn_call(stmt, env),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_atom, ExternBlock, ExternFn, Span};
    use crate::verification::ModuleEnv;

    fn register_extern(env: &mut ModuleEnv, name: &str) -> ExternFn {
        let function = ExternFn {
            name: name.to_string(),
            param_names: Vec::new(),
            param_types: Vec::new(),
            return_type: "void".to_string(),
            requires: None,
            ensures: None,
            span: Span::default(),
        };
        let block = ExternBlock {
            language: "C".to_string(),
            functions: vec![function.clone()],
            span: Span::default(),
        };
        env.register_extern_block(&block);
        env.register_atom(&crate::trust_boundary::extern_fn_as_trusted_atom(&function));
        function
    }

    fn register_extern_alias(env: &mut ModuleEnv, function: &ExternFn, alias: &str) {
        let mut atom = crate::trust_boundary::extern_fn_as_trusted_atom(function);
        atom.name = format!("{alias}::{}", function.name);
        env.register_atom(&atom);
    }

    #[test]
    fn known_noreturn_extern_is_found_through_a_transitive_helper() {
        let helper = parse_atom(
            "atom helper(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { abort(); x };\n",
        );
        let root = parse_atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: helper(x);\n",
        );
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");
        env.register_atom(&helper);
        env.register_atom(&root);

        assert_eq!(
            noreturn_ffi_in_closure(&root, &env),
            vec!["abort".to_string()]
        );
    }

    #[test]
    fn direct_top_level_calls_and_let_initializers_are_unconditional() {
        let env = {
            let mut env = ModuleEnv::new();
            register_extern(&mut env, "abort");
            env
        };
        for source in [
            "atom direct() -> i64\nrequires: true;\nensures: true;\nbody: abort();\n",
            "atom statement() -> i64\nrequires: true;\nensures: true;\nbody: { abort(); 1 };\n",
            "atom initializer() -> i64\nrequires: true;\nensures: true;\nbody: { let result = abort(); 1 };\n",
        ] {
            let atom = parse_atom(source);
            assert_eq!(
                unconditional_noreturn_ffi_call(&atom, &env).as_deref(),
                Some("abort")
            );
        }
    }

    #[test]
    fn conditional_noreturn_call_is_not_unconditional() {
        let atom = parse_atom(
            "atom conditional(x: i64) -> i64\nrequires: true;\nensures: true;\nbody: { if x > 0 { abort(); x } else { x } };\n",
        );
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");

        assert_eq!(unconditional_noreturn_ffi_call(&atom, &env), None);
    }

    #[test]
    fn qualified_extern_call_forms_resolve_to_the_declared_name_in_checks_and_closure() {
        let mut env = ModuleEnv::new();
        let abort = register_extern(&mut env, "abort");
        register_extern_alias(&mut env, &abort, "ffi");

        for call in ["ffi::abort()", "ffi.abort()"] {
            let direct = parse_atom(&format!(
                "atom direct() -> i64\nrequires: true;\nensures: true;\nbody: {{ {call}; 1 }};\n"
            ));
            assert_eq!(
                unconditional_noreturn_ffi_call(&direct, &env).as_deref(),
                Some("abort")
            );

            let helper = parse_atom(&format!(
                "atom helper(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: {{ {call}; x }};\n"
            ));
            let root = parse_atom(
                "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: helper(x);\n",
            );
            env.register_atom(&helper);
            env.register_atom(&root);
            assert_eq!(
                noreturn_ffi_in_closure(&root, &env),
                vec!["abort".to_string()]
            );
        }
    }
}
