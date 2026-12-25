use crate::parser::{parse_body_expr_checked, Atom, Expr, Stmt};
use crate::structural_termination::assess_structural_termination;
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

fn is_known_noreturn_extern(name: &str, env: &ModuleEnv) -> bool {
    KNOWN_NORETURN_FFI.contains(&name)
        && env
            .extern_blocks
            .iter()
            .flat_map(|block| &block.functions)
            .any(|function| function.name == name)
}

pub fn noreturn_ffi_in_closure(atom: &Atom, env: &ModuleEnv) -> Vec<String> {
    let assessment = assess_structural_termination(atom, env);
    let mut names = vec![atom.name.clone()];
    names.extend(assessment.closure);
    names.sort();
    names.dedup();
    names.retain(|name| is_known_noreturn_extern(name, env));
    names
}

fn direct_noreturn_call(expr: &Expr, env: &ModuleEnv) -> Option<String> {
    match expr {
        Expr::Call(name, _) if is_known_noreturn_extern(name, env) => Some(name.clone()),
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

    fn register_extern(env: &mut ModuleEnv, name: &str) {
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
}
