/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is dual-licensed under either the MIT license found in the
 * LICENSE-MIT file in the root directory of this source tree or the Apache
 * License, Version 2.0 found in the LICENSE-APACHE file in the root directory
 * of this source tree. You may select, at your option, one of the
 * above-listed licenses.
 */

use std::fs;
use std::time::Duration;

use anyhow::Context;
use buck2_e2e::prelude::*;
use tokio::net::TcpListener;
use tokio::time::timeout;

/// Sets what the volatile actions copy to their output, in a file that Buck2 does not track.
fn set_untracked_value(buck: &Buck, value: &str) -> anyhow::Result<()> {
    fs::create_dir_all(buck.cwd().join("ignored"))?;
    fs::write(buck.cwd().join("ignored/value"), value)?;
    Ok(())
}

/// The actions that ran since the last call.
fn take_ran(buck: &Buck) -> anyhow::Result<Vec<String>> {
    let path = buck.cwd().join("ignored/ran");
    let ran = fs::read_to_string(&path)?;
    fs::write(&path, "")?;
    Ok(ran.lines().map(str::to_owned).collect())
}

async fn check_reruns(buck: &Buck, target: &str) -> anyhow::Result<()> {
    set_untracked_value(buck, "1")?;
    buck.build(&[target]).await?;
    assert_eq!(take_ran(buck)?, ["probe", "copy"]);

    // The output of the volatile action is the same, so nothing else runs.
    buck.build(&[target]).await?;
    assert_eq!(take_ran(buck)?, ["probe"]);

    set_untracked_value(buck, "2")?;
    let result = buck.build(&[target]).await?;
    assert_eq!(take_ran(buck)?, ["probe", "copy"]);
    let output = result.build_report()?.output_for_target(target)?;
    assert_eq!(fs::read_to_string(output)?, "2");
    Ok(())
}

#[buck_test]
async fn test_reruns_on_every_command(buck: &Buck) -> anyhow::Result<()> {
    check_reruns(buck, "root//:copy").await
}

#[buck_test]
async fn test_is_not_served_by_dep_file_cache(buck: &Buck) -> anyhow::Result<()> {
    check_reruns(buck, "root//:copy_of_probe_with_dep_file").await
}

/// The nested command joins the one it runs in, and what that one already ran does not run again.
#[buck_test(allow_soft_errors = true)]
async fn test_nested_command_shares_run(buck: &Buck) -> anyhow::Result<()> {
    let buck2_path = format!("test.buck2_path={}", buck.executable().display());
    for value in ["1", "2"] {
        set_untracked_value(buck, value)?;
        buck.build(&["root//:nested", "-c", &buck2_path])
            .env("SANDCASTLE_ID", "")
            .await?;
        assert_eq!(take_ran(buck)?, ["probe", "copy"]);
    }
    Ok(())
}

/// A command that starts while another is running does not wait for it, and shares its run.
#[buck_test]
async fn test_overlapping_commands_share_run(buck: &Buck) -> anyhow::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = format!("test.port={}", listener.local_addr()?.port());
    let build = |targets: &[&str]| buck.build(&[targets, &["-c", &port]].concat()).spawn();
    set_untracked_value(buck, "1")?;

    // Used before the overlap, so that only the first of the overlapping commands starts anew.
    build(&["root//:probe"]).wait().await?;
    assert_eq!(take_ran(buck)?, ["probe"]);

    let first = build(&["root//:probe", "root//:probe_until_connection_closes"]);
    let (gate, _) = timeout(Duration::from_secs(300), listener.accept())
        .await
        .context("Timed out waiting for the first command")??;
    build(&["root//:probe"]).wait().await?;
    drop(gate);
    first.wait().await?;
    assert_eq!(take_ran(buck)?, ["probe", "probe"]);

    build(&["root//:probe"]).wait().await?;
    assert_eq!(take_ran(buck)?, ["probe"]);
    Ok(())
}
