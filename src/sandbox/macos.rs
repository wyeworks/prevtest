use super::Policy;
use crate::invocation::Invocation;
use anyhow::Result;
use std::{env, ffi::OsString, path::Path, process::Command};

pub(super) const LOADER_PATH: &str = "NEXTEST_DYLD_FALLBACK_LIBRARY_PATH";

pub(super) fn command(invocation: &Invocation, policy: &Policy) -> Result<Command> {
    let mut command = Command::new("/usr/bin/sandbox-exec");
    let mut profile = String::from("(version 1)\n(allow default)\n");

    // Pass paths as parameters so filenames never become Seatbelt source.
    let mut next_id = 0;
    let mut rule = |action: &str, filter: &str, path: &Path| {
        let key = format!("PATH{next_id}");
        next_id += 1;

        let mut param = OsString::from(format!("{key}="));
        param.push(path);
        command.arg("-D").arg(param);
        profile.push_str(&format!("({action} ({filter} (param \"{key}\")))\n"));
    };

    rule(
        "deny file-read* file-write* process-exec",
        "subpath",
        &invocation.workspace,
    );

    for path in &policy.traverse {
        // getcwd() needs to enumerate the ancestors, but not the cwd itself.
        let action = if invocation.working_dir.starts_with(path) && path != &invocation.working_dir
        {
            "allow file-read*"
        } else {
            "allow file-read-metadata"
        };
        rule(action, "literal", path);
    }

    for path in &policy.readable {
        rule("allow file-read* process-exec", "subpath", path);
    }

    for path in &policy.blocked_helpers {
        rule("deny file-read* process-exec", "literal", path);
    }

    command.arg("-p").arg(profile);

    // macOS strips DYLD_* when starting sandbox-exec.
    if let Some(paths) = env::var_os(LOADER_PATH) {
        let mut assignment = OsString::from("DYLD_FALLBACK_LIBRARY_PATH=");
        assignment.push(paths);
        command.arg("/usr/bin/env").arg(assignment);
    }

    Ok(command)
}
