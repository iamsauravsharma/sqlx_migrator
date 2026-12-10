//! [`Plan`]: which migrations a run applies or reverts

#[derive(Debug, Default)]
pub(super) struct RevertPlan {
    pub(super) last_batch: bool,
}

#[derive(Debug)]
pub(super) enum PlanType {
    Apply,
    Revert(RevertPlan),
}

/// Says which migrations a run applies or reverts.
///
/// A [`Plan`] either applies or reverts. It can target all migrations, one app,
/// one migration, or a set number of migrations.
#[derive(Debug)]
pub struct Plan {
    pub(super) kind: PlanType,
    pub(super) app_migration: Option<(String, Option<String>)>,
    pub(super) count: Option<usize>,
    pub(super) fake: bool,
    pub(super) grouped: bool,
}

impl Plan {
    fn new(
        kind: PlanType,
        app_migration: Option<(String, Option<String>)>,
        count: Option<usize>,
    ) -> Self {
        Self {
            kind,
            app_migration,
            count,
            fake: false,
            grouped: false,
        }
    }

    /// Makes this a fake plan.
    ///
    /// A fake plan only updates the migration table, marking migrations as
    /// applied or reverted. It doesn't run their operations. This is useful
    /// when the database already has the changes, for example when they were
    /// made by hand.
    ///
    /// Default: `false`, so operations run as normal.
    #[must_use]
    pub fn fake(mut self, fake: bool) -> Self {
        self.fake = fake;
        self
    }

    /// Runs the whole plan in one transaction, so either every migration runs
    /// or none do.
    ///
    /// Every migration in the plan must be atomic. If one isn't, the plan fails
    /// before anything runs. Some databases, such as MySQL, save schema changes
    /// right away, so a rollback can't undo them. If the lock strategy already
    /// runs the plan in one transaction, this does nothing.
    ///
    /// Default: `false`, so each atomic migration runs in its own transaction.
    #[must_use]
    pub fn grouped(mut self, grouped: bool) -> Self {
        self.grouped = grouped;
        self
    }

    /// Plan that applies all migrations.
    #[must_use]
    pub fn apply_all() -> Self {
        Self::new(PlanType::Apply, None, None)
    }

    /// Plan that applies one migration of `app`, plus the migrations it needs
    /// first. With no `name`, it applies every migration of the app
    #[must_use]
    pub fn apply_name(app: &str, name: Option<&str>) -> Self {
        Self::new(
            PlanType::Apply,
            Some((app.to_string(), name.map(ToString::to_string))),
            None,
        )
    }

    /// Plan that applies the next `count` migrations.
    #[must_use]
    pub fn apply_count(count: usize) -> Self {
        Self::new(PlanType::Apply, None, Some(count))
    }

    /// Plan that reverts all migrations.
    #[must_use]
    pub fn revert_all() -> Self {
        Self::new(PlanType::Revert(RevertPlan::default()), None, None)
    }

    /// Plan that reverts one migration of `app`, plus the migrations that
    /// depend on it. With no `name`, it reverts every migration of the app
    #[must_use]
    pub fn revert_name(app: &str, name: Option<&str>) -> Self {
        Self::new(
            PlanType::Revert(RevertPlan::default()),
            Some((app.to_string(), name.map(ToString::to_string))),
            None,
        )
    }

    /// Plan that reverts the last `count` migrations.
    #[must_use]
    pub fn revert_count(count: usize) -> Self {
        Self::new(PlanType::Revert(RevertPlan::default()), None, Some(count))
    }

    /// Plan that reverts the migrations applied by the last run (the ones
    /// with the highest batch number)
    #[must_use]
    pub fn revert_last_batch() -> Self {
        let plan_type = PlanType::Revert(RevertPlan { last_batch: true });
        Self::new(plan_type, None, None)
    }
}
