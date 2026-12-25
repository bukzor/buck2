/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is dual-licensed under either the MIT license found in the
 * LICENSE-MIT file in the root directory of this source tree or the Apache
 * License, Version 2.0 found in the LICENSE-APACHE file in the root directory
 * of this source tree. You may select, at your option, one of the
 * above-listed licenses.
 */

//! Volatile actions run again on every command, because each depends on the [`VolatileEpoch`] and
//! a new command starts a new one. What depends on their outputs is checked by DICE as usual, and
//! is not recomputed if they come out the same.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use allocative::Allocative;
use derive_more::Display;
use dice::DiceComputations;
use dice::DiceData;
use dice::DiceTransactionUpdater;
use dice::EqualityBehavior;
use dice::InjectedKey;
use dice::PagableValueSerialize;
use dice::ValueSerialize;
use dupe::Dupe;
use pagable::Pagable;
use pagable::pagable_typetag;

#[derive(Clone, Dupe, Display, Debug, Eq, Hash, PartialEq, Allocative, Pagable)]
#[display("{:?}", self)]
#[pagable_typetag(dice::DiceKeyDyn)]
struct VolatileEpochKey;

impl InjectedKey for VolatileEpochKey {
    type Value = u64;

    fn equality_behavior() -> EqualityBehavior<Self::Value> {
        EqualityBehavior::Compare(|x, y| x == y)
    }

    fn value_serialize() -> impl ValueSerialize<Value = Self::Value> {
        PagableValueSerialize::<Self::Value>::new()
    }
}

/// The current epoch, kept outside DICE because whether to start another depends on what ran.
#[derive(Default)]
struct VolatileEpoch {
    current: AtomicU64,
    /// Whether a volatile action has run in the current epoch. Until one has, a new epoch would
    /// rerun nothing, and would only cost commands the DICE state they could have shared.
    used: AtomicBool,
}

pub trait InitVolatileEpoch {
    fn init_volatile_epoch(&mut self);
}

impl InitVolatileEpoch for DiceData {
    fn init_volatile_epoch(&mut self) {
        self.set(VolatileEpoch::default());
    }
}

pub trait SetVolatileEpoch {
    /// Injects the epoch for a command that is starting.
    ///
    /// A command that overlaps others stays in their epoch, and shares the volatile actions that
    /// they ran. With an epoch of its own it would have a different state, and so would have to
    /// wait for them, or fail if one of them is waiting for it (a nested invocation).
    fn set_volatile_epoch(&mut self, others_running: bool) -> buck2_error::Result<()>;
}

impl SetVolatileEpoch for DiceTransactionUpdater {
    fn set_volatile_epoch(&mut self, others_running: bool) -> buck2_error::Result<()> {
        let epoch = epoch(self.global_data());
        if !others_running && epoch.used.swap(false, Ordering::Relaxed) {
            epoch.current.fetch_add(1, Ordering::Relaxed);
        }
        let current = epoch.current.load(Ordering::Relaxed);
        Ok(self.changed_to(vec![(VolatileEpochKey, current)])?)
    }
}

/// Makes the current computation run again in the next epoch. Call it before doing the work.
pub(crate) async fn depend_on_volatile_epoch(
    ctx: &mut DiceComputations<'_>,
) -> buck2_error::Result<()> {
    epoch(ctx.global_data()).used.store(true, Ordering::Relaxed);
    ctx.compute(&VolatileEpochKey).await?;
    Ok(())
}

fn epoch(data: &DiceData) -> &VolatileEpoch {
    data.get::<VolatileEpoch>()
        .expect("volatile epoch should be set when DICE is configured")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dice::BranchId;
    use dice::DetectCycles;
    use dice::Dice;
    use dice::DiceDataBuilder;
    use dice::DiceTransaction;

    use super::*;

    async fn start_command(
        dice: &Arc<Dice>,
        root: BranchId,
        others_running: bool,
    ) -> buck2_error::Result<DiceTransaction> {
        let mut updater = dice.updater(root);
        updater.set_volatile_epoch(others_running)?;
        Ok(updater.commit().await)
    }

    #[tokio::test]
    async fn state_changes_only_for_a_lone_command_after_a_use() -> buck2_error::Result<()> {
        let mut data = DiceData::new();
        data.init_volatile_epoch();
        let dice = DiceDataBuilder::from(data).build(DetectCycles::Enabled);
        let root = dice.new_root().await;

        let unused = start_command(&dice, root, false).await?.version();
        let ctx = start_command(&dice, root, false).await?;
        assert_eq!(ctx.version(), unused);

        depend_on_volatile_epoch(&mut ctx.ctx()).await?;
        let overlapping = start_command(&dice, root, true).await?.version();
        assert_eq!(overlapping, unused);

        let next = start_command(&dice, root, false).await?.version();
        assert_ne!(next, unused);
        let retried = start_command(&dice, root, false).await?.version();
        assert_eq!(retried, next);
        Ok(())
    }
}
