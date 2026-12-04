//! 確保の役割の区別、診断履歴の復元、連鎖の候補数と仕事量を検証する。
use super::*;

thread_local! {
    pub(super) static SET_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static HISTORY_SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::check::arena::lifetimes) static TRACE_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::check::arena::lifetimes) static SIGNATURE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::check::arena::lifetimes) static EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::check::arena::lifetimes) static GROUP_COMPARES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::check::arena::lifetimes) static APPLY_OBJECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::check::arena::lifetimes) static APPLY_ENDPOINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn loc(line: usize) -> Location {
    Location { line, column: 1 }
}
fn endpoint(id: usize) -> Endpoint {
    Endpoint {
        object: Object::Allocation(id, 0),
        path: vec![],
        limited: false,
    }
}
fn pair() -> Summary {
    let mut summary = Summary::default();
    for id in [1, 2] {
        summary
            .objects
            .insert(endpoint(id).object, ObjectInfo { ty: Type::Bool });
        summary.allocations.insert(
            endpoint(id).object,
            accumulation::Trace::allocation(loc(10 - id)),
        );
        summary
            .returned
            .entry(vec![])
            .or_default()
            .insert(endpoint(id));
    }
    summary
}

#[test]
fn equal_roles_share_candidates_but_preserve_distinct_diagnostic_choices() {
    let original = pair();
    let mut compact = original.clone();
    compact.compact_allocations();
    assert_eq!(compact.objects.len(), 1);
    let group = compact.groups.values().next().unwrap();
    assert_eq!(group.first_trace().unwrap().origin(), loc(9));
    assert_eq!(group.minimum().unwrap().origin(), loc(8));
    assert_eq!(compact.expanded_allocations(), original);
}

#[test]
fn every_effect_path_limit_and_store_condition_keeps_candidates_distinct() {
    for case in 0..10 {
        let mut summary = pair();
        let mut second = endpoint(2);
        let store = StoreInfo {
            function: 0,
            location: loc(1),
            objection: false,
            nonnil: false,
        };
        match case {
            0 => {
                summary.kept.insert(second);
            }
            1 => {
                summary.current_arena.insert(second);
            }
            2 => {
                summary.returned.entry(vec![1]).or_default().insert(second);
            }
            3 => {
                summary.returned.get_mut(&vec![]).unwrap().remove(&second);
                second.limited = true;
                summary.returned.get_mut(&vec![]).unwrap().insert(second);
            }
            4 => {
                summary.returned.get_mut(&vec![]).unwrap().remove(&second);
                second.path = vec![0];
                summary.returned.get_mut(&vec![]).unwrap().insert(second);
            }
            5 => {
                summary
                    .stores
                    .entry(store)
                    .or_default()
                    .destinations
                    .insert(second);
            }
            6 => {
                summary
                    .stores
                    .entry(store)
                    .or_default()
                    .values
                    .insert(second);
            }
            7 => {
                summary
                    .stores
                    .entry(store)
                    .or_default()
                    .append_requirements
                    .insert(second);
            }
            8 => {
                summary
                    .stores
                    .entry(store)
                    .or_default()
                    .values
                    .insert(endpoint(1));
                summary
                    .stores
                    .entry(StoreInfo {
                        objection: true,
                        ..store
                    })
                    .or_default()
                    .values
                    .insert(second);
            }
            9 => {
                summary
                    .stores
                    .entry(store)
                    .or_default()
                    .values
                    .insert(endpoint(1));
                summary
                    .stores
                    .entry(StoreInfo {
                        nonnil: true,
                        ..store
                    })
                    .or_default()
                    .values
                    .insert(second);
            }
            _ => unreachable!(),
        }
        let original = summary.clone();
        summary.compact_allocations();
        assert_eq!(summary, original, "case {case}");
    }
}

fn invocation(id: usize, argument: Node, result: Node) -> Call {
    Call {
        id,
        arguments: vec![(Type::Bool.pointer(), vec![(vec![], argument)])],
        result: vec![(vec![], result)],
        receiver: None,
        captures: BTreeMap::new(),
        region: 0,
        location: loc(id + 2),
        notes: BTreeSet::new(),
        indirect: false,
        loop_region: None,
    }
}

#[test]
fn grouped_history_preserves_equal_origins_and_different_call_notes() {
    let trace = accumulation::Trace::allocation(loc(9));
    let mut call = invocation(0, 0, 0);
    call.location = loc(5);
    call.notes.insert(CallNote {
        location: loc(6),
        message: "first target".into(),
    });
    let a = trace.through(&call);
    call.notes = BTreeSet::from([CallNote {
        location: loc(7),
        message: "second target".into(),
    }]);
    let b = trace.through(&call);
    let group = Group::union(vec![
        Group::single(endpoint(2).object, Some(b.clone())),
        Group::single(endpoint(1).object, Some(a.clone())),
    ]);
    call.location = loc(2);
    call.notes.clear();
    let forwarded = group.through(&call);
    let expanded = forwarded.expand();
    for (id, trace) in [(1, a), (2, b)] {
        let expected = trace.through(&call);
        let actual = expanded[&endpoint(id).object].as_ref().unwrap();
        assert_eq!(
            format!("{:?}", actual.notes()),
            format!("{:?}", expected.notes())
        );
    }
    assert_eq!(
        format!("{:?}", forwarded.first_trace().unwrap().notes()),
        format!("{:?}", forwarded.minimum().unwrap().notes())
    );
}

fn chain(count: usize) -> BTreeMap<usize, Rc<Analysis>> {
    chain_calls(count, false)
}

fn chain_calls(count: usize, twice: bool) -> BTreeMap<usize, Rc<Analysis>> {
    let mut bodies = BTreeMap::new();
    for id in 0..count {
        let mut body = Analysis::new(&Scope::default());
        body.function_id = id;
        let cell = body.cell(0, loc(1), Type::Bool);
        body.objects.insert(cell, Object::Parameter(0, Type::Bool));
        let input = body.node();
        body.targets[input].insert(Reference::object(cell));
        let result = if id == 0 {
            input
        } else {
            let mut prior = body.node();
            body.direct_calls.push(invocation(id - 1, input, prior));
            if twice {
                let next = body.node();
                let mut call = invocation(id - 1, prior, next);
                call.location = loc(id + 3);
                body.direct_calls.push(call);
                prior = next;
            }
            let allocated = body.allocation(Some(0), loc(id + 10), Type::Bool);
            let fresh = body.node();
            body.targets[fresh].insert(Reference::object(allocated));
            let result = body.node();
            body.constraints.extend([
                Constraint::Copy(result, prior),
                Constraint::Copy(result, fresh),
            ]);
            result
        };
        body.returned.insert(vec![], result);
        bodies.insert(id, Rc::new(body));
    }
    bodies
}

#[test]
fn fixed_effect_chains_keep_bounded_candidates_and_linear_construction_work() {
    for twice in [false, true] {
        let calls_per_function = if twice { 2 } else { 1 };
        for n in [32, 64, 128] {
            TRACE_STEPS.set(0);
            SIGNATURE_VISITS.set(0);
            EXPANSIONS.set(0);
            GROUP_COMPARES.set(0);
            let inferred =
                super::super::infer_checked(chain_calls(n, twice), true, BTreeMap::new()).unwrap();
            assert_eq!(inferred.evaluations, n);
            for summary in inferred.summaries.values() {
                assert!(summary.objects.len() <= 3);
                assert!(summary.returned.values().map(BTreeSet::len).sum::<usize>() <= 3);
            }
            assert!(
                inferred
                    .checked
                    .values()
                    .map(|a| a.targets.len())
                    .sum::<usize>()
                    <= 30 * calls_per_function * n
            );
            assert!(
                inferred
                    .checked
                    .values()
                    .map(|a| a.constraints.len())
                    .sum::<usize>()
                    <= 20 * calls_per_function * n
            );
            assert!(
                TRACE_STEPS.get() <= 256 * calls_per_function * n,
                "trace steps {}",
                TRACE_STEPS.get()
            );
            assert!(
                SIGNATURE_VISITS.get() <= 12 * n,
                "signature visits {}",
                SIGNATURE_VISITS.get()
            );
            assert_eq!(EXPANSIONS.get(), 0);
            assert_eq!(GROUP_COMPARES.get(), 0);
        }
    }
}

#[test]
fn source_chains_bound_signature_application_and_trace_work_for_node_text_and_append() {
    for kind in ["node", "text", "append", "twice"] {
        let calls_per_function = if kind == "twice" { 2 } else { 1 };
        for n in [16, 32, 64] {
            TRACE_STEPS.set(0);
            SIGNATURE_VISITS.set(0);
            EXPANSIONS.set(0);
            APPLY_OBJECTS.set(0);
            APPLY_ENDPOINTS.set(0);
            GROUP_COMPARES.set(0);
            let node = kind == "node";
            let ty = if node { "mut Item" } else { "text" };
            let mut source = String::from("struct Item { value: i32 }\n");
            source.push_str(&format!("fn a0(p: {ty}) -> {ty} {{ return p }}\n"));
            for i in 1..n {
                let result = match kind {
                    "node" => "return ifexpr r.value > 0 { r } else { new Item { value: 1 } }",
                    "text" | "twice" => "return ifexpr len r > 0 { r } else { textbuf \"x\" }",
                    "append" => "var result = r\nresult <- \"x\"\nreturn result",
                    _ => unreachable!(),
                };
                source.push_str(&format!(
                    "fn a{i}(p: {ty}) -> {ty} {{\nfix r = a{}(p)\n{result}\n}}\n",
                    i - 1
                ));
            }
            if kind == "twice" {
                for i in 1..n {
                    source = source.replace(
                        &format!("fix r = a{}(p)", i - 1),
                        &format!("fix first = a{}(p)\nfix r = a{}(first)", i - 1, i - 1),
                    );
                }
            }
            let input = if node {
                "new Item { value: 0 }"
            } else {
                "textbuf \"x\""
            };
            source.push_str(&format!(
                "fn main() -> u8 {{\nfix result = a{}({input})\nreturn 0\n}}",
                n - 1
            ));
            crate::check_source(source.as_bytes(), crate::ArithmeticMode::default()).unwrap();
            assert_eq!(EXPANSIONS.get(), 0, "{kind} {n}");
            assert_eq!(GROUP_COMPARES.get(), 0, "{kind} {n}");
            assert!(
                APPLY_OBJECTS.get() <= 4 * calls_per_function * n,
                "{kind} {n}: {} objects",
                APPLY_OBJECTS.get()
            );
            assert!(
                APPLY_ENDPOINTS.get() <= 6 * calls_per_function * n,
                "{kind} {n}: {} endpoints",
                APPLY_ENDPOINTS.get()
            );
            assert!(
                SIGNATURE_VISITS.get() <= 12 * n,
                "{kind} {n}: {} signature visits",
                SIGNATURE_VISITS.get()
            );
            assert!(
                TRACE_STEPS.get() <= 12 * calls_per_function * n,
                "{kind} {n}: {} trace steps",
                TRACE_STEPS.get()
            );
        }
    }
}

#[test]
fn overlapping_callees_align_shared_candidates_before_combining_effects() {
    let inferred = super::super::infer_checked(chain(8), true, BTreeMap::new()).unwrap();
    let mut caller = Analysis::new(&Scope::default());
    caller.function_id = 9;
    let cell = caller.allocation(Some(0), loc(40), Type::Bool);
    let argument = caller.node();
    caller.targets[argument].insert(Reference::object(cell));
    for (path, callee) in [(0, 7), (1, 4)] {
        let result = caller.node();
        let mut call = invocation(callee, argument, result);
        call.location = loc(50 + path);
        caller.direct_calls.push(call);
        caller.returned.insert(vec![path], result);
    }
    let mut expected = caller
        .with_summaries(&inferred.summaries)
        .unwrap()
        .summary();
    let mut actual = caller
        .resolve_summaries(&inferred.summaries)
        .unwrap()
        .summary();
    actual = actual.expanded_allocations();
    let traces = |summary: &Summary| {
        summary
            .allocations
            .iter()
            .map(|(o, t)| (*o, (t.origin(), format!("{:?}", t.notes()))))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(traces(&actual), traces(&expected));
    actual.allocations.clear();
    expected.allocations.clear();
    assert_eq!(actual, expected);
}

#[test]
fn shared_sets_preserve_union_intersection_difference_and_last_diagnostic() {
    let mut context = Context::default();
    let make = |mask: usize, offset: usize, context: &mut Context| {
        (0..5)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|bit| {
                context.single(
                    endpoint(bit + 1).object,
                    Some(accumulation::Trace::allocation(loc(offset + bit))),
                )
            })
            .collect::<Vec<_>>()
            .into_iter()
            .reduce(|a, b| context.union(a, b))
            .unwrap()
    };
    for a in 1..32 {
        for b in 1..32 {
            let left = make(a, 10, &mut context);
            let right = make(b, 20, &mut context);
            let mut expected = left.expand();
            expected.extend(right.expand());
            let union = context.union(left.clone(), right.clone());
            let origins = |map: BTreeMap<Object, Option<accumulation::Trace>>| {
                map.into_iter()
                    .map(|(o, t)| (o, t.unwrap().origin()))
                    .collect::<BTreeMap<_, _>>()
            };
            assert_eq!(origins(union.expand()), origins(expected));
            for intersection in [false, true] {
                let actual = context
                    .select(&left, &right.0.members, intersection)
                    .map(|g| g.expand())
                    .unwrap_or_default();
                let expected = left
                    .expand()
                    .into_iter()
                    .filter(|(o, _)| right.expand().contains_key(o) == intersection)
                    .collect();
                assert_eq!(origins(actual), origins(expected), "{a} {b} {intersection}");
            }
        }
    }
}

#[test]
fn helper_and_braided_source_chains_bound_shared_set_and_history_work() {
    for kind in ["helper", "braid"] {
        let mut previous = None;
        for n in [16, 32, 64, 128] {
            SET_VISITS.set(0);
            HISTORY_SPLITS.set(0);
            TRACE_STEPS.set(0);
            SIGNATURE_VISITS.set(0);
            EXPANSIONS.set(0);
            APPLY_OBJECTS.set(0);
            APPLY_ENDPOINTS.set(0);
            let mut source = String::from(
                "fn g(t: text) -> text { return t }\nfn a0(t: text) -> text { return t }\nfn b0(t: text) -> text { return t }\n",
            );
            for i in 1..n {
                let pairs = if kind == "helper" {
                    vec![("a", "g".to_string())]
                } else {
                    vec![("a", format!("b{}", i - 1)), ("b", format!("a{}", i - 1))]
                };
                for (name, other) in pairs {
                    source.push_str(&format!("fn {name}{i}(t: text) -> text {{\nfix r = {name}{}(t)\nfix s = {other}(r)\nreturn ifexpr len s > 1 {{ s }} else {{ textbuf \"y\" }}\n}}\n", i - 1));
                }
            }
            source.push_str(&format!(
                "fn main() -> u8 {{\nfix result = a{}(textbuf \"x\")\nreturn 0\n}}",
                n - 1
            ));
            crate::check_source(source.as_bytes(), crate::ArithmeticMode::default()).unwrap();
            assert_eq!(EXPANSIONS.get(), 0, "{kind} {n}");
            assert!(
                APPLY_OBJECTS.get() <= 24 * n,
                "{kind} {n}: objects {}",
                APPLY_OBJECTS.get()
            );
            assert!(
                APPLY_ENDPOINTS.get() <= 32 * n,
                "{kind} {n}: endpoints {}",
                APPLY_ENDPOINTS.get()
            );
            assert!(
                SIGNATURE_VISITS.get() <= 32 * n,
                "{kind} {n}: signatures {}",
                SIGNATURE_VISITS.get()
            );
            // 集合の木は元IDの128ビットで分岐し、深さは入力規模によらず128以下。
            assert!(
                SET_VISITS.get() <= 2048 * n,
                "{kind} {n}: set visits {}",
                SET_VISITS.get()
            );
            assert!(
                HISTORY_SPLITS.get() <= 512 * n,
                "{kind} {n}: splits {}",
                HISTORY_SPLITS.get()
            );
            assert!(
                TRACE_STEPS.get() <= 2048 * n,
                "{kind} {n}: traces {}",
                TRACE_STEPS.get()
            );
            let work = [
                APPLY_OBJECTS.get(),
                APPLY_ENDPOINTS.get(),
                SIGNATURE_VISITS.get(),
                SET_VISITS.get(),
                HISTORY_SPLITS.get(),
            ];
            if let Some(before) = previous {
                for (now, old) in work.into_iter().zip(before) {
                    assert!(
                        now <= 3 * old + 16,
                        "{kind} {n}: doubled input work {old} -> {now}"
                    );
                }
            }
            previous = Some(work);
        }
    }
}

#[test]
fn mixed_callees_keep_bounded_summaries_and_match_uncompressed_provenance() {
    for braid in [false, true] {
        for n in [16, 32, 64] {
            let count = if braid { 2 * n } else { n };
            let mut bodies = chain(count);
            let mut identity = (*bodies[&0]).clone();
            identity.function_id = if braid { 1 } else { count };
            bodies.insert(identity.function_id, Rc::new(identity));
            for id in (if braid { 2 } else { 1 })..count {
                let body = Rc::make_mut(bodies.get_mut(&id).unwrap());
                let first = &mut body.direct_calls[0];
                if braid {
                    first.id = (id / 2 - 1) * 2 + id % 2;
                }
                let prior = first.result[0].1;
                let mut second = first.clone();
                second.id = if braid { first.id ^ 1 } else { count };
                let next = body.node();
                second.arguments[0].1[0].1 = prior;
                second.result[0].1 = next;
                second.location = loc(id + 3);
                body.direct_calls.push(second);
                for constraint in &mut body.constraints {
                    if let Constraint::Copy(_, source) = constraint
                        && *source == prior
                    {
                        *source = next;
                    }
                }
            }
            TRACE_STEPS.set(0);
            SET_VISITS.set(0);
            HISTORY_SPLITS.set(0);
            EXPANSIONS.set(0);
            let inferred =
                super::super::infer_checked(bodies.clone(), true, BTreeMap::new()).unwrap();
            assert_eq!(inferred.evaluations, bodies.len());
            for summary in inferred.summaries.values() {
                assert!(summary.objects.len() <= 3);
                assert!(summary.returned.values().map(BTreeSet::len).sum::<usize>() <= 3);
            }
            assert!(
                inferred
                    .checked
                    .values()
                    .map(|a| a.targets.len())
                    .sum::<usize>()
                    <= 120 * n
            );
            assert!(
                inferred
                    .checked
                    .values()
                    .map(|a| a.constraints.len())
                    .sum::<usize>()
                    <= 80 * n
            );
            assert!(SET_VISITS.get() <= 2048 * n);
            assert!(HISTORY_SPLITS.get() <= 512 * n);
            assert!(TRACE_STEPS.get() <= 4096 * n);
            assert_eq!(EXPANSIONS.get(), 0);

            // 診断履歴を含む全候補を、圧縮しない既存の適用処理と照合する。
            let mut original = BTreeMap::new();
            for component in super::super::components::components(&bodies) {
                for id in component {
                    let expected = bodies[&id].with_summaries(&original).unwrap().summary();
                    let actual = inferred.summaries[&id].expanded_allocations();
                    assert_eq!(actual.objects, expected.objects);
                    assert_eq!(actual.returned, expected.returned);
                    assert_eq!(actual.stores, expected.stores);
                    assert_eq!(actual.kept, expected.kept);
                    assert_eq!(actual.current_arena, expected.current_arena);
                    assert_eq!(actual.notes, expected.notes);
                    let origins = |s: &Summary| {
                        s.allocations
                            .iter()
                            .map(|(o, t)| (*o, (t.origin(), format!("{:?}", t.notes()))))
                            .collect::<BTreeMap<_, _>>()
                    };
                    assert_eq!(
                        origins(&actual),
                        origins(&expected),
                        "braid={braid} n={n} id={id}"
                    );
                    original.insert(id, Rc::new(expected));
                }
            }
        }
    }
}
