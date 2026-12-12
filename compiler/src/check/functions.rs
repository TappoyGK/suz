//! 関数の宣言・引数・戻り値と本体を検査する。汎用関数の記号的な検査と、呼び出しに必要な具体化をまとめる。
//!
//! 利用元: [`crate::check`]。
//! 主な対象規則: `[decl.duplicate]`、`[decl.shadowing]`、`[fn.call]`、`[fn.parameter-scope]`、`[fn.return]`、`[num.fn-body]`。

use super::{
    control, declarations, diagnostics,
    expression::coerced as expression,
    ir::{CheckedExpression, CheckedFunction, CheckedProgram, Value},
    scope::{Scope, Signature},
    statements::{self, Binding},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Program, Type},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

type SignatureTables = (
    Rc<BTreeMap<String, Rc<Signature>>>,
    Rc<Vec<Option<Rc<Signature>>>>,
    Rc<BTreeMap<usize, Vec<Rc<Signature>>>>,
);

fn build_signatures(
    program: &Program,
    structs: &super::type_parameters::structs::Structs,
    enum_names: &BTreeMap<String, usize>,
    range_names: &BTreeMap<String, usize>,
    binding_names: &BTreeSet<&str>,
) -> Result<SignatureTables, Diagnostic> {
    let mut signatures: BTreeMap<String, Rc<Signature>> = BTreeMap::new();
    for (id, function) in program.functions.iter().enumerate() {
        let mut method = function.method;
        if let Some(method) = &mut method {
            method.owner = structs.resolve_with_parameters(
                method.owner,
                &[],
                function.location,
                &function.type_parameters,
            )?;
        }
        if let Some(method) = method {
            let member = function.name.rsplit('.').next().unwrap();
            let collision = match method.owner {
                Type::Struct(id) => structs.get(id).fields.iter().any(|f| f.name == member),
                Type::Enum(ty) => program.enums[ty.id].variants.iter().any(|v| v == member),
                Type::Range(_) => false,
                _ => unreachable!(),
            };
            if method.operator.is_some() && signatures.contains_key(&function.name) {
                return Err(function.location.error(
                    ErrorKind::InvalidSource,
                    if function.parameters.len() == 1 {
                        crate::diagnostic!(
                            "operator.unary",
                            "duplicate unary operator definition"
                        )
                    } else {
                        crate::diagnostic!(
                            "operator.overload",
                            "duplicate operator definition for this right-hand type or numeric family"
                        )
                    },
                ));
            }
            if collision || signatures.contains_key(&function.name) {
                return Err(function.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "method.name",
                        "method name conflicts with a field, variant or another method"
                    ),
                ));
            }
        }
        if signatures.contains_key(&function.name)
            || binding_names.contains(function.name.as_str())
            || enum_names.contains_key(&function.name)
            || range_names.contains_key(&function.name)
            || structs.contains_name(&function.name)
            || structs.shapes.contains_name(&function.name)
        {
            return Err(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.duplicate", "duplicate top-level name"),
            ));
        }
        signatures.insert(
            function.name.clone(),
            Rc::new(Signature {
                type_parameters: function.type_parameters.len(),
                type_parameter_names: (!function.type_parameters.is_empty()).then(|| {
                    Rc::new(
                        function
                            .type_parameters
                            .iter()
                            .map(|p| p.name.clone())
                            .collect(),
                    )
                }),
                needs: function.needs.clone(),
                parameter_names: (!function.contracts.is_empty())
                    .then(|| Rc::new(function.parameters.iter().map(|p| p.name.clone()).collect())),
                dimension_names: (!function.contracts.is_empty()).then(|| {
                    let mut dims = Vec::new();
                    let mut seen = std::collections::BTreeSet::new();
                    for (param_index, parameter) in function.parameters.iter().enumerate() {
                        for dim in &parameter.dimensions {
                            if seen.insert(dim.name.as_str()) {
                                dims.push((dim.name.clone(), param_index, dim.index));
                            }
                        }
                    }
                    Rc::new(dims)
                }),
                contracts: function.contracts.clone(),
                method,
                external: false,
                interrupt: function.interrupt.is_some(),
                id,
                parameters: function
                    .parameters
                    .iter()
                    .map(|p| {
                        structs.resolve_with_parameters(
                            p.ty,
                            &[],
                            p.location,
                            &function.type_parameters,
                        )
                    })
                    .collect::<Result<_, _>>()?,
                result: structs.resolve_with_parameters(
                    function.result,
                    &[],
                    function.location,
                    &function.type_parameters,
                )?,
                errors: function.errors.clone(),
                visible_lines: function.visible_lines.clone(),
            }),
        );
    }
    super::ffi::signatures(program, structs, enum_names, binding_names, &mut signatures)?;
    let mut by_id = vec![None; program.functions.len() + program.externs.len()];
    let mut operator_methods_by_owner: BTreeMap<usize, Vec<Rc<Signature>>> = BTreeMap::new();
    for signature in signatures.values() {
        by_id[signature.id] = Some(Rc::clone(signature));
        if signature.parameters.len() == 2
            && let Some(method) = signature.method
            && method.operator.is_some()
            && let Type::Struct(owner_id) = method.owner
        {
            let decl_id = structs
                .get(owner_id)
                .application
                .as_ref()
                .map_or(owner_id, |app| app.declaration);
            operator_methods_by_owner
                .entry(decl_id)
                .or_default()
                .push(Rc::clone(signature));
        }
    }
    Ok((
        Rc::new(signatures),
        Rc::new(by_id),
        Rc::new(operator_methods_by_owner),
    ))
}

/// 戻り値型の `typeof(式)` を、仮引数を見えるようにして署名の型へ置き換える。別の関数の
/// `typeof` の戻り値型に依存する場合は、その関数を先に決める。決まらなければ循環である。
///
/// 式の型を決める違反（[method.call]・[module.sif-items]・[module.qualified] など）は本体の
/// 段階に属するので（[diagnostic.stage]）、すぐには返さず、その関数を無効な名前として記録する。
/// 記録した違反は本体の違反と位置で比べ、その関数の呼び出しは同じ違反を返す。型名の解決と
/// 循環は宣言の段階なので、すぐに返す。
fn typeof_results(program: &Program, mut globals: Scope) -> Result<Scope, Diagnostic> {
    let pending: Vec<&crate::ast::Function> = program
        .functions
        .iter()
        .filter(|f| matches!(f.result, Type::StaticOf(_)))
        .collect();
    // まだ決まっていない `typeof` の番号ごとに、それを待っている関数。依存先が決まったら、
    // 待っている関数だけを作業の列に戻す。鎖の長さに比例する回数で済む。
    let mut waiting: std::collections::HashMap<usize, Vec<&crate::ast::Function>> =
        std::collections::HashMap::new();
    // 循環の判定に使う、関数ごとの未決定の依存先（`typeof` の番号）のすべて。
    let mut depends: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    let mut work: std::collections::VecDeque<&crate::ast::Function> =
        pending.iter().copied().collect();
    let mut unresolved = pending.len();
    while let Some(function) = work.pop_front() {
        let signature = Rc::clone(&globals.functions[&function.name]);
        let scope = signature_scope(&globals, function, &signature)?;
        globals.structs.typeof_unresolved.borrow_mut().clear();
        let result = scope.resolve_type_at(function.result, function.location);
        // `Rc` の参照を 1 つにして、下の表の更新で表全体を複製しない。
        drop(scope);
        let used = std::mem::take(&mut *globals.structs.typeof_unresolved.borrow_mut());
        // まだ決まっていない戻り値型の値を使った式は、違反になっても型が決まっても、
        // その型が決まってから検査し直す。決まらなければ循環とする（[type.typeof]）。
        if let Err(error) = &result
            && declaration_stage(error)
        {
            return result.map(|_| globals);
        }
        let blocked = match &result {
            Ok(ty) if matches!(ty.leaf(), Type::StaticOf(_)) => match ty.leaf() {
                Type::StaticOf(id) => Some(id),
                _ => None,
            },
            _ => used.first().copied(),
        };
        if let Some(id) = blocked {
            let mut ids = used.clone();
            ids.push(id);
            // 検査が途中の違反で止まると、後ろの呼び出しの依存先は記録されない。式に書いた
            // 呼び出しのうち、戻り値型がまだ決まっていない関数も依存先に加える。
            if let Type::StaticOf(own) = function.result {
                ids.extend(unresolved_calls(
                    globals.structs.typeof_expression(own),
                    &globals,
                ));
            }
            ids.sort_unstable();
            ids.dedup();
            depends.insert(function.name.as_str(), ids);
            waiting.entry(id).or_default().push(function);
            continue;
        }
        depends.remove(function.name.as_str());
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                // 戻り値型は決まらないので、本体の検査が別の違反を作らない `void` にする。
                std::rc::Rc::make_mut(&mut globals.invalid_constants)
                    .insert(function.name.clone(), error);
                Type::Void
            }
        };
        let mut resolved = (*signature).clone();
        drop(signature);
        resolved.result = result;
        let resolved = Rc::new(resolved);
        let id = resolved.id;
        Rc::make_mut(&mut globals.functions).insert(function.name.clone(), Rc::clone(&resolved));
        Rc::make_mut(&mut globals.functions_by_id)[id] = Some(resolved);
        unresolved -= 1;
        if let Type::StaticOf(own) = function.result
            && let Some(next) = waiting.remove(&own)
        {
            work.extend(next);
        }
    }
    if unresolved > 0 {
        // 待っている関数が残れば循環である。主位置は、循環に入っている関数のうち、ソースの順で
        // 最初のものの `typeof` の式。循環の関数を待つだけの関数は、循環に入っていない。
        let owners: std::collections::HashMap<usize, &crate::ast::Function> = pending
            .iter()
            .filter_map(|f| match f.result {
                Type::StaticOf(id) => Some((id, *f)),
                _ => None,
            })
            .collect();
        // 未決定の依存先のすべてを辺としてたどり、自身に戻る経路があれば循環に入っている。
        let in_cycle = |start: &crate::ast::Function| {
            let mut seen = std::collections::HashSet::new();
            let mut stack = vec![start.name.as_str()];
            while let Some(name) = stack.pop() {
                for id in depends.get(name).map_or(&[][..], Vec::as_slice) {
                    let Some(owner) = owners.get(id) else {
                        continue;
                    };
                    if owner.name == start.name {
                        return true;
                    }
                    if seen.insert(owner.name.as_str()) {
                        stack.push(owner.name.as_str());
                    }
                }
            }
            false
        };
        let unresolved_result = |f: &crate::ast::Function| {
            matches!(globals.functions[&f.name].result, Type::StaticOf(_))
        };
        let first = pending
            .iter()
            .find(|f| unresolved_result(f) && in_cycle(f))
            .or_else(|| pending.iter().find(|f| unresolved_result(f)))
            .expect("an unresolved function remains");
        let Type::StaticOf(id) = first.result else {
            unreachable!("pending results are typeof")
        };
        return Err(globals
            .structs
            .typeof_expression(id)
            .start_location()
            .error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("type.typeof", "typeof depends on its own type"),
            ));
    }
    Ok(globals)
}

/// 式に書いた関数の呼び出しのうち、戻り値型の `typeof` がまだ決まっていないものの番号。
fn unresolved_calls(expr: &crate::ast::Expression, globals: &Scope) -> Vec<usize> {
    struct Calls<'a> {
        globals: &'a Scope,
        ids: Vec<usize>,
    }
    impl<'ast> crate::ast::visit::Visitor<'ast> for Calls<'_> {
        fn expression(&mut self, expr: &'ast crate::ast::Expression) -> Result<(), Diagnostic> {
            if let crate::ast::ExpressionKind::Call { name, .. } = &expr.kind
                && let Some(signature) = self.globals.functions.get(name)
                && let Type::StaticOf(id) = signature.result
            {
                self.ids.push(id);
            }
            crate::ast::visit::walk_expression(self, expr)
        }
    }
    let mut calls = Calls {
        globals,
        ids: Vec::new(),
    };
    let _ = crate::ast::visit::Visitor::expression(&mut calls, expr);
    calls.ids
}

/// `typeof(式)` の解決の違反のうち、宣言の段階に属するもの（[diagnostic.stage]）。
fn declaration_stage(error: &Diagnostic) -> bool {
    matches!(
        error.rule(),
        "type.name" | "num.places" | "num.fn-undeclared" | "type.typeof"
    )
}

/// 宣言か定義の戻り値型が `typeof(式)` の `impl fn` で、定義に書いた戻り値型を解決し、
/// `.sif` の宣言の型と同じであることを確かめる（[module.impl-fn]）。比較は本体の段階に
/// 属するので、違反は本体の違反と位置で比べる（[diagnostic.stage]）。
fn implemented_results(
    program: &Program,
    globals: &Scope,
    failures: &mut super::failures::Failures,
) {
    for function in &program.functions {
        // 戻り値型を決められなかった関数は、その違反だけを報告する。
        if function.implemented_result.is_some()
            && !globals.invalid_constants.contains_key(&function.name)
        {
            failures.accept(implemented_result(function, globals));
        }
    }
}

fn implemented_result(function: &crate::ast::Function, globals: &Scope) -> Result<(), Diagnostic> {
    let Some(written) = function.implemented_result else {
        return Ok(());
    };
    let signature = Rc::clone(&globals.functions[&function.name]);
    let scope = signature_scope(globals, function, &signature)?;
    let written = if matches!(written, Type::StaticOf(_)) {
        scope.resolve_type_at(written, function.location)?
    } else {
        // 宣言の型（[`build_signatures`]）と同じ形に解決する。
        globals.structs.resolve_with_parameters(
            written,
            &[],
            function.location,
            &function.type_parameters,
        )?
    };
    if written != signature.result {
        return Err(function.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "module.impl-fn",
                "impl fn '{}' does not match its declaration in the .sif file",
                function.name
            ),
        ));
    }
    Ok(())
}

/// 戻り値型の `typeof(式)` を検査するスコープ。型引数と要求、`self`、仮引数が見える。
fn signature_scope(
    globals: &Scope,
    function: &crate::ast::Function,
    signature: &Signature,
) -> Result<Scope, Diagnostic> {
    let mut scope = definition_scope(
        globals,
        &function.type_parameters,
        &function.needs,
        function.location,
    )?;
    let receiver = signature.parameters.len() - function.parameters.len();
    if receiver == 1 {
        scope.insert_local(
            "self".into(),
            Binding::local(0, signature.parameters[0], false, false, function.location),
        );
    }
    for (index, parameter) in function.parameters.iter().enumerate() {
        scope.insert_local(
            parameter.name.clone(),
            Binding::local(
                index + receiver,
                signature.parameters[index + receiver],
                false,
                false,
                parameter.location,
            ),
        );
    }
    Ok(scope)
}

fn declaration_scope(
    program: &Program,
    enum_names: &Rc<BTreeMap<String, usize>>,
    range_names: &Rc<BTreeMap<String, usize>>,
    binding_names: &BTreeSet<&str>,
) -> Result<Scope, Diagnostic> {
    let structs = Rc::new(super::type_parameters::structs::Structs::new(program));
    structs.prepare()?;
    let (signatures, functions_by_id, operator_methods_by_owner) =
        build_signatures(program, &structs, enum_names, range_names, binding_names)?;
    Ok(Scope {
        function_types: structs.shapes.types.clone(),
        structs,
        enum_names: enum_names.clone(),
        range_names: range_names.clone(),
        has_operator_methods: program
            .functions
            .iter()
            .any(|f| f.method.is_some_and(|m| m.operator.is_some())),
        functions: signatures,
        functions_by_id,
        operator_methods_by_owner,
        instances: Rc::new(std::cell::RefCell::new(super::generic::Instances::new(
            program.functions.len() + program.externs.len(),
        ))),
        ..Scope::default()
    })
}

pub(super) fn check(
    program: &Program,
    embeds: &Rc<crate::embed::Embeds>,
) -> Result<CheckedProgram, Diagnostic> {
    let binding_names: BTreeSet<&str> = program.bindings.iter().map(|b| b.name.as_str()).collect();
    let enum_names: Rc<BTreeMap<String, usize>> = Rc::new(
        program
            .enums
            .iter()
            .enumerate()
            .map(|(id, e)| (e.name.clone(), id))
            .collect(),
    );
    let range_names: Rc<BTreeMap<String, usize>> = Rc::new(
        program
            .ranges
            .iter()
            .enumerate()
            .map(|(id, r)| (r.name.clone(), id))
            .collect(),
    );
    let mut scope = declaration_scope(program, &enum_names, &range_names, &binding_names)?;
    super::interrupt::declarations(&program.functions)?;
    scope.outputs.embeds = embeds.clone();
    let main_id = scope.functions["main"].id;
    let patched_program;
    let (program, scope) = if !program.ranges.is_empty() {
        let resolved_ranges = declarations::resolve_ranges(
            &program.bindings,
            &program.enums,
            &program.ranges,
            scope,
        )?;
        let mut cloned = program.clone();
        cloned.patch_ranges(&resolved_ranges);
        for &(range_id, loc) in &cloned.arrays.range_dim_uses {
            if !resolved_ranges[range_id].ty.is_resolved() {
                continue;
            }
            let dim = crate::ast::arrays::ArrayIndexType::Range(resolved_ranges[range_id].ty);
            if dim.count_len().is_none() {
                return Err(loc.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.layout",
                        "range type '{}' has too many elements for an array dimension",
                        resolved_ranges[range_id].name
                    ),
                ));
            }
        }
        for array in &cloned.arrays.entries {
            for dim in array.dims.iter().flatten() {
                if let crate::ast::arrays::ArrayIndexType::Range(r) = dim
                    && r.is_resolved()
                    && dim.count_len().is_none()
                {
                    return Err(resolved_ranges[r.id].location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.layout",
                            "range type '{}' has too many elements for an array dimension",
                            resolved_ranges[r.id].name
                        ),
                    ));
                }
            }
        }
        // 定数評価が追加した配列・構造体・関数型の番号は、元の型表に属する。
        // 値域を確定した型表と同じスコープで定数を再評価し、古い番号を持ち越さない。
        let mut scope = declaration_scope(&cloned, &enum_names, &range_names, &binding_names)?;
        scope.outputs.embeds = embeds.clone();
        patched_program = cloned;
        (&patched_program, scope)
    } else {
        (program, scope)
    };
    let (globals, _, mut warnings) =
        declarations::resolve(&program.bindings, &program.enums, &program.ranges, scope)?;
    let globals = typeof_results(program, globals)?;
    let mut failures = super::failures::Failures::default();
    implemented_results(program, &globals, &mut failures);
    for error in globals.invalid_constants.values() {
        failures.record(error.clone());
    }
    for error in globals.invalid_ranges.values() {
        failures.record(error.clone());
    }
    for group in &program.need_groups {
        definition_scope(
            &globals,
            &group.type_parameters,
            &group.needs,
            group.location,
        )?;
    }
    for declaration in &program.fnshapes {
        // 型引数のない宣言には、空の型引数スコープを作らない。
        let context;
        let scope = if declaration.type_parameters.is_empty() {
            &globals
        } else {
            context = definition_scope(
                &globals,
                &declaration.type_parameters,
                &declaration.needs,
                declaration.location,
            )?;
            &context
        };
        let signature = &program.function_types[declaration.type_id];
        for &ty in signature.parameters.iter().chain([&signature.result]) {
            failures.accept(scope.resolve_type_at(ty, declaration.location));
        }
    }
    // フィールドの型はprepare/applyで解決済み。ここでは宣言に書かれた要求を確認する。
    for (id, declaration) in program.structs.iter().enumerate() {
        let context;
        let (scope, ty) = if declaration.type_parameters.is_empty() {
            (&globals, Type::Struct(id))
        } else {
            context = definition_scope(
                &globals,
                &declaration.type_parameters,
                &declaration.needs,
                declaration.location,
            )?;
            let ty = context.structs.apply(
                id,
                (0..declaration.type_parameters.len())
                    .map(Type::Parameter)
                    .collect(),
                declaration.location,
            )?;
            (&context, ty)
        };
        super::type_parameters::struct_requirements(ty, scope, declaration.location)?;
        // つまみの値の構造体は、フィールドをたどっても許す型だけからなる（[knob.type]）。
        // 汎用の構造体は、型引数によらない部分をここで確かめ、残りは具体化ごとに確かめる。
        if let Type::Struct(id) = ty {
            for field in &scope.structs.get(id).fields {
                if let Type::Knob(leaf) = field.ty.leaf() {
                    failures.accept(super::atomic::knob_value(leaf.ty(), field.location, scope));
                }
            }
        }
        if scope.structs.shapes.has_generics {
            for field in &declaration.fields {
                super::type_parameters::shape_requirements(field.ty, scope, field.location)?;
            }
        }
    }
    let mut functions = Vec::new();
    failures.accept(check_instances(
        program,
        &globals,
        &mut functions,
        &mut warnings,
    ));
    for (id, function) in program.functions.iter().enumerate() {
        let start = function
            .contracts
            .first()
            .map_or(function.keyword_location, |c| c.location);
        if failures.precedes(start) {
            break;
        }
        if !function.type_parameters.is_empty() {
            let context = definition_scope(
                &globals,
                &function.type_parameters,
                &function.needs,
                function.location,
            )?;
            if let Some((_, found)) = failures.accept(check_function(function, context, id)) {
                warnings.extend(found);
            }
            continue;
        }
        if globals.functions[&function.name].is_generic() {
            match &analyze_once(function, id, &globals).result {
                Ok(found) => warnings.extend(found.iter().copied()),
                Err(error) => failures.record(error.clone()),
            }
            continue;
        }
        let result = check_function(function, globals.clone(), id);
        // 本体内のエラーより前に現れた呼び出しを先に検査する。明示的な作業スタックで呼び出し順を保ち、
        // 汎用関数の連鎖に比例してRustの呼び出しスタックが増えるのを防ぐ。
        failures.accept(check_instances(
            program,
            &globals,
            &mut functions,
            &mut warnings,
        ));
        if let Some((checked, found)) = failures.accept(result) {
            functions.push(checked);
            warnings.extend(found);
        }
    }
    // 名前付き型引数の関数から既存の数値汎用関数を呼ぶ場合と、その逆の両方を処理する。
    loop {
        failures.accept(super::type_parameters::check_instances(
            program,
            &globals,
            &mut functions,
            &mut warnings,
        ));
        failures.accept(check_instances(
            program,
            &globals,
            &mut functions,
            &mut warnings,
        ));
        let instances = globals.instances.borrow();
        if instances.named_cursor == instances.named.len() && instances.queue.is_empty() {
            break;
        }
    }
    // 不完全な検査済み本体を寿命解析へ渡さない。本体の違反は寿命より優先する。
    failures.finish()?;
    super::interrupt::check(
        &program.functions,
        &functions,
        &program.externs,
        program.functions.len(),
        &globals.structs,
    )?;
    // 関数型がスカラーだけでも、クロージャはポインタを捕捉できる。
    // 型検査済みの全本体・捕捉・具体化で参照を含む値がなければ、寿命解析自体が不要。
    let arena_warnings = if globals.program_references_used.get() {
        super::arena::check_program(
            &mut functions,
            program.functions.len()..program.functions.len() + program.externs.len(),
            &program.externs,
            globals.program_loops_used.get(),
        )?
    } else {
        for function in &mut functions {
            function.lifetime = None;
        }
        Vec::new()
    };
    warnings.extend(globals.outputs.folded_arithmetic.borrow().iter().copied());
    warnings.sort_by_key(|l| (l.line, l.column));
    // 整数演算の箇所は汎用検査と具体化の両方で集まるため、ソースの演算ごとに一度だけ報告する。
    // 比較・除算の候補は汎用検査からだけ集まる。
    warnings.dedup_by_key(|l| (l.line, l.column));
    Ok(CheckedProgram {
        source_files: Vec::new(),
        arrays: globals.structs.arrays.borrow().clone(),
        arena_warnings,
        array_handler_warnings: globals
            .outputs
            .redundant_array_handlers
            .borrow()
            .iter()
            .map(|(&(line, column), related)| {
                (crate::ast::Location { line, column }, related.clone())
            })
            .collect(),
        // 構文中の `interrupt fn Shape` を、署名で解決した関数ポインタの型にする。
        externs: program
            .externs
            .iter()
            .enumerate()
            .map(|(index, function)| {
                let mut function = function.clone();
                if let Some(signature) = &globals.functions_by_id[program.functions.len() + index] {
                    for (parameter, &ty) in
                        function.parameters.iter_mut().zip(&signature.parameters)
                    {
                        parameter.ty = ty;
                    }
                }
                function
            })
            .collect(),
        external_base: program.functions.len(),
        knobs: globals
            .cells
            .knobs
            .borrow()
            .iter()
            .chain(globals.structs.knob_types.borrow().iter())
            .copied()
            .collect(),
        interrupts: program
            .functions
            .iter()
            .filter(|function| function.interrupt.is_some())
            .map(|function| globals.functions[&function.name].id)
            .collect(),
        function_types: globals.function_types.borrow().clone(),
        division_warnings: globals
            .outputs
            .divisions
            .borrow()
            .iter()
            .map(|&(line, column)| crate::ast::Location { line, column })
            .collect(),
        float_sat_nan_warnings: globals
            .outputs
            .float_sat_nans
            .borrow()
            .iter()
            .map(|&(line, column)| crate::ast::Location { line, column })
            .collect(),
        comparison_warnings: globals
            .outputs
            .comparisons
            .borrow()
            .iter()
            .map(|(&(line, column), &value)| (crate::ast::Location { line, column }, value))
            .collect(),
        constant_texts: globals.outputs.constant_texts.borrow().clone(),
        c_integer_constants: globals.outputs.c_integer_constants.borrow().clone(),
        embeds: globals.outputs.embeds.files.clone(),
        main_location: program.functions[main_id].keyword_location,
        structs: globals.structs.snapshot(),
        enums: program.enums.clone(),
        functions,
        main_id,
        unhandled_arithmetic: warnings,
    })
}

fn analyze_once(
    function: &crate::ast::Function,
    id: usize,
    scope: &Scope,
) -> Rc<super::generic::Analysis> {
    if let Some(result) = scope.instances.borrow().analyzed_functions.get(&id) {
        return result.clone();
    }
    let result = Rc::new(super::generic::analyze(function, scope));
    scope
        .instances
        .borrow_mut()
        .analyzed_functions
        .insert(id, result.clone());
    result
}

fn check_instances(
    program: &Program,
    globals: &Scope,
    functions: &mut Vec<CheckedFunction>,
    warnings: &mut Vec<crate::ast::Location>,
) -> Result<(), Diagnostic> {
    enum Task {
        Check(super::generic::Instance),
        Deferred(
            super::generic::Instance,
            Rc<super::generic::Analysis>,
            usize,
        ),
        Finish(
            super::generic::Instance,
            Result<(CheckedFunction, Vec<crate::ast::Location>), Diagnostic>,
        ),
    }
    let mut tasks: Vec<_> = globals
        .instances
        .borrow_mut()
        .queue
        .drain(..)
        .rev()
        .map(Task::Check)
        .collect();
    let mut failures = super::failures::Failures::default();
    while let Some(task) = tasks.pop() {
        match task {
            Task::Check(instance) => {
                // 再入する再帰呼び出しは既存のシグネチャを使い、完成した具体化は共有する。
                // 各本体は多くても一度だけ構築する。
                if !globals
                    .instances
                    .borrow_mut()
                    .checked_instances
                    .insert(instance.id)
                {
                    continue;
                }
                let function = &program.functions[instance.function];
                // 前方参照には汎用検査の結果が必要だが、型によらないエラーは呼び出しではなく宣言の順番で報告する。
                let analysis = analyze_once(function, instance.function, globals);
                if analysis.result.is_err() {
                    for index in (0..analysis.deferred.len()).rev() {
                        tasks.push(Task::Deferred(instance.clone(), analysis.clone(), index));
                    }
                    continue;
                }
                let mut context = globals.clone();
                context.generic_calls = Some(instance.calls.clone());
                context.mode = super::scope::Mode::Instance(instance.types);
                // 汎用検査を通過した本体だけを、具体型で構築し直す。
                let result = check_function(function, context, instance.id);
                tasks.push(Task::Finish(instance, result));
                tasks.extend(
                    globals
                        .instances
                        .borrow_mut()
                        .queue
                        .drain(..)
                        .rev()
                        .map(Task::Check),
                );
            }
            Task::Deferred(instance, analysis, index) => match &analysis.deferred[index] {
                super::generic::Deferred::Rule {
                    failures: mask,
                    diagnostic,
                } => {
                    let index = instance.types.index();
                    if mask & (1 << index) != 0 {
                        failures.record(instance_error(program, &instance, diagnostic(index)));
                    }
                }
                super::generic::Deferred::Call {
                    function,
                    types,
                    location,
                    function_value,
                } => {
                    if let Some(types) = types[instance.types.index()] {
                        globals.instances.borrow_mut().request(
                            *function,
                            types,
                            &Some(instance.calls.clone()),
                            *location,
                            *function_value,
                        );
                        tasks.extend(
                            globals
                                .instances
                                .borrow_mut()
                                .queue
                                .drain(..)
                                .rev()
                                .map(Task::Check),
                        );
                    }
                }
            },
            Task::Finish(instance, result) => {
                if let Some((checked, found)) = failures
                    .accept(result.map_err(|error| instance_error(program, &instance, error)))
                {
                    functions.push(checked);
                    warnings.extend(found);
                }
            }
        }
    }
    failures.finish()
}

fn instance_error(
    program: &Program,
    instance: &super::generic::Instance,
    error: Diagnostic,
) -> Diagnostic {
    let calls = instance.calls.locations();
    let mut diagnostic = calls[0].0.error(
        error.kind,
        crate::diagnostic!(
            if calls[0].1 {
                "fn.value-generic-check"
            } else {
                "num.fn-body"
            },
            "{} '{}' is invalid for these concrete types",
            if calls[0].1 {
                "generic function value for"
            } else {
                "generic call to"
            },
            program.functions[instance.function].name
        ),
    );
    diagnostic
        .related
        .extend(calls.iter().skip(1).map(|(site, function_value)| {
            site.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    if *function_value {
                        "fn.value-generic-check"
                    } else {
                        "num.fn-body"
                    },
                    "{}",
                    if *function_value {
                        "instantiated through this function value"
                    } else {
                        "instantiated through this call"
                    }
                ),
            )
        }));
    diagnostic.related.push(error);
    diagnostic
}

pub(super) fn check_function(
    function: &crate::ast::Function,
    mut scope: Scope,
    id: usize,
) -> Result<(CheckedFunction, Vec<crate::ast::Location>), Diagnostic> {
    scope.array_bounds = Default::default();
    scope.ref_captured = Default::default();
    let mut references = BTreeMap::new();
    if let Some(method) = function.method.filter(|m| m.mutable) {
        references.insert(
            "self".into(),
            Binding::local(0, method.owner, true, false, function.location),
        );
    }
    check_with_captures(function, scope, id, &references)
}

// 参照キャプチャーは外側の束縛への別名。未代入の判定は外側のスコープで行い、
// 本体内の代入状態を呼び出し元へ返す。通常の仮引数と値キャプチャーは従来どおり不変。
pub(super) fn check_with_captures(
    function: &crate::ast::Function,
    mut scope: Scope,
    id: usize,
    references: &BTreeMap<String, Binding>,
) -> Result<(CheckedFunction, Vec<crate::ast::Location>), Diagnostic> {
    control::validate_return_positions(&function.statements)?;
    scope.trusted_block = false;
    scope.arena_depth = 1;
    scope.lifetime_used = Default::default();
    scope.calls_used = Default::default();
    scope.callables_used = Default::default();
    scope.recovery = None;
    scope.loop_depth = 0;
    let mut warnings = Vec::new();
    // [num.fn-same]、[num.fn-body-type]、[num.fn-recursion]: 関数の具体化内の全型注釈に同じ代入を適用する。
    // 汎用の診断は記号的な型で一度収集済み。具体化では定数登録を残すが、型ごとの警告は追加しない。
    if scope.instance() {
        scope.outputs.comparisons = Default::default();
        scope.outputs.divisions = Default::default();
        scope.outputs.float_sat_nans = Default::default();
    }
    scope.errors = Rc::new(function.errors.clone());
    // `typeof(仮引数)` の戻り値型は、仮引数を登録した後に決める。
    let typeof_result = matches!(function.result, Type::StaticOf(_));
    if !typeof_result {
        scope.result = scope.resolve_type_at(function.result, function.location)?;
        super::arena::observe_type(scope.result, &scope);
    }
    let mut declared = Vec::new();
    for (parameter_id, parameter) in function.parameters.iter().enumerate() {
        if declared.contains(&parameter.name) {
            return Err(parameter.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("fn.parameter-scope", "duplicate parameter name"),
            ));
        }
        if scope.contains_key(&parameter.name)
            || scope.functions.contains_key(&parameter.name)
            || scope.is_type_name(&parameter.name)
        {
            return Err(parameter.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.shadowing", "parameter shadows a top-level name"),
            ));
        }
        let parameter_type = scope.resolve_type_at(parameter.ty, parameter.location)?;
        super::arena::observe_type(parameter_type, &scope);
        if let Some(binding) = references.get(&parameter.name) {
            let mut binding = binding.clone();
            binding.id = parameter_id;
            binding.ty = parameter_type;
            scope.ref_captured.borrow_mut().insert(parameter_id);
            scope.insert_local(parameter.name.clone(), binding);
            continue;
        }
        declared.push(parameter.name.clone());
        scope.insert_local(
            parameter.name.clone(),
            Binding {
                id: parameter_id,
                ty: parameter_type,
                mutable: false,
                parameter: true,
                loop_variable: false,
                assigned: Default::default(),
                location: parameter.location,
                constant: None,
            },
        );
    }
    if typeof_result {
        scope.result = scope.resolve_type_at(function.result, function.location)?;
        super::arena::observe_type(scope.result, &scope);
    }
    for binding in scope.locals.values().cloned().collect::<Vec<_>>() {
        super::arrays::bounds::register(
            binding.id,
            binding.ty,
            binding.mutable,
            scope
                .array_bounds
                .arrays
                .get(&binding.id)
                .cloned()
                .unwrap_or_default(),
            &mut scope,
        );
    }
    let mut next_id = function.parameters.len();
    let mut statements = Vec::new();
    let mut dimension_names = BTreeMap::new();
    for (parameter_id, parameter) in function.parameters.iter().enumerate() {
        let ty = scope.locals[&parameter.name].ty;
        super::arrays::dimensions::bind(
            &parameter.dimensions,
            parameter_id,
            ty,
            &mut scope,
            &mut next_id,
            &mut declared,
            &mut statements,
            Some(&mut dimension_names),
        )?;
    }
    super::contracts::validate_and_assume(&function.contracts, &mut scope)?;
    scope.current_ensures = Rc::new(
        function
            .contracts
            .iter()
            .filter(|c| c.kind == crate::ast::ContractKind::Ensures)
            .cloned()
            .collect(),
    );
    // 成功型がvoidの関数は、本体の末尾まで実行して戻る経路も正常に戻る位置である。
    // 閉じ波括弧の位置の`return`を補い、明示の`return`と同じく後始末を反映して@ensuresを証明する
    // （[contract.ensures]）。
    let ends_with_return;
    let body = if scope.result == Type::Void
        && !scope.current_ensures.is_empty()
        && function.builtin.is_none()
        && !control::stops(&function.statements)
    {
        let mut body = function.statements.clone();
        body.push(crate::ast::Statement::Return(
            Expression {
                kind: ExpressionKind::Void,
                location: function.end,
                height: 1,
            },
            function.end,
        ));
        ends_with_return = body;
        &ends_with_return[..]
    } else {
        &function.statements[..]
    };
    statements.extend(statements::block_with_bindings(
        body,
        &mut scope,
        &mut next_id,
        0,
        declared,
    )?);
    for (name, binding) in references {
        if scope.locals[name].assigned.get() {
            binding.assigned.set(true);
        }
    }
    let lifetime = super::arena::check_lifetimes(&scope, function, references, id)?;
    // コンパイラの実装を本体とする関数は、Suzの文を持たない（[module.namespaces]）。
    if function.builtin.is_none() {
        control::check_return_shape(function)?;
    }
    warnings.extend(diagnostics::unhandled_arithmetic(&statements));
    Ok((
        CheckedFunction {
            name: function.name.clone(),
            location: function.location,
            lifetime,
            mutable_receiver: function.method.is_some_and(|m| m.mutable),
            id,
            parameters: function
                .parameters
                .iter()
                .map(|p| scope.resolve_type_at(p.ty, p.location))
                .collect::<Result<_, _>>()?,
            result: scope.result,
            fallible: !function.errors.is_empty(),
            statements,
            builtin: function.builtin.clone(),
        },
        warnings,
    ))
}

pub(super) fn call(
    expr: &Expression,
    name: &str,
    arguments: &[Expression],
    expected: Option<Type>,
    scope: &Scope,
    handler: Option<&crate::ast::FailureHandler>,
) -> Result<CheckedExpression, Diagnostic> {
    if scope.contains_key(name) {
        let target = Expression {
            kind: ExpressionKind::Name(name.into()),
            location: expr.location,
            height: 1,
        };
        return super::function_values::invoke(expr, &target, arguments, scope, handler);
    }
    if let Some(error) = scope.invalid_constants.get(name) {
        return Err(error.clone());
    }
    let signature = scope.functions.get(name).ok_or_else(|| {
        expr.location.error(
            ErrorKind::InvalidSource,
            if scope.uncaptured.contains(name) {
                crate::diagnostic!(
                    "closure.scope",
                    "outer binding '{name}' must be listed in the capture list"
                )
            } else {
                crate::diagnostic!("fn.call", "unknown function")
            },
        )
    })?;
    if let Type::StaticOf(id) = signature.result {
        scope.structs.typeof_unresolved.borrow_mut().push(id);
    }
    // `.sif` に宣言していないメソッドは、宣言したモジュールの `.suz` からだけ呼べる。
    if let Some(lines) = &signature.visible_lines {
        let line = expr.location.line;
        let found = lines
            .iter()
            .find(|(first, last, _)| (*first..=*last).contains(&line));
        if found.is_none_or(|(_, _, sif)| *sif) {
            // 内部名 `型.名前`（演算子メソッドは `型.演算子@型`）から、メソッドの名前だけを出す。
            let local = crate::modules::local_name(name);
            let member = local.split_once('.').map_or(local, |(_, member)| member);
            let method = member.split_once('@').map_or(member, |(method, _)| method);
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                if found.is_some() {
                    crate::diagnostic!(
                        "module.sif-items",
                        "a .sif file cannot refer to method '{method}', which is declared only in the .suz file"
                    )
                } else {
                    crate::diagnostic!(
                        "module.qualified",
                        "method '{method}' is not declared in the .sif file of its module"
                    )
                },
            ));
        }
    }

    if signature.external && !scope.trusted_block {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("ffi.trusted", "C calls require a trusted block"),
        ));
    }
    if arguments.len() != signature.parameters.len() {
        return Err(expr.start_location().error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.call",
                "argument count does not match the function declaration"
            ),
        ));
    }
    for &ty in signature.parameters.iter().chain([&signature.result]) {
        scope.require_type_ranges(ty)?;
    }
    let explicit = match &expr.kind {
        ExpressionKind::Call { type_arguments, .. }
        | ExpressionKind::MethodCall { type_arguments, .. } => type_arguments.as_slice(),
        _ => &[],
    };
    if signature.type_parameters != 0 || !explicit.is_empty() {
        return super::type_parameters::call(expr, signature, explicit, arguments, scope, handler);
    }
    let generic = signature.is_generic();
    let types = super::generic::resolve(signature, arguments, expected, scope, expr.location)?;
    let concrete = |ty| types.resolve(ty);
    let arguments: Vec<_> = arguments
        .iter()
        .zip(&signature.parameters)
        .map(|(argument, ty)| {
            if let Some(family) = super::generic::Family::of(*ty) {
                super::expression::generic_argument(argument, concrete(*ty), family, scope)
            } else if signature.external {
                super::expression::extern_argument(argument, concrete(*ty), scope)
            } else if signature.method.is_some_and(|m| m.operator.is_some()) {
                super::expression::coerced(argument, Some(concrete(*ty)), scope)
            } else {
                super::function_values::argument(argument, concrete(*ty), scope)
            }
        })
        .collect::<Result<_, _>>()?;
    let call_location = if matches!(expr.kind, ExpressionKind::MethodCall { .. }) {
        expr.start_location()
    } else {
        expr.location
    };
    super::contracts::check_call(signature, &arguments, call_location, scope)?;
    if generic && scope.generic_check() {
        scope.defer_call(signature.id, types.int, types.float, expr.location, false);
    }
    let id = if generic && !scope.generic_check() {
        scope.instances.borrow_mut().request(
            signature.id,
            types.concrete(),
            &scope.generic_calls,
            expr.location,
            false,
        )
    } else {
        signature.id
    };
    let result = super::errors::finish(
        CheckedExpression {
            proof: 0,
            ty: concrete(signature.result),
            value: Value::Call {
                id,
                arguments,
                location: expr.location,
            },
        },
        &signature.errors,
        handler,
        expr,
        scope,
    )?;
    super::arrays::bounds::forget_call(scope, expr.location);
    Ok(result)
}

pub(super) fn return_value(
    value: &Expression,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let bare = matches!(value.kind, ExpressionKind::Void);
    if (scope.result == Type::Void) != bare {
        return Err(value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.return",
                "return must have a value exactly when the function returns a value"
            ),
        ));
    }
    let checked = expression(value, Some(scope.result), scope)?;
    super::cleanup::forget_for_return(scope);
    super::contracts::check_return(&checked, value.location, scope)?;
    Ok(checked)
}

/// 要求のある定義だけで要求検査を行い、通常の宣言は呼び出し元のスコープを使う。
fn definition_scope(
    globals: &Scope,
    parameters: &[crate::ast::generics::TypeParameter],
    needs: &[crate::ast::generics::Need],
    location: crate::ast::Location,
) -> Result<Scope, Diagnostic> {
    let mut context = globals.clone();
    context.named = Rc::new(super::scope::NamedTypes {
        type_parameters: Rc::new(parameters.to_vec()),
        needs: Rc::new(needs.to_vec().into()),
        type_arguments: None,
        instantiation_path: Rc::default(),
        substitution: None,
    });
    if !needs.is_empty() {
        super::type_parameters::definition_needs(&context, location)?;
    }
    Ok(context)
}
