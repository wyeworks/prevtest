//! Reports cache decisions.

use crate::invocation::Invocation;
use anyhow::{Context, Result};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheStatus {
    Hit,
    Miss,
    Bypass,
}

#[derive(Serialize)]
struct WrapperReport {
    label: &'static str,
    category: &'static str,
}

#[derive(Serialize)]
struct ReportEntry<'a> {
    run_id: &'a str,
    binary_id: &'a str,
    test_name: &'a str,
    attempt: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    stress_index: Option<u32>,
    cache_status: CacheStatus,
    #[serde(flatten)]
    wrapper: WrapperReport,
}

pub fn write(invocation: &Invocation, cache_status: CacheStatus) -> Result<()> {
    let wrapper = match cache_status {
        CacheStatus::Hit => WrapperReport {
            label: "cached",
            category: "cached",
        },
        CacheStatus::Miss => WrapperReport {
            label: "rerun: cache miss",
            category: "rerun",
        },
        CacheStatus::Bypass => WrapperReport {
            label: "rerun: forced",
            category: "rerun",
        },
    };

    if let Some(path) = &invocation.wrapper_report_path {
        #[cfg(feature = "timings")]
        let _span = tracing::info_span!("report.write").entered();

        fs::write(path, serde_json::to_vec(&wrapper)?)
            .with_context(|| format!("writing wrapper report to {}", path.display()))?;
    }

    if let Some(report) = &invocation.report_file {
        let entry = ReportEntry {
            run_id: &report.run_id,
            binary_id: invocation.test.binary_id.as_str(),
            test_name: invocation.test.test_name.as_str(),
            attempt: report.attempt,
            stress_index: report.stress_index,
            cache_status,
            wrapper,
        };

        append(&report.path, &entry)
            .with_context(|| format!("appending cache report to {}", report.path.display()))?;
    }

    Ok(())
}

#[cfg_attr(
    feature = "timings",
    tracing::instrument(name = "report.append", skip_all)
)]
fn append(path: &Path, entry: &ReportEntry<'_>) -> Result<()> {
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');

    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.lock()?;
    file.write_all(&line)?;

    Ok(())
}
