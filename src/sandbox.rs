//! Prepares the filesystem view for a sandboxed test attempt.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::{Command, Invocation, Policy, Result};

    pub(super) const LOADER_PATH: &str = "LD_LIBRARY_PATH";

    pub(super) fn command(_: &Invocation, _: &Policy) -> Result<Command> {
        anyhow::bail!("sandboxing is only supported on Linux and macOS")
    }
}

use crate::{declared_inputs::ResolvedInputs, invocation::Invocation};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    env,
    path::{Component, Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

pub struct Sandbox {
    command: Command,
    _temp_dir: TempDir,
}

impl Sandbox {
    #[cfg_attr(
        feature = "timings",
        tracing::instrument(name = "sandbox.setup", skip_all)
    )]
    pub fn prepare(invocation: &Invocation, inputs: &ResolvedInputs) -> Result<Self> {
        let policy = Policy::resolve(invocation, inputs)?;
        let mut command = platform::command(invocation, &policy)?;

        let temp_dir =
            temp_dir(&invocation.workspace).context("creating sandbox temp directory")?;
        command
            .env("TMPDIR", temp_dir.path())
            .arg(&invocation.executable);

        Ok(Self {
            command,
            _temp_dir: temp_dir,
        })
    }

    pub fn command(&mut self) -> &mut Command {
        &mut self.command
    }
}

fn temp_dir(workspace: &Path) -> Result<TempDir> {
    let mut base = env::temp_dir().canonicalize()?;

    // A project-local TMPDIR would become read-only or hidden.
    if base.starts_with(workspace) {
        base = Path::new("/tmp").canonicalize()?;
        ensure!(
            !base.starts_with(workspace),
            "no temporary directory outside the workspace"
        );
    }

    Ok(tempfile::tempdir_in(base)?)
}

struct Policy {
    readable: BTreeSet<PathBuf>,
    traverse: BTreeSet<PathBuf>,
    blocked_helpers: BTreeSet<PathBuf>,
}

impl Policy {
    fn resolve(invocation: &Invocation, inputs: &ResolvedInputs) -> Result<Self> {
        let mut helpers = BTreeSet::new();

        for binary in &inputs.binaries {
            helpers.insert(binary.path.canonicalize()?);
        }

        let readable = readable_paths(invocation, inputs, &helpers)?;
        let traverse = traversal_dirs(invocation, &readable);

        let mut blocked_helpers = BTreeSet::new();

        for path in nextest_helpers().difference(&helpers) {
            if !path.is_file() {
                continue;
            }

            let path = path.canonicalize()?;
            let visible = !path.starts_with(&invocation.workspace) || covered(&readable, &path);

            if visible && !helpers.contains(&path) {
                blocked_helpers.insert(path);
            }
        }

        Ok(Self {
            readable,
            traverse,
            blocked_helpers,
        })
    }
}

fn readable_paths(
    invocation: &Invocation,
    inputs: &ResolvedInputs,
    helpers: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<PathBuf>> {
    let workspace = &invocation.workspace;
    let executable = invocation
        .working_dir
        .join(&invocation.executable)
        .canonicalize()?;
    let mut paths = BTreeSet::from([executable]);
    paths.extend(helpers.iter().cloned());

    for input in &inputs.paths {
        paths.insert(input.canonical.clone());

        // Expose a declared symlink by name too. Never use .. in a mount destination.
        if input.path != input.canonical
            && !input.path.components().any(|c| c == Component::ParentDir)
        {
            paths.insert(input.path.clone());
        }
    }

    if let Some(search_path) = env::var_os(platform::LOADER_PATH) {
        for path in env::split_paths(&search_path) {
            if !path.is_absolute() || !path.is_dir() {
                continue;
            }

            let path = path.canonicalize()?;
            if path != *workspace {
                paths.insert(path);
            }
        }
    }

    // Parents sort before their descendants. One directory grant covers its whole tree.
    let mut readable = BTreeSet::new();

    for path in paths {
        if path.starts_with(workspace) && !covered(&readable, &path) {
            readable.insert(path);
        }
    }

    Ok(readable)
}

fn traversal_dirs(invocation: &Invocation, readable: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let workspace = &invocation.workspace;
    let mut traverse = BTreeSet::new();

    for path in readable.iter().chain([&invocation.working_dir]) {
        for dir in path
            .ancestors()
            .take_while(|dir| dir.starts_with(workspace))
        {
            if !covered(readable, dir) {
                traverse.insert(dir.to_owned());
            }
        }
    }

    traverse
}

fn nextest_helpers() -> BTreeSet<PathBuf> {
    // Nextest exports aliases for hyphenated names. Compare by path.
    env::vars_os()
        .filter(|(key, _)| key.as_encoded_bytes().starts_with(b"NEXTEST_BIN_EXE_"))
        .map(|(_, value)| PathBuf::from(value))
        .collect()
}

fn covered(paths: &BTreeSet<PathBuf>, path: &Path) -> bool {
    path.ancestors().any(|dir| paths.contains(dir))
}
