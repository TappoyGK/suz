use super::{Kind, Location, Origin, Origins};

#[test]
fn scoped_names_restore_known_unknown_and_absent_bindings_after_early_return() {
    let mut names = Origins::default();
    let outer = Origin {
        location: Location { line: 1, column: 1 },
        kind: Kind::Parameter,
        rank: 2,
    };
    let inner = Origin {
        location: Location { line: 2, column: 1 },
        kind: Kind::Allocation,
        rank: 1,
    };
    names.insert("known", Some(outer));
    names.insert("unknown", None);
    let checkpoint = names.undo.len();
    let result = names.scoped(|names| {
        names.insert("known", None);
        names.insert("unknown", Some(inner));
        names.insert("new", Some(inner));
        names.scoped(|names| {
            names.insert("known", Some(inner));
            names.insert("new", None);
            Some(inner)
        })?;
        assert!(names.values["known"].is_none());
        assert_eq!(names.values["new"].unwrap().location, inner.location);
        Some(inner)
    });
    assert_eq!(result.unwrap().location, inner.location);
    assert_eq!(names.values["known"].unwrap().location, outer.location);
    assert!(names.values["unknown"].is_none());
    assert!(!names.values.contains_key("new"));
    assert_eq!(names.undo.len(), checkpoint);
    names.scoped(|names| {
        names.insert("new", None);
        None
    });
    assert!(!names.values.contains_key("new"));
    assert_eq!(names.undo.len(), checkpoint);
}
