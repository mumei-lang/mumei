// src/ast.rs
// Generics 基盤: 型参照（型引数付き）の共通表現

/// capability 型の静的情報（`type FileCap = capability SafeFileRead(path: Str) where C;`）。
/// 新しいエフェクトは定義せず、既存 `EffectDef` に別名と constraint を与える view。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CapabilityType {
    /// 権限の裏側にある既存エフェクト名（例: "SafeFileRead"）
    pub effect: String,
    /// capability 宣言の `where` 制約（例: `starts_with(path, "/tmp/")`）
    pub constraint: Option<String>,
}

/// 型参照: `i64`, `Stack<i64>`, `Map<String, List<i64>>` などを表現する。
/// パーサー・検証器・コード生成の全レイヤーで共通に使用する。
#[derive(Debug, Clone, PartialEq)]
pub struct TypeRef {
    /// 型名（例: "i64", "Stack", "T"）
    pub name: String,
    /// 型引数リスト（例: Stack<i64> → [TypeRef("i64")]）。
    /// 非ジェネリック型の場合は空。
    pub type_args: Vec<TypeRef>,
    /// エフェクトセット（関数型・capability 型に付与されるエフェクト情報）
    /// 例: atom_ref(i64) -> i64 with [FileWrite] → Some(vec!["FileWrite"])
    /// 例: atom_ref(i64) -> i64 with E → Some(vec!["E"])
    /// 例: cap: FileCap → Some(vec!["SafeFileRead"])
    /// 非関数型や with なしの場合は None
    pub effect_set: Option<Vec<String>>,
    /// capability 型の場合の静的情報。それ以外は None（既存の意味は不変）。
    pub capability: Option<CapabilityType>,
}

impl TypeRef {
    /// 型引数なしの単純な型参照を作成する
    pub fn simple(name: &str) -> Self {
        TypeRef {
            name: name.to_string(),
            type_args: vec![],
            effect_set: None,
            capability: None,
        }
    }

    /// 型引数付きの型参照を作成する
    pub fn generic(name: &str, args: Vec<TypeRef>) -> Self {
        TypeRef {
            name: name.to_string(),
            type_args: args,
            effect_set: None,
            capability: None,
        }
    }

    /// 表示用の正規化名を返す（例: "Stack<i64>", "atom_ref(i64) -> i64"）
    pub fn display_name(&self) -> String {
        let base = if self.name == "[]" && self.type_args.len() == 1 {
            format!("[{}]", self.type_args[0].display_name())
        } else if self.is_fn_type() {
            // 関数型: atom_ref(param_types...) -> return_type
            let param_types: Vec<String> = self.type_args[..self.type_args.len() - 1]
                .iter()
                .map(|a| a.display_name())
                .collect();
            let return_type = self.type_args.last().unwrap().display_name();
            format!("atom_ref({}) -> {}", param_types.join(", "), return_type)
        } else if self.name == "tuple" {
            let args: Vec<String> = self.type_args.iter().map(|a| a.display_name()).collect();
            format!("({})", args.join(", "))
        } else if self.type_args.is_empty() {
            self.name.clone()
        } else {
            let args: Vec<String> = self.type_args.iter().map(|a| a.display_name()).collect();
            format!("{}<{}>", self.name, args.join(", "))
        };
        if let Some(ref effects) = self.effect_set {
            if effects.len() == 1 {
                format!("{} with {}", base, effects[0])
            } else {
                format!("{} with [{}]", base, effects.join(", "))
            }
        } else {
            base
        }
    }

    /// 配列型 `[` T `]` を作成する。
    pub fn array(element_type: TypeRef) -> Self {
        TypeRef {
            name: "[]".to_string(),
            type_args: vec![element_type],
            effect_set: None,
            capability: None,
        }
    }

    /// 配列型なら要素型を返す。
    pub fn array_element_type(&self) -> Option<&TypeRef> {
        if self.name == "[]" && self.type_args.len() == 1 {
            self.type_args.first()
        } else {
            None
        }
    }

    /// Tuple components, when this type is a tuple such as `(i64, bool)`.
    pub fn tuple_element_types(&self) -> Option<&[TypeRef]> {
        if self.name == "tuple" && !self.type_args.is_empty() {
            Some(&self.type_args)
        } else {
            None
        }
    }

    /// 型パラメータ（型変数）かどうかを判定する。
    /// 大文字1文字（T, U, V, E）、または大文字1文字＋数字（E1, E2, T1）を型パラメータとして扱う。
    ///
    /// NOTE: この判定は collect_from_type_ref で「型引数がすべて具体型か」を判定する際に使われる。
    /// FileWrite, Network 等の具体的な型名（大文字始まりの複数文字）は型パラメータと
    /// 見なさないよう、パターンを限定している。将来、式パーサーが generic call を解析できる
    /// ようになった場合は、パーサーが type_params リストを保持してそれと照合する方式に
    /// 移行すべきである。
    pub fn is_type_param(&self) -> bool {
        if !self.type_args.is_empty() {
            return false;
        }
        let name = &self.name;
        let mut chars = name.chars();
        match chars.next() {
            Some(first) if first.is_uppercase() => {
                // 大文字1文字のみ (T, U, V, E)
                // または大文字1文字 + 数字のみ (E1, E2, T1)
                let rest: String = chars.collect();
                rest.is_empty() || rest.chars().all(|c| c.is_ascii_digit())
            }
            _ => false,
        }
    }

    /// 関数型を作成する: atom_ref(param_types...) -> return_type
    /// TypeRef の構造を再利用し、name="atom_ref" で関数型を表現する。
    /// type_args の最後の要素が戻り値型、それ以外がパラメータ型。
    pub fn fn_type(param_types: Vec<TypeRef>, return_type: TypeRef) -> Self {
        let mut type_args = param_types;
        type_args.push(return_type);
        TypeRef {
            name: "atom_ref".to_string(),
            type_args,
            effect_set: None,
            capability: None,
        }
    }

    /// 関数型かどうかを判定する
    pub fn is_fn_type(&self) -> bool {
        self.name == "atom_ref" && !self.type_args.is_empty()
    }

    /// capability 型かどうかを判定する
    pub fn is_capability_type(&self) -> bool {
        self.capability.is_some()
    }

    /// `effect_set` がエフェクト要求として意味を持つパラメータ型か。
    /// 関数型（`atom_ref(..) with E`）と capability 型（`cap: FileCap`）が該当し、
    /// effect containment / propagation の 3 箇所のゲートで共通に使う。
    pub fn carries_effects(&self) -> bool {
        self.is_fn_type() || self.is_capability_type()
    }

    /// 関数型のパラメータ型を返す（最後の要素＝戻り値型を除く）
    #[allow(dead_code)]
    pub fn fn_param_types(&self) -> Option<Vec<&TypeRef>> {
        if self.is_fn_type() && self.type_args.len() >= 2 {
            Some(self.type_args[..self.type_args.len() - 1].iter().collect())
        } else {
            None
        }
    }

    /// 関数型の戻り値型を返す（type_args の最後の要素）
    #[allow(dead_code)]
    pub fn fn_return_type(&self) -> Option<&TypeRef> {
        if self.is_fn_type() {
            self.type_args.last()
        } else {
            None
        }
    }

    /// 型変数の置換: type_map に従って型パラメータを具体型に置き換える
    pub fn substitute(&self, type_map: &std::collections::HashMap<String, TypeRef>) -> TypeRef {
        if let Some(replacement) = type_map.get(&self.name) {
            // 型パラメータが具体型にマッピングされている場合、置換する
            // 置換先にもさらに型引数がある場合は再帰的に処理
            let mut result = replacement.clone();
            if !self.type_args.is_empty() {
                // 例: T<U> のような場合（通常は発生しないが安全のため）
                result.type_args = self
                    .type_args
                    .iter()
                    .map(|a| a.substitute(type_map))
                    .collect();
            }
            // エフェクトセットの置換
            // self にエフェクトセットがある場合はそれを置換して使用し、
            // ない場合は replacement のエフェクトセットをそのまま保持する。
            // これにより、bare 型パラメータ（例: F）が関数型（例: atom_ref(i64) -> i64 with FileWrite）
            // に置換されたときに replacement の effect_set が失われないようにする。
            if let Some(ref effects) = self.effect_set {
                result.effect_set = Some(
                    effects
                        .iter()
                        .map(|eff| {
                            if let Some(concrete) = type_map.get(eff) {
                                concrete.name.clone()
                            } else {
                                eff.clone()
                            }
                        })
                        .collect(),
                );
            }
            // else: replacement の effect_set をそのまま保持
            result
        } else {
            // 型パラメータでない場合、型引数のみ再帰的に置換
            let mut result = TypeRef {
                name: self.name.clone(),
                type_args: self
                    .type_args
                    .iter()
                    .map(|a| a.substitute(type_map))
                    .collect(),
                effect_set: None,
                capability: self.capability.clone(),
            };
            // エフェクトセットの置換
            result.effect_set = self.effect_set.as_ref().map(|effects| {
                effects
                    .iter()
                    .map(|eff| {
                        if let Some(concrete) = type_map.get(eff) {
                            concrete.name.clone()
                        } else {
                            eff.clone()
                        }
                    })
                    .collect()
            });
            result
        }
    }
}

impl std::fmt::Display for TypeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

// =============================================================================
// 単相化 (Monomorphization) エンジン
// =============================================================================
//
// ジェネリック定義（`struct Stack<T>`, `atom push<T>`, `enum Option<T>` 等）を
// 使用箇所から収集した具体的な型引数で展開し、型パラメータのない具体的な定義を生成する。
//
// Rust と同様の「単相化」方式を採用:
// - コンパイル時に Stack<i64>, Stack<f64> など使用されている型ごとにコードを複製
// - 実行時の型消去やオーバーヘッドがない

use crate::parser::{
    parse_atom_body_checked, parse_expression, parse_type_ref, Atom, Effect, EnumDef, EnumVariant,
    Expr, Item, Param, Stmt, StructDef, StructField,
};
use std::collections::{HashMap, HashSet};

/// 単相化コンテキスト: ジェネリック定義と使用インスタンスを管理する
/// Whether `type_ref` mentions any of the enclosing declaration's type
/// parameters — `Box<Pair<T>>` inside `Outer<T>` is not concrete even
/// though `Pair<T>` itself is not a parameter. Names absent from
/// `type_params` are concrete: a plain `struct I` may be used as a type
/// argument (`Box<I>`) even though `I` looks like a parameter name.
fn mentions_type_params(type_ref: &TypeRef, type_params: &[String]) -> bool {
    type_params.iter().any(|p| p == &type_ref.name)
        || type_ref
            .type_args
            .iter()
            .any(|a| mentions_type_params(a, type_params))
}

#[derive(Debug, Default)]
pub struct Monomorphizer {
    /// ジェネリック Struct 定義: 名前 → 定義
    generic_structs: HashMap<String, StructDef>,
    /// ジェネリック Enum 定義: 名前 → 定義
    generic_enums: HashMap<String, EnumDef>,
    /// ジェネリック Atom 定義: 名前 → 定義
    generic_atoms: HashMap<String, Atom>,
    /// 使用されている具体的な型インスタンス（例: "Stack<i64>"）
    instances: HashSet<String>,
    /// atom body の構文エラー（`collect` で検出）。呼び出し元はこれが
    /// 空でない場合に fail-closed で拒否する。
    pub body_parse_failures: Vec<String>,
}

impl Monomorphizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Phase 1: Items からジェネリック定義を登録し、使用箇所を収集する
    pub fn collect(&mut self, items: &[Item]) {
        // ジェネリック定義を登録
        for item in items {
            match item {
                Item::StructDef(sdef) if !sdef.type_params.is_empty() => {
                    self.generic_structs.insert(sdef.name.clone(), sdef.clone());
                }
                Item::EnumDef(edef) if !edef.type_params.is_empty() => {
                    self.generic_enums.insert(edef.name.clone(), edef.clone());
                }
                Item::Atom(atom) if !atom.type_params.is_empty() => {
                    self.generic_atoms.insert(atom.name.clone(), atom.clone());
                }
                _ => {}
            }
        }

        // 使用箇所を収集
        for item in items {
            match item {
                Item::Atom(atom) => {
                    // パラメータの型から収集
                    for param in &atom.params {
                        if let Some(type_ref) = &param.type_ref {
                            self.collect_from_type_ref(type_ref, &atom.type_params);
                        }
                    }
                    // 戻り値型からも収集 — `-> Wrap<i64>` は body が構築式を
                    // 持たなくても `Wrap<i64>` インスタンスを要求する。
                    if let Some(return_type) = &atom.return_type {
                        self.collect_from_type_ref(&parse_type_ref(return_type), &atom.type_params);
                    }
                    // body 内の文から収集。構文エラーは回復せず呼び出し元に
                    // 伝える（panics させない fail-closed 経路）。
                    match parse_atom_body_checked(atom) {
                        Ok(body_stmt) => self.collect_from_stmt(&body_stmt, &atom.type_params),
                        Err(failures) => {
                            for failure in failures {
                                self.body_parse_failures
                                    .push(format!("atom '{}': {failure}", atom.name));
                            }
                        }
                    }
                    // requires/ensures/invariant/forall 節も `f<T>(...)`
                    // 呼び出しを含み得る — 節評価時に単相化インスタンスが
                    // 解決するよう、同じくインスタンス収集の対象にする。
                    for clause in [&atom.requires, &atom.ensures]
                        .into_iter()
                        .chain(atom.invariant.iter())
                    {
                        if clause.trim() != "true" {
                            self.collect_from_expr(&parse_expression(clause), &atom.type_params);
                        }
                    }
                    for quantifier in &atom.forall_constraints {
                        for part in [&quantifier.start, &quantifier.end, &quantifier.condition] {
                            self.collect_from_expr(&parse_expression(part), &atom.type_params);
                        }
                    }
                }
                Item::StructDef(sdef) => {
                    for field in &sdef.fields {
                        self.collect_from_type_ref(&field.type_ref, &sdef.type_params);
                    }
                }
                Item::EnumDef(edef) => {
                    for variant in &edef.variants {
                        for ft in &variant.field_types {
                            self.collect_from_type_ref(ft, &edef.type_params);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// TypeRef から具体的なジェネリック型インスタンスを収集する。
    /// `type_params` は外側の宣言が持つ型パラメータ — `Outer<T>` の
    /// `inner: Box<Pair<T>>` では `T` が未解決なので `Box<Pair<T>>` は
    /// インスタンスにしない（生成すれば型検査で拒否される宣言になる）。
    /// 逆に `params` に無い名前は具体型なので、一文字名の構造体 `I` を
    /// 使う `Box<I>` は正しく単相化される。
    fn collect_from_type_ref(&mut self, type_ref: &TypeRef, type_params: &[String]) {
        if !type_ref.type_args.is_empty() {
            // 型引数のどこにも未解決の型パラメータを含まない場合のみ
            // インスタンスとして登録する。
            let all_concrete = type_ref
                .type_args
                .iter()
                .all(|a| !mentions_type_params(a, type_params));
            if all_concrete
                && (self.generic_structs.contains_key(&type_ref.name)
                    || self.generic_enums.contains_key(&type_ref.name)
                    || self.generic_atoms.contains_key(&type_ref.name))
            {
                self.instances.insert(type_ref.display_name());
            }
            // 再帰的に型引数も収集
            for arg in &type_ref.type_args {
                self.collect_from_type_ref(arg, type_params);
            }
        }
    }

    /// 式から StructInit の type_name を走査してジェネリック使用箇所を収集する
    fn collect_from_expr(&mut self, expr: &Expr, type_params: &[String]) {
        match expr {
            Expr::Paren(inner) => self.collect_from_expr(inner, type_params),
            Expr::StructInit { type_name, fields } => {
                let tref = parse_type_ref(type_name);
                self.collect_from_type_ref(&tref, type_params);
                for (_, field_expr) in fields {
                    self.collect_from_expr(field_expr, type_params);
                }
            }
            Expr::Call(name, args) => {
                let tref = parse_type_ref(name);
                self.collect_from_type_ref(&tref, type_params);
                for arg in args {
                    self.collect_from_expr(arg, type_params);
                }
            }
            Expr::ArrayLit(elements) => {
                for element in elements {
                    self.collect_from_expr(element, type_params);
                }
            }
            Expr::BinaryOp(l, _, r) => {
                self.collect_from_expr(l, type_params);
                self.collect_from_expr(r, type_params);
            }
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } => {
                self.collect_from_expr(cond, type_params);
                self.collect_from_stmt(then_branch, type_params);
                self.collect_from_stmt(else_branch, type_params);
            }
            Expr::Block(stmt) => self.collect_from_stmt(stmt, type_params),
            Expr::Match { target, arms } => {
                self.collect_from_expr(target, type_params);
                for arm in arms {
                    self.collect_from_stmt(&arm.body, type_params);
                    if let Some(guard) = &arm.guard {
                        self.collect_from_expr(guard, type_params);
                    }
                }
            }
            Expr::FieldAccess(expr, _) => {
                self.collect_from_expr(expr, type_params);
            }
            Expr::ArrayAccess(_, idx) => {
                self.collect_from_expr(idx, type_params);
            }
            Expr::Async { body } => {
                self.collect_from_stmt(body, type_params);
            }
            Expr::Await { expr } => {
                self.collect_from_expr(expr, type_params);
            }
            Expr::Number(_) | Expr::Float(_) | Expr::Variable(_) | Expr::StringLit(_) => {}
            Expr::AtomRef { name } => {
                // atom_ref(name) は呼び出し先の atom を参照するため、名前を収集
                let tref = parse_type_ref(name);
                self.collect_from_type_ref(&tref, type_params);
            }
            Expr::CallRef { callee, args } => {
                self.collect_from_expr(callee, type_params);
                for arg in args {
                    self.collect_from_expr(arg, type_params);
                }
            }
            Expr::Perform { args, .. } => {
                for arg in args {
                    self.collect_from_expr(arg, type_params);
                }
            }
            Expr::Lambda { params, body, .. } => {
                for param in params {
                    if let Some(ref type_ref) = param.type_ref {
                        self.collect_from_type_ref(type_ref, type_params);
                    }
                }
                self.collect_from_stmt(body, type_params);
            }
            // Plan 8: Channel expressions — traverse inner expressions for generic collection
            Expr::ChanSend { channel, value } => {
                self.collect_from_expr(channel, type_params);
                self.collect_from_expr(value, type_params);
            }
            Expr::ChanRecv { channel } => {
                self.collect_from_expr(channel, type_params);
            }
        }
    }

    /// 文から StructInit の type_name を走査してジェネリック使用箇所を収集する
    fn collect_from_stmt(&mut self, stmt: &Stmt, type_params: &[String]) {
        match stmt {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                self.collect_from_expr(value, type_params);
            }
            Stmt::ArrayStore { index, value, .. } => {
                self.collect_from_expr(index, type_params);
                self.collect_from_expr(value, type_params);
            }
            Stmt::Block(stmts, _) => {
                for s in stmts {
                    self.collect_from_stmt(s, type_params);
                }
            }
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                self.collect_from_expr(cond, type_params);
                self.collect_from_expr(invariant, type_params);
                if let Some(dec) = decreases {
                    self.collect_from_expr(dec, type_params);
                }
                self.collect_from_stmt(body, type_params);
            }
            Stmt::Acquire { body, .. } => {
                self.collect_from_stmt(body, type_params);
            }
            Stmt::Task { body, .. } => {
                self.collect_from_stmt(body, type_params);
            }
            Stmt::TaskGroup { children, .. } => {
                for child in children {
                    self.collect_from_stmt(child, type_params);
                }
            }
            // Plan 8: Cancel statement — no generic types to collect
            Stmt::Cancel { .. } => {}
            Stmt::Expr(expr, _) => {
                self.collect_from_expr(expr, type_params);
            }
        }
    }

    /// Phase 2: 収集したインスタンスを単相化し、具体的な Item のリストを返す。
    /// ジェネリック定義自体は除外され、具体化された定義のみが返される。
    /// `module_env` が提供された場合、単相化時にトレイト境界を検証する。
    pub fn monomorphize(
        &self,
        items: &[Item],
        module_env: Option<&crate::verification::ModuleEnv>,
    ) -> Vec<Item> {
        let mut result: Vec<Item> = Vec::new();

        // 非ジェネリックな Item はそのまま通す
        for item in items {
            match item {
                Item::StructDef(sdef) if !sdef.type_params.is_empty() => {
                    // ジェネリック定義はスキップ（後で展開する）
                }
                Item::EnumDef(edef) if !edef.type_params.is_empty() => {
                    // ジェネリック定義はスキップ
                }
                Item::Atom(atom) if !atom.type_params.is_empty() => {
                    // ジェネリック定義はスキップ
                }
                _ => {
                    result.push(item.clone());
                }
            }
        }

        // 各インスタンスを展開
        for instance_name in &self.instances {
            let tref = parse_type_ref(instance_name);

            // Struct の単相化
            if let Some(generic_def) = self.generic_structs.get(&tref.name) {
                if let Some(mono_struct) = self.monomorphize_struct(generic_def, &tref) {
                    result.push(Item::StructDef(mono_struct));
                }
            }

            // Enum の単相化
            if let Some(generic_def) = self.generic_enums.get(&tref.name) {
                if let Some(mono_enum) = self.monomorphize_enum(generic_def, &tref) {
                    result.push(Item::EnumDef(mono_enum));
                }
            }

            // Atom の単相化
            if let Some(generic_def) = self.generic_atoms.get(&tref.name) {
                if let Some(mono_atom) = self.monomorphize_atom(generic_def, &tref, module_env) {
                    result.push(Item::Atom(mono_atom));
                }
            }
        }

        result
    }

    /// ジェネリック Struct を具体型で単相化する
    fn monomorphize_struct(&self, generic: &StructDef, instance: &TypeRef) -> Option<StructDef> {
        let type_map = self.build_type_map(&generic.type_params, &instance.type_args)?;
        let mono_name = instance.display_name();

        let fields = generic
            .fields
            .iter()
            .map(|f| {
                let new_type_ref = f.type_ref.substitute(&type_map);
                StructField {
                    name: f.name.clone(),
                    type_name: new_type_ref.display_name(),
                    type_ref: new_type_ref,
                    constraint: f.constraint.clone(),
                }
            })
            .collect();

        Some(StructDef {
            name: mono_name,
            type_params: vec![], // 単相化後は型パラメータなし
            fields,
            invariants: generic.invariants.clone(),
            method_names: generic.method_names.clone(),
            methods: generic.methods.clone(),
            span: generic.span.clone(),
        })
    }

    /// ジェネリック Enum を具体型で単相化する
    fn monomorphize_enum(&self, generic: &EnumDef, instance: &TypeRef) -> Option<EnumDef> {
        let type_map = self.build_type_map(&generic.type_params, &instance.type_args)?;
        let mono_name = instance.display_name();

        let variants = generic
            .variants
            .iter()
            .map(|v| {
                let new_field_types: Vec<TypeRef> = v
                    .field_types
                    .iter()
                    .map(|ft| ft.substitute(&type_map))
                    .collect();
                let new_fields: Vec<String> =
                    new_field_types.iter().map(|ft| ft.display_name()).collect();
                let is_recursive = new_fields.iter().any(|f| f == &mono_name);
                EnumVariant {
                    name: v.name.clone(),
                    fields: new_fields,
                    field_types: new_field_types,
                    is_recursive,
                }
            })
            .collect();

        let any_recursive = generic.variants.iter().any(|v| v.is_recursive);

        Some(EnumDef {
            name: mono_name,
            type_params: vec![],
            variants,
            is_recursive: any_recursive,
            span: generic.span.clone(),
        })
    }

    /// Substitute type parameters inside a type annotation string, recursing
    /// into array `[T]` and generic `Name<T, ...>` structure. Used for atom
    /// return types, which are stored as plain strings rather than `TypeRef`s:
    /// without this, a monomorphized instance kept the bare type parameter in
    /// its return type and the verifier silently minted it at the integer sort.
    fn substitute_type_string(
        type_name: &str,
        type_map: &std::collections::HashMap<String, TypeRef>,
    ) -> String {
        let trimmed = type_name.trim();
        if let Some(replacement) = type_map.get(trimmed) {
            return replacement.display_name();
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let inner = &trimmed[1..trimmed.len() - 1];
            return format!("[{}]", Self::substitute_type_string(inner, type_map));
        }
        if let Some(open) = trimmed.find('<') {
            if trimmed.ends_with('>') {
                let base = &trimmed[..open];
                let inner = &trimmed[open + 1..trimmed.len() - 1];
                let mut depth = 0i32;
                let mut args = Vec::new();
                let mut current = String::new();
                for ch in inner.chars() {
                    match ch {
                        '<' => {
                            depth += 1;
                            current.push(ch);
                        }
                        '>' => {
                            depth -= 1;
                            current.push(ch);
                        }
                        ',' if depth == 0 => {
                            args.push(current.trim().to_string());
                            current.clear();
                        }
                        _ => current.push(ch),
                    }
                }
                if !current.trim().is_empty() {
                    args.push(current.trim().to_string());
                }
                let substituted: Vec<String> = args
                    .iter()
                    .map(|arg| Self::substitute_type_string(arg, type_map))
                    .collect();
                return format!("{}<{}>", base, substituted.join(", "));
            }
        }
        type_name.to_string()
    }

    /// ジェネリック Atom を具体型で単相化する
    /// `module_env` が提供された場合、トレイト境界を検証する。
    fn monomorphize_atom(
        &self,
        generic: &Atom,
        instance: &TypeRef,
        module_env: Option<&crate::verification::ModuleEnv>,
    ) -> Option<Atom> {
        let type_map = self.build_type_map(&generic.type_params, &instance.type_args)?;
        let mono_name = instance.display_name();

        // トレイト境界バリデーション
        if let Some(menv) = module_env {
            for bound in &generic.where_bounds {
                if let Some(concrete_type_ref) = type_map.get(&bound.param) {
                    let concrete_name = concrete_type_ref.display_name();
                    for trait_name in &bound.bounds {
                        if trait_name == "Effect" {
                            // "Effect" 境界は特別扱い: エフェクト定義の存在を確認
                            if !menv.has_effect_def(&concrete_name) {
                                eprintln!(
                                    "  \u{26a0}\u{fe0f}  Trait bound violation: '{}' is not a known effect \
                                     (required by bound '{}: Effect' in atom '{}')",
                                    concrete_name, bound.param, generic.name
                                );
                                return None;
                            }
                        } else {
                            // 通常のトレイト境界: impl が存在するか確認
                            if let Err(e) = menv.check_trait_bounds(
                                &concrete_name,
                                std::slice::from_ref(trait_name),
                            ) {
                                eprintln!(
                                    "  \u{26a0}\u{fe0f}  Trait bound violation in monomorphization of '{}': {}",
                                    mono_name, e
                                );
                                return None;
                            }
                        }
                    }
                }
            }
        }

        let params = generic
            .params
            .iter()
            .map(|p| {
                if let Some(tref) = &p.type_ref {
                    let new_type_ref = tref.substitute(&type_map);
                    Param {
                        name: p.name.clone(),
                        type_name: Some(new_type_ref.display_name()),
                        type_ref: Some(new_type_ref),
                        is_ref: p.is_ref,
                        is_ref_mut: p.is_ref_mut,
                        consume: p.consume,
                        fn_contract_requires: p.fn_contract_requires.clone(),
                        fn_contract_ensures: p.fn_contract_ensures.clone(),
                        fn_contract_resources: p.fn_contract_resources.clone(),
                        fn_contract_termination: p.fn_contract_termination.clone(),
                    }
                } else {
                    p.clone()
                }
            })
            .collect();

        // エフェクトの単相化: effects: [E] → effects: [FileWrite]
        let mono_effects: Vec<Effect> = generic
            .effects
            .iter()
            .map(|eff| {
                if let Some(concrete_type_ref) = type_map.get(&eff.name) {
                    // エフェクト変数を具体エフェクトに置換
                    Effect {
                        name: concrete_type_ref.name.clone(),
                        params: eff.params.clone(),
                        span: eff.span.clone(),
                        negated: eff.negated,
                    }
                } else {
                    eff.clone()
                }
            })
            .collect();

        let mut perform_effect_substitutions = generic.perform_effect_substitutions.clone();
        for bound in &generic.where_bounds {
            if bound.bounds.contains(&"Effect".to_string()) {
                if let Some(concrete_type_ref) = type_map.get(&bound.param) {
                    perform_effect_substitutions
                        .insert(bound.param.clone(), concrete_type_ref.name.clone());
                }
            }
        }

        // requires/ensures 内のエフェクト変数を置換（将来の拡張に備えて）
        // ワードバウンダリ付き置換で部分文字列マッチを防ぐ
        // 例: param="E" が "Error" 内の "E" にマッチしないようにする
        let mut mono_requires = generic.requires.clone();
        let mut mono_ensures = generic.ensures.clone();
        let mut mono_clause_modes = generic.clause_modes.clone();
        for bound in &generic.where_bounds {
            if bound.bounds.contains(&"Effect".to_string()) {
                if let Some(concrete_type_ref) = type_map.get(&bound.param) {
                    let param = &bound.param;
                    let concrete = &concrete_type_ref.name;
                    if let Ok(re) = regex::Regex::new(&format!(r"\b{}\b", regex::escape(param))) {
                        mono_requires = re
                            .replace_all(&mono_requires, concrete.as_str())
                            .to_string();
                        mono_ensures = re.replace_all(&mono_ensures, concrete.as_str()).to_string();
                        for clause_mode in &mut mono_clause_modes {
                            clause_mode.clause = re
                                .replace_all(&clause_mode.clause, concrete.as_str())
                                .to_string();
                        }
                    }
                }
            }
        }

        Some(Atom {
            name: mono_name,
            type_params: vec![],
            where_bounds: vec![], // 単相化後は境界なし
            params,
            trace_id: None,
            spec_metadata: std::collections::HashMap::new(),
            requires: mono_requires,
            clause_labels: generic.clause_labels.clone(),
            clause_modes: mono_clause_modes,
            covers: generic.covers.clone(),
            forall_constraints: generic.forall_constraints.clone(),
            ensures: mono_ensures,
            body_expr: generic.body_expr.clone(),
            body_span: generic.body_span.clone(),
            perform_effect_substitutions,
            consumed_params: generic.consumed_params.clone(),
            resources: generic.resources.clone(),
            is_async: generic.is_async,
            trust_level: generic.trust_level.clone(),
            max_unroll: generic.max_unroll,
            str_bound: generic.str_bound,
            invariant: generic.invariant.clone(),
            effects: mono_effects,
            return_type: generic
                .return_type
                .as_deref()
                .map(|rt| Self::substitute_type_string(rt, &type_map)),
            decreases: generic.decreases.clone(),
            span: generic.span.clone(),
            effect_pre: generic
                .effect_pre
                .iter()
                .map(|(k, v)| {
                    let new_key = if let Some(concrete) = type_map.get(k) {
                        concrete.name.clone()
                    } else {
                        k.clone()
                    };
                    (new_key, v.clone())
                })
                .collect(),
            effect_post: generic
                .effect_post
                .iter()
                .map(|(k, v)| {
                    let new_key = if let Some(concrete) = type_map.get(k) {
                        concrete.name.clone()
                    } else {
                        k.clone()
                    };
                    (new_key, v.clone())
                })
                .collect(),
        })
    }

    /// 型パラメータ名と型引数の対応マップを構築する
    fn build_type_map(
        &self,
        type_params: &[String],
        type_args: &[TypeRef],
    ) -> Option<HashMap<String, TypeRef>> {
        if type_params.len() != type_args.len() {
            return None;
        }
        let map: HashMap<String, TypeRef> = type_params
            .iter()
            .zip(type_args.iter())
            .map(|(param, arg)| (param.clone(), arg.clone()))
            .collect();
        Some(map)
    }

    /// ジェネリック定義が存在するかどうか
    pub fn has_generics(&self) -> bool {
        !self.generic_structs.is_empty()
            || !self.generic_enums.is_empty()
            || !self.generic_atoms.is_empty()
    }

    /// 収集されたインスタンス一覧を返す（デバッグ用）
    #[allow(dead_code)]
    pub fn instances(&self) -> &HashSet<String> {
        &self.instances
    }
}

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_module, Item};

    /// Helper: parse items, set up monomorphizer with manual instance registration,
    /// build module_env, and return monomorphized items.
    /// The expression parser doesn't handle generic function calls like `pipe<FileWrite>(...)`,
    /// so we manually register instances (same as main.rs pipeline which uses item-level parsing).
    fn setup_mono_with_instances(source: &str, instances: &[&str]) -> Vec<Item> {
        let items = parse_module(source);
        let mut mono = Monomorphizer::new();
        mono.collect(&items);

        // Manually register instances since the expression parser treats
        // `pipe<FileWrite>(...)` as comparisons, not generic calls
        for inst in instances {
            mono.instances.insert(inst.to_string());
        }

        let mut module_env = crate::verification::ModuleEnv::new();
        for item in &items {
            if let Item::EffectDef(e) = item {
                module_env.register_effect(e);
            }
        }

        mono.monomorphize(&items, Some(&module_env))
    }

    #[test]
    fn test_monomorphize_effect_variable() {
        let source = r#"
effect FileWrite;

atom pipe<E: Effect>(f: atom_ref(i64) -> i64 with E)
    effects: [E];
    requires: true;
    ensures: true;
    body: call(f, 42);

atom main()
    effects: [FileWrite];
    requires: true;
    ensures: true;
    body: call(pipe, 42);
"#;
        let mono_items = setup_mono_with_instances(source, &["pipe<FileWrite>"]);

        let mono_atoms: Vec<_> = mono_items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();

        let pipe_mono = mono_atoms.iter().find(|a| a.name.contains("pipe")).unwrap();
        assert!(
            pipe_mono.type_params.is_empty(),
            "単相化後は型パラメータなし"
        );
        assert_eq!(pipe_mono.effects.len(), 1);
        assert_eq!(
            pipe_mono.effects[0].name, "FileWrite",
            "E → FileWrite に置換されるべき"
        );

        // パラメータ f の TypeRef.effect_set も具体化されていることを確認
        let f_param = &pipe_mono.params[0];
        if let Some(ref type_ref) = f_param.type_ref {
            assert_eq!(type_ref.effect_set, Some(vec!["FileWrite".to_string()]));
        }
    }

    #[test]
    fn test_monomorphize_effect_body_expr() {
        let source = r#"
effect Network;

atom do_net<E: Effect>(x: i64)
    effects: [E];
    requires: true;
    ensures: true;
    body: { perform E.call(x); x };

atom main()
    effects: [Network];
    requires: true;
    ensures: true;
    body: 42;
"#;
        let mono_items = setup_mono_with_instances(source, &["do_net<Network>"]);

        let mono_atoms: Vec<_> = mono_items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();

        let do_net_mono = mono_atoms
            .iter()
            .find(|a| a.name.contains("do_net"))
            .unwrap();
        assert!(do_net_mono.body_expr.contains("perform E.call(x)"));
        let Stmt::Block(stmts, _) = parse_atom_body_checked(do_net_mono).unwrap() else {
            panic!("expected block");
        };
        assert!(
            matches!(&stmts[0], Stmt::Expr(Expr::Perform { effect, receiver: None, .. }, _)
            if effect == "Network")
        );
    }

    #[test]
    fn test_monomorphize_effect_does_not_capture_capability_receiver() {
        let source = r#"effect Network;
effect Storage;
type StoreCap = capability Storage;
atom use_effect<E: Effect>(Network: StoreCap) -> i64
    effects: [E, Storage];
    body: { perform E.send(); perform Network.write(); 1 };
"#;
        let items = setup_mono_with_instances(source, &["use_effect<Network>"]);
        let atom = items
            .iter()
            .find_map(|item| match item {
                Item::Atom(atom) if atom.name == "use_effect<Network>" => Some(atom),
                _ => None,
            })
            .expect("monomorphized atom");
        let Stmt::Block(stmts, _) = parse_atom_body_checked(atom).unwrap() else {
            panic!("expected block");
        };
        assert!(matches!(&stmts[0], Stmt::Expr(Expr::Perform {
            effect, receiver: None, span: Some(span), ..
        }, _) if effect == "Network" && span.line == 6));
        assert!(matches!(&stmts[1], Stmt::Expr(Expr::Perform {
            effect, receiver: Some(receiver), ..
        }, _) if effect == "Storage" && receiver == "Network"));
    }

    #[test]
    fn test_monomorphize_multiple_effect_params() {
        let source = r#"
effect FileRead;
effect FileWrite;

atom transform<E1: Effect, E2: Effect>(x: i64)
    effects: [E1, E2];
    requires: true;
    ensures: true;
    body: x;

atom main()
    effects: [FileRead, FileWrite];
    requires: true;
    ensures: true;
    body: 1;
"#;
        let mono_items = setup_mono_with_instances(source, &["transform<FileRead, FileWrite>"]);

        let mono_atoms: Vec<_> = mono_items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();

        let transform_mono = mono_atoms
            .iter()
            .find(|a| a.name.contains("transform"))
            .unwrap();
        assert_eq!(transform_mono.effects.len(), 2);
        let effect_names: Vec<&str> = transform_mono
            .effects
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert!(effect_names.contains(&"FileRead"));
        assert!(effect_names.contains(&"FileWrite"));
    }
}
