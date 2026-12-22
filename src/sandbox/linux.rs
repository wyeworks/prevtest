use super::Policy;
use crate::invocation::Invocation;
use anyhow::Result;
use std::process::Command;

pub(super) const LOADER_PATH: &str = "LD_LIBRARY_PATH";

pub(super) fn command(invocation: &Invocation, policy: &Policy) -> Result<Command> {
    let mut command = Command::new("bwrap");
    // A plain --bind would also disable devices such as /dev/null.
    command
        .args(["--dev-bind", "/", "/", "--tmpfs"])
        .arg(&invocation.workspace);

    if policy.traverse.contains(&invocation.working_dir) {
        command.arg("--dir").arg(&invocation.working_dir);
    }

    for path in &policy.readable {
        command.arg("--ro-bind").arg(path).arg(path);
    }

    for path in &policy.blocked_helpers {
        // --ro-bind uses nodev, so opening this mount fails even for reads.
        command.args(["--ro-bind", "/dev/null"]).arg(path);
    }

    for path in &policy.traverse {
        command.args(["--chmod", "0300"]).arg(path);
    }

    command
        .arg("--remount-ro")
        .arg(&invocation.workspace)
        .args(["--cap-drop", "ALL", "--chdir"])
        .arg(&invocation.working_dir)
        .arg("--");

    Ok(command)
}
