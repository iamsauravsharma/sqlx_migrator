use super::*;

// ── Plan generation tests: apply ─────────────────────────────────────────────

/// A simple chain A → B → C is applied in order: A, then B, then C.
#[test]
fn linear_dependency_chain_applies_in_order() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(B), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "b", "c"]);
}

/// Planning with no migrations added returns a `PlanError` with a clear
/// message, not an empty plan.
#[test]
fn apply_all_with_no_migrations_is_error() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    let _: Vec<Box<dyn Migration<Sqlite>>> = vec_box!(A, B);
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!());
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: no migrations are added to the migration list".to_string())
    );
}

/// Adding two migrations with the same (app, name) but different definitions
/// (such as different parents) returns `Error::InconsistentMigration`, so
/// mistakes are caught early.
#[test]
fn inconsistent_duplicate_migration_name_is_error() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(), vec_box!());
    // D has the same name "b" as B but different parents, so it's inconsistent.
    struct D;
    migration!(D, "b", vec_box!(C), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("inconsistent migration found for test - b".to_string())
    );
}

/// A parent loop (A depends on B, B depends on A) fails with a deadlock error,
/// since no order works.
#[test]
fn circular_parent_dependency_deadlocks() {
    struct A;
    migration!(A, "a", vec_box!(B), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// Two migrations that replace each other (A replaces B, B replaces A) return a
/// "two migrations replace each other" error.
#[test]
fn replaces_interrelated_test() {
    // macro arg order: parents, replaces, run_before
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(B), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(), vec_box!(A), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: two migrations replace each other".to_string())
    );
}

/// Two migrations that must each run before the other deadlock.
#[test]
fn run_before_interrelated_test() {
    // macro arg order: parents, replaces, run_before
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!(B));
    struct B;
    migration!(B, "b", vec_box!(), vec_box!(), vec_box!(A));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// A migration that is its own parent can never be ordered, and fails with a
/// deadlock error.
#[test]
fn self_referencing_parent_deadlocks() {
    struct A;
    migration!(A, "a", vec_box!(A), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(B), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// A migration that replaces itself makes a replace loop and fails.
#[test]
fn replaces_depend_on_itself() {
    // macro arg order: parents, replaces, run_before
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(A), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(), vec_box!(B), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: two migrations replace each other".to_string())
    );
}

/// A migration that must run before itself deadlocks and fails.
#[test]
fn run_before_depend_on_itself() {
    // macro arg order: parents, replaces, run_before
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!(A));
    struct B;
    migration!(B, "b", vec_box!(), vec_box!(), vec_box!(B));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// C replaces B (which depends on A), and D replaces C. B and C are skipped, so
/// the plan is just A and D.
#[test]
fn replaced_migrations_skipped_in_plan() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D replaces C (and so B too)
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D)).unwrap();
    // D replaces B and C, so only A and D remain.
    assert_eq!(plan_names(&plan), vec!["a", "d"]);
}

/// `apply_name` for a replacing migration includes the parents of every
/// migration it replaces, directly or not.
///
/// D replaces C, C replaces B, and B depends on A. The apply-all plan is [A,
/// D]. `apply_name("test", "d")` still includes A, even though D has no parents
/// of its own, because D takes over B's parent A through the replace chain.
#[test]
fn apply_name_for_replacer_includes_transitive_replace_parents() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D replaces C (and so B too)
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());

    let mut migrator = TestMigrator::default();
    migrator.add_migrations(vec_box!(A, B, C, D)).unwrap();

    let plan = apply_plan(&migrator, &Plan::apply_name("test", Some("d"))).unwrap();
    // A is included: D needs it through the replace chain (B→C→D).
    assert_eq!(plan_names(&plan), vec!["a", "d"]);
}

/// `revert_name` for a migration includes any applied migration that depends on
/// it through a replace chain.
///
/// D replaces C, C replaces B, and B depends on A. All are applied. D was
/// applied after A, since it took over B's parent, so `revert_name("test",
/// "a")` reverts D before A.
#[test]
fn revert_name_for_parent_includes_transitive_replace_dependents() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D replaces C (and so B too)
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());

    let mut migrator = TestMigrator::default();
    migrator.add_migrations(vec_box!(A, B, C, D)).unwrap();
    // A and D are applied (D replaced B and C).
    migrator.add_applied_migrations(vec_box!(A, D));

    let plan = apply_plan(&migrator, &Plan::revert_name("test", Some("a"))).unwrap();
    // D is reverted before A, since D depends on A through the replace chain.
    assert_eq!(plan_names(&plan), vec!["d", "a"]);
}

/// When C has `run_before(B)`, the order is A (B's parent), D (must run before
/// C), C (must run before B), then B.
///
/// So C runs before B even though C comes after B in the migration list.
#[test]
fn run_before_ordering_is_respected() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C must run before B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(), vec_box!(B));
    // D must run before C
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(), vec_box!(C));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "d", "c", "b"]);
}

/// Two migrations (C and D) can't replace the same migration (B). Only one
/// migration may replace another.
#[test]
fn migration_replaced_by_multiple_migrations_is_error() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D also replaces B, which is a conflict
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(B), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: migration test:b replaced multiple times".to_string())
    );
}

/// C replaces B, and D has `run_before(B)`. Since C replaces B, D must run
/// before C instead. Plan: A, D, C.
#[test]
fn replaced_migration_run_before_transfers_to_replacer() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D must run before B, which C replaces
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(), vec_box!(B));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "d", "c"]);
}

/// C replaces B (B's parent is A), D replaces C, and E has `run_before(C)`.
/// Since D replaces C, E must run before D. Plan: A, E, D.
#[test]
fn chained_replacer_inherits_run_before_constraint() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());
    struct E;
    migration!(E, "e", vec_box!(), vec_box!(), vec_box!(C));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D, E)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "e", "d"]);
}

/// Like `chained_replacer_inherits_run_before_constraint`, but E has
/// `run_before(D)` instead of `run_before(C)`. D replaces C, which replaces B
/// (B's parent is A). E must come before D. Plan: A, E, D.
#[test]
fn run_before_on_final_replacer_is_respected() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());
    struct E;
    migration!(E, "e", vec_box!(), vec_box!(), vec_box!(D));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D, E)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "e", "d"]);
}

/// D replaces both C and E, and E has `run_before(C)`. Since D replaces both,
/// only A and D are in the plan.
#[test]
fn replacer_absorbing_all_run_before_parties_collapses_plan() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D replaces both C and E
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C, E), vec_box!());
    struct E;
    migration!(E, "e", vec_box!(), vec_box!(), vec_box!(C));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D, E)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "d"]);
}

/// D replaces C and also has `run_before(C)`. That can't be satisfied, so it
/// deadlocks.
#[test]
fn replacer_with_run_before_on_replaced_deadlocks() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D replaces C and must also run before C, which is impossible
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!(C));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// D replaces C and E, and E replaces D and has `run_before(C)`. D and E
/// replace each other, which is caught.
#[test]
fn mutual_replacers_with_run_before_is_error() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C, E), vec_box!());
    // E replaces D and has run_before(C), so D and E replace each other
    struct E;
    migration!(E, "e", vec_box!(), vec_box!(D), vec_box!(C));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D, E));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: two migrations replace each other".to_string())
    );
}

/// C replaces B and has `run_before(D)`, and D replaces C. C must run before D,
/// but D replaces C, so it deadlocks.
#[test]
fn replaced_run_before_its_replacer_deadlocks() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B and declares `run_before(D)`
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!(D));
    // D replaces C, which causes the deadlock
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B, C, D));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// B has parent A and also `run_before(A)`. B must come both after and before
/// A, which is impossible, so it deadlocks.
#[test]
fn parent_and_run_before_same_migration_deadlocks() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    // B has A as parent, but also declares `run_before(A)`.
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!(A));
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: reached deadlock stage during plan generation".to_string())
    );
}

/// If the database has B applied but not its parent A, the planner reports an
/// error instead of a wrong plan.
#[test]
fn child_applied_without_parent_is_error() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    // Mark B as applied without A, like a broken migration table.
    migrator.add_applied_migrations(vec_box!(B));
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, B));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some(
            "plan error: child migration test:b applied before its parent migration test:a"
                .to_string()
        )
    );
}

/// When A and D are applied, and D replaces B through C, `apply_all` gives an
/// empty plan since everything is up to date.
#[test]
fn transitive_replacer_fully_applied_gives_empty_plan() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    // C replaces B
    struct C;
    migration!(C, "c", vec_box!(), vec_box!(B), vec_box!());
    // D replaces C (and so B too)
    struct D;
    migration!(D, "d", vec_box!(), vec_box!(C), vec_box!());
    let mut migrator = TestMigrator::default();
    // A and D are already applied, so there's nothing left to do.
    migrator.add_applied_migrations(vec_box!(A, D));
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(D, C, B, A)).unwrap();
    assert!(plan.is_empty(), "all migrations already applied via squash");
}

/// When parents and replaces are given as virtual (tuple) migrations, the
/// planner matches them to the real migrations. C replaces B (B depends on A),
/// and D replaces C. Only A and D remain.
#[test]
fn virtual_references_in_replace_chain_resolves() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(
        B,
        "b",
        vec_box!((A.app(), A.name())),
        vec_box!(),
        vec_box!()
    );
    struct C;
    migration!(
        C,
        "c",
        vec_box!(),
        vec_box!((B.app(), B.name())),
        vec_box!()
    );
    struct D;
    migration!(
        D,
        "d",
        vec_box!(),
        vec_box!((C.app(), C.name())),
        vec_box!()
    );
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(B, C, D, A)).unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "d"]);
}

/// A virtual (tuple) migration that no real migration replaces causes a
/// `PlanError`, since there is nothing to run.
#[test]
fn unreplaced_virtual_migration_is_error() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    // ("test", "b") is only a placeholder; nothing real replaces it.
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, ("test", "b")));
    assert_eq!(
        plan.err().map(|e| e.to_string()),
        Some("plan error: virtual migration which is not replaced is present".to_string())
    );
}

/// A virtual placeholder can appear in the migration list more than once; the
/// copies are merged. Once the real migration B is added, the plan is A then B.
#[test]
fn virtual_migration_with_concrete_replacement_resolves() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    struct B;
    migration!(B, "b", vec_box!(A), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    // The virtual ("test", "b") appears twice, and B is the real migration for
    // it.
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(A, ("test", "b"), B, ("test", "b")))
        .unwrap();
    assert_eq!(plan_names(&plan), vec!["a", "b"]);
}

/// When B's parent is given as a virtual (tuple) reference instead of a struct,
/// A still comes before B.
#[test]
fn virtual_parent_reference_resolves_dependency_order() {
    struct A;
    migration!(A, "a", vec_box!(), vec_box!(), vec_box!());
    // B points to A through a virtual (tuple) parent.
    struct B;
    migration!(B, "b", vec_box!(("test", "a")), vec_box!(), vec_box!());
    let mut migrator = TestMigrator::default();
    let plan = generate_apply_all_plan(&mut migrator, vec_box!(B, A)).unwrap();
    // A comes before B whatever order they were added in.
    assert_eq!(plan.len(), 2, "plan must contain both migrations");
    let names = plan_names(&plan);
    let pos_a = names.iter().position(|&n| n == "a").unwrap();
    let pos_b = names.iter().position(|&n| n == "b").unwrap();
    assert!(pos_a < pos_b, "A must precede B: {names:?}");
}
