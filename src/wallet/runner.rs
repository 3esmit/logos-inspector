use std::{
    env,
    path::Path,
    process::{Command, Output},
    time::Duration,
};

use anyhow::Result;

use super::profile::local_wallet_binary_is_path_like;
use super::{
    LEGACY_LOCAL_WALLET_HOME_ENV, LOCAL_WALLET_ACCOUNTS_OUTPUT_LIMIT, LOCAL_WALLET_DEPLOY_TIMEOUT,
    LOCAL_WALLET_ENV_ALLOWLIST, LOCAL_WALLET_HOME_ENV, LOCAL_WALLET_LIST_TIMEOUT,
    LOCAL_WALLET_MUTATION_TIMEOUT, LOCAL_WALLET_OUTPUT_LIMIT, LOCAL_WALLET_POLL_INTERVAL,
    LOCAL_WALLET_PROFILE_TIMEOUT, LOCAL_WALLET_SUBMIT_TIMEOUT, LOCAL_WALLET_SYNC_TIMEOUT,
    LOCAL_WALLET_VERSION_TIMEOUT,
};
use crate::support::command_runner::{
    CommandControl, CommandRunPolicy, DEFAULT_COMMAND_CAPTURE_LIMIT, output_text, run_command,
    run_command_controlled,
};

pub(super) enum LocalWalletInvocation<'a> {
    Version,
    Help,
    SendHelp,
    SyncPrivateHelp,
    ProfileHomeProbe,
    DeployProgram {
        program_path: &'a Path,
        loader_args: Option<&'a [String]>,
        segment_count: usize,
    },
    SyncPrivate {
        confirmed: bool,
    },
    Accounts,
    SubmitPublicTransfer {
        args: &'a [String],
    },
    Args {
        args: &'a [String],
        label: &'a str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LocalWalletOutput {
    pub(super) exit_status: String,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

impl LocalWalletOutput {
    pub(super) fn advertises(&self, token: &str) -> bool {
        [&self.stdout, &self.stderr].into_iter().any(|output| {
            String::from_utf8_lossy(output)
                .split_whitespace()
                .any(|word| word == token)
        })
    }
}

pub(super) trait LocalWalletRunner {
    fn run(
        &self,
        binary: &str,
        wallet_home: &str,
        invocation: LocalWalletInvocation<'_>,
        redactions: &[&str],
    ) -> Result<LocalWalletOutput>;

    fn version(&self, binary: &str, wallet_home: &str) -> Result<String> {
        let mut redactions = Vec::new();
        if local_wallet_binary_is_path_like(binary) {
            redactions.push(binary);
        }
        if !wallet_home.trim().is_empty() {
            redactions.push(wallet_home);
        }
        let output = self.run(
            binary,
            wallet_home,
            LocalWalletInvocation::Version,
            &redactions,
        )?;
        let text = if output.stdout.is_empty() {
            local_wallet_output_text(&output.stderr, &redactions)
        } else {
            local_wallet_output_text(&output.stdout, &redactions)
        };
        Ok(text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CliLocalWalletRunner;

impl LocalWalletRunner for CliLocalWalletRunner {
    fn run(
        &self,
        binary: &str,
        wallet_home: &str,
        invocation: LocalWalletInvocation<'_>,
        redactions: &[&str],
    ) -> Result<LocalWalletOutput> {
        let mut command = Command::new(binary);
        configure_local_wallet_command(&mut command, wallet_home);
        let (label, timeout) = configure_invocation(&mut command, invocation);
        run_local_wallet_command(command, label, timeout, redactions)
    }
}

#[derive(Clone)]
pub(super) struct ControlledCliLocalWalletRunner {
    control: CommandControl,
}

impl ControlledCliLocalWalletRunner {
    pub(super) fn new(control: CommandControl) -> Self {
        Self { control }
    }
}

impl LocalWalletRunner for ControlledCliLocalWalletRunner {
    fn run(
        &self,
        binary: &str,
        wallet_home: &str,
        invocation: LocalWalletInvocation<'_>,
        redactions: &[&str],
    ) -> Result<LocalWalletOutput> {
        let mut command = Command::new(binary);
        configure_local_wallet_command(&mut command, wallet_home);
        let (label, timeout) = configure_invocation(&mut command, invocation);
        run_local_wallet_command_controlled(
            command,
            label,
            timeout,
            redactions,
            self.control.clone(),
        )
    }
}

pub(super) fn local_wallet_output_text(output: &[u8], redactions: &[&str]) -> String {
    output_text(output, redactions, LOCAL_WALLET_OUTPUT_LIMIT)
}

pub(super) fn local_wallet_accounts_output_text(output: &[u8], redactions: &[&str]) -> String {
    output_text(output, redactions, LOCAL_WALLET_ACCOUNTS_OUTPUT_LIMIT)
}

fn configure_invocation<'a>(
    command: &mut Command,
    invocation: LocalWalletInvocation<'a>,
) -> (&'a str, Duration) {
    match invocation {
        LocalWalletInvocation::Version => {
            command.arg("--version");
            ("wallet --version", LOCAL_WALLET_VERSION_TIMEOUT)
        }
        LocalWalletInvocation::Help => {
            command.arg("--help");
            ("wallet --help", LOCAL_WALLET_VERSION_TIMEOUT)
        }
        LocalWalletInvocation::SyncPrivateHelp => {
            command.args(["account", "sync-private", "--help"]);
            (
                "wallet account sync-private --help",
                LOCAL_WALLET_VERSION_TIMEOUT,
            )
        }
        LocalWalletInvocation::SendHelp => {
            command.args(["auth-transfer", "send", "--help"]);
            (
                "wallet auth-transfer send --help",
                LOCAL_WALLET_VERSION_TIMEOUT,
            )
        }
        LocalWalletInvocation::ProfileHomeProbe => {
            command.arg("account").arg("list");
            ("wallet account list", LOCAL_WALLET_PROFILE_TIMEOUT)
        }
        LocalWalletInvocation::DeployProgram {
            program_path,
            loader_args: Some(args),
            segment_count,
        } => {
            command
                .args(["program-loader", "deploy", "--elf"])
                .arg(program_path)
                .args(args);
            // Each segment and the final header wait for inclusion separately.
            // Allow four 12 s polls and 12 s of additional work per transaction.
            let transactions = segment_count.min(program_loader_core::MAX_PROGRAM_SEGMENTS) + 1;
            (
                "wallet program-loader deploy",
                Duration::from_secs(60 * transactions as u64),
            )
        }
        LocalWalletInvocation::DeployProgram {
            program_path,
            loader_args: None,
            ..
        } => {
            command.arg("deploy-program").arg(program_path);
            ("wallet deploy-program", LOCAL_WALLET_DEPLOY_TIMEOUT)
        }
        LocalWalletInvocation::SyncPrivate { confirmed } => {
            command.arg("account").arg("sync-private");
            if confirmed {
                command.arg("--yes");
            }
            ("wallet account sync-private", LOCAL_WALLET_SYNC_TIMEOUT)
        }
        LocalWalletInvocation::Accounts => {
            command.arg("account").arg("list").arg("--long");
            ("wallet account list --long", LOCAL_WALLET_LIST_TIMEOUT)
        }
        LocalWalletInvocation::SubmitPublicTransfer { args } => {
            command.args(args);
            let timeout = if args.iter().any(|arg| arg == "--submit-only") {
                LOCAL_WALLET_SUBMIT_TIMEOUT
            } else {
                // LEZ 0.4 waits for inclusion before the CLI exits.
                LOCAL_WALLET_MUTATION_TIMEOUT
            };
            ("wallet auth-transfer send", timeout)
        }
        LocalWalletInvocation::Args { args, label } => {
            command.args(args);
            (label, LOCAL_WALLET_MUTATION_TIMEOUT)
        }
    }
}

fn configure_local_wallet_command(command: &mut Command, wallet_home: &str) {
    command.env_clear().env("SUPPRESS_VERBOSE_PRINTS", "1");
    for name in LOCAL_WALLET_ENV_ALLOWLIST {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    if !wallet_home.trim().is_empty() {
        command.env(LOCAL_WALLET_HOME_ENV, wallet_home);
        command.env(LEGACY_LOCAL_WALLET_HOME_ENV, wallet_home);
    }
}

fn run_local_wallet_command(
    command: Command,
    label: &str,
    timeout: Duration,
    redactions: &[&str],
) -> Result<LocalWalletOutput> {
    let output = run_command(
        command,
        CommandRunPolicy {
            label,
            timeout,
            poll_interval: LOCAL_WALLET_POLL_INTERVAL,
            redactions,
            output_limit: LOCAL_WALLET_OUTPUT_LIMIT,
            capture_limit: DEFAULT_COMMAND_CAPTURE_LIMIT,
        },
    )?;
    Ok(normalize_output(output))
}

fn run_local_wallet_command_controlled(
    command: Command,
    label: &str,
    timeout: Duration,
    redactions: &[&str],
    control: CommandControl,
) -> Result<LocalWalletOutput> {
    let output = run_command_controlled(
        command,
        CommandRunPolicy {
            label,
            timeout,
            poll_interval: LOCAL_WALLET_POLL_INTERVAL,
            redactions,
            output_limit: LOCAL_WALLET_OUTPUT_LIMIT,
            capture_limit: DEFAULT_COMMAND_CAPTURE_LIMIT,
        },
        control,
    )?;
    Ok(normalize_output(output))
}

fn normalize_output(output: Output) -> LocalWalletOutput {
    LocalWalletOutput {
        exit_status: output.status.to_string(),
        stdout: output.stdout,
        stderr: output.stderr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_loader_budget_includes_each_segment_and_header() {
        for (count, seconds) in [(1, 120), (4, 300), (20, 1260)] {
            let mut command = Command::new("wallet");
            let (_, timeout) = configure_invocation(
                &mut command,
                LocalWalletInvocation::DeployProgram {
                    program_path: Path::new("program.elf"),
                    loader_args: Some(&[]),
                    segment_count: count,
                },
            );
            assert_eq!(timeout, Duration::from_secs(seconds));
        }
    }

    #[test]
    fn submit_public_transfer_uses_a_bounded_deadline() {
        let args = vec![
            "auth-transfer".to_owned(),
            "send".to_owned(),
            "--submit-only".to_owned(),
        ];
        let mut command = Command::new("wallet");
        let (label, timeout) = configure_invocation(
            &mut command,
            LocalWalletInvocation::SubmitPublicTransfer { args: &args },
        );

        assert_eq!(label, "wallet auth-transfer send");
        assert_eq!(timeout, LOCAL_WALLET_SUBMIT_TIMEOUT);
    }
}
