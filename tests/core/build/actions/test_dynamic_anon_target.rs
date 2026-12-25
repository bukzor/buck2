/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is dual-licensed under either the MIT license found in the
 * LICENSE-MIT file in the root directory of this source tree or the Apache
 * License, Version 2.0 found in the LICENSE-APACHE file in the root directory
 * of this source tree. You may select, at your option, one of the
 * above-listed licenses.
 */

//! Dynamic actions that create anon targets, for what they find in the artifacts they read.

use std::path::Path;
use std::time::Duration;

use buck2_e2e::prelude::*;
use buck2_e2e::utils::filter_events;

#[buck_test]
async fn test_dynamic_anon_target(buck: &Buck) -> anyhow::Result<()> {
    let targets = [
        "//:artifact",
        "//:map",
        "//:nested_map",
        "//:old",
        "//:unused",
    ];
    let result = buck.build(&targets).await?;
    let report = result.build_report()?;
    for target in targets {
        let out = std::fs::read_to_string(report.output_for_target(target)?)?;
        assert_eq!(out, "one\ntwo\n", "{target}");
    }

    let made = filter_events(
        buck,
        &["Event", "data", "SpanEnd", "data", "ActionExecution"],
    )
    .await?
    .into_iter()
    .filter(|action| action["name"]["category"] == "make")
    .count();
    assert_eq!(made, 2, "The dynamic actions share the anon targets");
    Ok(())
}

#[buck_test]
async fn test_dynamic_anon_target_cycle(buck: &Buck) {
    let result = buck.build(&["//:cycle"]).await.expect_failure();
    result.assert_stderr_matches("Dependency cycle detected");
}

#[buck_test]
async fn test_dynamic_anon_target_fails(buck: &Buck) {
    for target in [
        "//:artifact_fails",
        "//:map_fails",
        "//:nested_map_fails",
        "//:old_fails",
        "//:unused_fails",
    ] {
        let result = buck.build(&[target]).await.expect_failure();
        result.assert_stderr_matches(&format!(
            "Error running dynamic analysis for `prelude{target}"
        ));
        result.assert_stderr_matches("this one cannot be made");
    }
}

/// Interrupts a build while its dynamic action waits for an anon target whose analysis never ends.
/// The next build has another configuration, so it can only start once the first is cancelled.
async fn test_interrupt(buck: &Buck, tmp_path: &Path, target: &str) -> anyhow::Result<()> {
    let marker = tmp_path.join("marker");
    let config = format!("test.marker={}", marker.display());
    let command = buck.build(&[target, "-c", &config, "--local-only"]).spawn();
    for _ in 0..300 {
        if marker.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(marker.exists(), "The dynamic action's input was never made");
    // Time for the dynamic action to run, and to start waiting.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let interrupted = command.interrupt().await;
    assert!(
        interrupted.is_err(),
        "The build finished without the anon target"
    );

    let next = tokio::time::timeout(Duration::from_secs(60), async {
        buck.build(&[target]).await
    });
    let result = next
        .await
        .expect("The interrupted build was not cancelled")?;
    let out = result.build_report()?.output_for_target(target)?;
    assert_eq!(std::fs::read_to_string(out)?, "slow\n");
    Ok(())
}

#[buck_test]
async fn test_dynamic_anon_target_interrupt(buck: &Buck, tmp_path: &Path) -> anyhow::Result<()> {
    test_interrupt(buck, tmp_path, "//:artifact_slow").await
}

#[buck_test]
async fn test_dynamic_anon_target_interrupt_map(
    buck: &Buck,
    tmp_path: &Path,
) -> anyhow::Result<()> {
    test_interrupt(buck, tmp_path, "//:map_slow").await
}

#[buck_test]
async fn test_dynamic_anon_target_interrupt_old(
    buck: &Buck,
    tmp_path: &Path,
) -> anyhow::Result<()> {
    test_interrupt(buck, tmp_path, "//:old_slow").await
}
