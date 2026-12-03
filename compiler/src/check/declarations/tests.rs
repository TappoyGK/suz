//! 値域確定に必要な定数だけの解決と、定数表の共有を検査する。
use super::*;
use std::rc::Rc;

fn scope(program: &crate::ast::Program) -> Scope {
    let structs = Rc::new(crate::check::type_parameters::structs::Structs::new(
        program,
    ));
    structs.prepare().unwrap();
    Scope {
        range_names: Rc::new(
            program
                .ranges
                .iter()
                .enumerate()
                .map(|(id, r)| (r.name.clone(), id))
                .collect(),
        ),
        structs,
        ..Scope::default()
    }
}

#[test]
fn range_pass_evaluates_only_transitive_bound_dependencies() {
    let tokens = crate::lexer::lex("range Band: i32 = LOW..<HIGH\nfix LOW: i32 = 2\nfix HIGH: i32 = LOW + 4\nfix UNUSED: i32 = true\nfn main() -> u8 { return 0 }\n").unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    let resolver = prepare_ranges(
        &program.bindings,
        &program.enums,
        &program.ranges,
        scope(&program),
    )
    .unwrap();
    assert_eq!(resolver.ranges[0].ty.bounds(), (2, 5));
    assert_eq!(
        resolver
            .bindings
            .constants
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["HIGH", "LOW"]
    );
    // 無関係な不正定数は型表の確定後の通常評価で報告する。
    let (scope, _, _) = resolve(
        &program.bindings,
        &program.enums,
        &program.ranges,
        scope(&program),
    )
    .unwrap();
    let error = &scope.invalid_constants["UNUSED"];
    assert_eq!(error.line, 4);
}

#[test]
fn resolving_constants_keeps_the_shared_table_without_copying_prior_entries() {
    for count in [2_000, 4_000] {
        let mut source = String::new();
        for id in 0..count {
            source.push_str(&format!("fix C{id}: i32 = {id}\n"));
        }
        source.push_str("fn main() -> u8 { return 0 }\n");
        let tokens = crate::lexer::lex(&source).unwrap();
        let program = crate::parser::parse(&tokens).unwrap();
        let mut resolver = prepare_ranges(
            &program.bindings,
            &program.enums,
            &program.ranges,
            scope(&program),
        )
        .unwrap();
        let table = Rc::as_ptr(&resolver.bindings.constants);
        for declaration in &program.bindings {
            resolver
                .resolve(&declaration.name, declaration.location)
                .unwrap();
            assert_eq!(Rc::as_ptr(&resolver.bindings.constants), table);
            assert_eq!(Rc::strong_count(&resolver.bindings.constants), 1);
            assert!(resolver.bindings.locals.is_empty());
        }
        assert_eq!(resolver.bindings.constants.len(), count);
    }
}
