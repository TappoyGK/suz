use super::Structs;
use crate::ast::{IntegerType, Location, StructDeclaration, StructField, Type};

#[test]
fn struct_property_queries_scale_linearly_with_nesting_depth() {
    const DEPTH: usize = 24;
    let loc = Location { line: 1, column: 1 };
    let mut decls = Vec::with_capacity(DEPTH + 1);
    decls.push(StructDeclaration {
        location: loc,
        name: "Nd0".into(),
        type_parameters: Vec::new(),
        needs: Vec::new(),
        fields: vec![StructField {
            location: loc,
            name: "x".into(),
            ty: Type::Integer(IntegerType::I32),
        }],
        symbolic: false,
        application: None,
        external: None,
        sealed: None,
        start: 0,
        end: 0,
    });
    for level in 1..=DEPTH {
        decls.push(StructDeclaration {
            location: loc,
            name: format!("Nd{level}"),
            type_parameters: Vec::new(),
            needs: Vec::new(),
            fields: vec![
                StructField {
                    location: loc,
                    name: "a".into(),
                    ty: Type::Struct(level - 1),
                },
                StructField {
                    location: loc,
                    name: "b".into(),
                    ty: Type::Struct(level - 1),
                },
            ],
            symbolic: false,
            application: None,
            external: None,
            sealed: None,
            start: 0,
            end: 0,
        });
    }
    let structs = Structs::from(decls);
    let root = Type::Struct(DEPTH);
    type Query = fn(&Structs, Type) -> bool;
    let queries: [(&str, Query); 6] = [
        (
            "contains_array_reference",
            Structs::contains_array_reference,
        ),
        ("contains_pointer", Structs::contains_pointer),
        (
            "contains_arena_references",
            Structs::contains_arena_references,
        ),
        ("contains_function", Structs::contains_function),
        (
            "contains_arena_mutable_or_pointer",
            Structs::contains_arena_mutable_or_pointer,
        ),
        ("contains_c_type", Structs::contains_c_type),
    ];
    for (name, query) in queries {
        structs.property_cache_misses.set(0);
        assert!(
            !query(&structs, root),
            "{name} should be false for Nd{DEPTH}"
        );
        assert_eq!(
            structs.property_cache_misses.get(),
            DEPTH + 1,
            "{name} must visit each struct declaration once"
        );
        // 2 回目の呼び出しはキャッシュヒットで探索回数が増えない。
        assert!(!query(&structs, root));
        assert_eq!(structs.property_cache_misses.get(), DEPTH + 1);
    }
    structs.property_cache_misses.set(0);
    assert_eq!(structs.minimum_size(root), 4u64 << DEPTH);
    assert_eq!(structs.property_cache_misses.get(), DEPTH + 1);
    assert_eq!(structs.minimum_size(root), 4u64 << DEPTH);
    assert_eq!(structs.property_cache_misses.get(), DEPTH + 1);
}
