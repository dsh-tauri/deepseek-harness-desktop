//! 真实进程探测：Node / npm / pnpm 版本与兼容判断（带超时、隐藏控制台、stderr 捕获）。

use super::{MIN_PNPM_MAJOR, ProbeOutcome, ToolchainProbe};
use crate::config;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const STDERR_LIMIT: usize = 4096;

pub struct SystemProbe;

fn truncate(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= STDERR_LIMIT {
        return trimmed.to_string();
    }
    let mut end = STDERR_LIMIT;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &trimmed[..end])
}

fn run_bounded(mut command: Command) -> Result<std::process::Output, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let deadline = Instant::now() + PROBE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().map_err(|error| error.to_string()),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(15));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "probe timed out after {} seconds",
                    PROBE_TIMEOUT.as_secs()
                ));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
    }
}

fn command_env(command: &mut Command) {
    command
        .env("ELECTRON_RUN_AS_NODE", "1")
        .env_remove("NODE_OPTIONS")
        .env_remove("DSH_NODE")
        .env_remove("DSH_TOOLCHAIN_NODE")
        .env_remove("DSH_NPM_SHIM_CHAIN")
        .env_remove("DSH_PNPM_SHIM_CHAIN");
}

fn parse_version(output: &std::process::Output) -> Result<String, (String, Option<String>)> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = truncate(&String::from_utf8_lossy(&output.stderr));
    let stderr_opt = (!stderr.is_empty()).then_some(stderr.clone());
    if !output.status.success() {
        return Err((
            format!(
                "exited with status {}",
                output.status.code().unwrap_or(-1)
            ),
            stderr_opt,
        ));
    }
    let version = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.trim_start_matches('v').to_string())
        .unwrap_or_default();
    if semver::Version::parse(&version).is_err() {
        return Err((
            format!("unrecognized version output: {stdout:?}"),
            stderr_opt,
        ));
    }
    Ok(version)
}

impl ToolchainProbe for SystemProbe {
    fn node(&self, path: &Path) -> ProbeOutcome {
        if !path.is_file() {
            return ProbeOutcome::failed("file not found", None);
        }
        let mut command = Command::new(path);
        command.args([
            "-p",
            "JSON.stringify([process.versions.node,process.versions.electron===undefined?0:1])",
        ]);
        command_env(&mut command);
        let output = match run_bounded(command) {
            Ok(output) => output,
            Err(error) => return ProbeOutcome::failed(error, None),
        };
        let stderr = truncate(&String::from_utf8_lossy(&output.stderr));
        let stderr_opt = (!stderr.is_empty()).then_some(stderr);
        if !output.status.success() {
            return ProbeOutcome::failed(
                format!(
                    "exited with status {}",
                    output.status.code().unwrap_or(-1)
                ),
                stderr_opt,
            );
        }
        let parsed: Result<(String, u8), _> = serde_json::from_slice(&output.stdout);
        let (version, electron) = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                return ProbeOutcome::failed(format!("invalid node probe output: {error}"), stderr_opt);
            }
        };
        if electron == 1 {
            return ProbeOutcome {
                version: Some(version),
                compatible: false,
                reason: Some("electron runtime is not a user Node.js".to_string()),
                stderr: stderr_opt,
                electron: true,
            };
        }
        if !config::node_version_compatible(&version) {
            return ProbeOutcome {
                version: Some(version.clone()),
                compatible: false,
                reason: Some(format!("unsupported Node.js version {version}")),
                stderr: stderr_opt,
                electron: false,
            };
        }
        ProbeOutcome {
            version: Some(version),
            compatible: true,
            reason: None,
            stderr: stderr_opt,
            electron: false,
        }
    }

    fn npm(&self, node: Option<&Path>, cli: &Path) -> ProbeOutcome {
        let Some(node) = node else {
            return ProbeOutcome::failed("node runtime unavailable", None);
        };
        if !cli.is_file() {
            return ProbeOutcome::failed(
                format!("npm cli entry not found: {}", cli.display()),
                None,
            );
        }
        let mut command = Command::new(node);
        command.arg(cli).arg("--version");
        command_env(&mut command);
        let output = match run_bounded(command) {
            Ok(output) => output,
            Err(error) => return ProbeOutcome::failed(error, None),
        };
        match parse_version(&output) {
            Ok(version) => ProbeOutcome {
                version: Some(version),
                compatible: true,
                reason: None,
                stderr: (!String::from_utf8_lossy(&output.stderr).trim().is_empty())
                    .then(|| truncate(&String::from_utf8_lossy(&output.stderr))),
                electron: false,
            },
            Err((reason, stderr)) => ProbeOutcome::failed(
                format!("{} --version failed: {reason}", cli.display()),
                stderr,
            ),
        }
    }

    fn pnpm(&self, node: Option<&Path>, entry: &Path, native: bool) -> ProbeOutcome {
        if !entry.is_file() {
            return ProbeOutcome::failed(
                format!("pnpm entry not found: {}", entry.display()),
                None,
            );
        }
        let mut command = if native {
            Command::new(entry)
        } else {
            let Some(node) = node else {
                return ProbeOutcome::failed("node runtime unavailable", None);
            };
            let mut command = Command::new(node);
            command.arg(entry);
            command
        };
        command.arg("--version");
        command_env(&mut command);
        let output = match run_bounded(command) {
            Ok(output) => output,
            Err(error) => return ProbeOutcome::failed(error, None),
        };
        match parse_version(&output) {
            Ok(version) => {
                let major = semver::Version::parse(&version)
                    .map(|parsed| parsed.major)
                    .unwrap_or(0);
                if major < u64::from(MIN_PNPM_MAJOR) {
                    return ProbeOutcome {
                        version: Some(version.clone()),
                        compatible: false,
                        reason: Some(format!(
                            "pnpm {version} is below the required major {MIN_PNPM_MAJOR}"
                        )),
                        stderr: None,
                        electron: false,
                    };
                }
                ProbeOutcome::ok(version)
            }
            Err((reason, stderr)) => ProbeOutcome::failed(
                format!("{} --version failed: {reason}", entry.display()),
                stderr,
            ),
        }
    }
}
