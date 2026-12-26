mod accounts;
mod model;
mod plan;
mod prepare;
mod report;
#[cfg(feature = "local-wallet-runtime")]
mod submit;
mod values;

#[cfg(not(feature = "local-wallet-runtime"))]
use anyhow::bail;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(feature = "local-wallet-runtime")]
use super::profile::resolve_instruction_wallet_home;
use plan::instruction_plan;
use prepare::prepare_instruction;
use report::report_from_prepared;
#[cfg(feature = "local-wallet-runtime")]
use submit::submit_instruction;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LocalWalletInstructionRequest {
    #[serde(default, alias = "idlJson")]
    pub idl_json: String,
    #[serde(default, alias = "programIdHex")]
    pub program_id_hex: String,
    /// Address of the program header. Omit only for legacy RISC0 instructions.
    #[serde(default, alias = "programAccountId")]
    pub program_account_id: String,
    /// Resolved IDL account name for the root actor. Defaults to the first account.
    #[serde(default, alias = "rootAccount")]
    pub root_account: String,
    #[serde(default, alias = "programBinary")]
    pub program_binary: String,
    #[serde(default, alias = "dependencyBinaries")]
    pub dependency_binaries: Vec<String>,
    #[serde(default)]
    pub instruction: String,
    #[serde(default)]
    pub accounts: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub args: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalWalletInstructionReport {
    pub source: String,
    pub status: String,
    pub mode: String,
    pub instruction: String,
    pub program_id_hex: String,
    pub command: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub operation_detail: String,
    pub program_binary_required: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub program_binary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_payer: Option<String>,
    pub accounts: Vec<ResolvedInstructionAccount>,
    pub args: Vec<ResolvedInstructionArg>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_hex: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instruction_words: Vec<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instruction_words_hex: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tx_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_secret_count: Option<usize>,
    #[serde(skip_serializing_if = "is_false")]
    pub private_sync_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted_at: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

pub use plan::{InstructionPlanField, LocalWalletInstructionPlanReport};

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedInstructionAccount {
    pub name: String,
    pub account_id: String,
    pub privacy: String,
    pub signer: bool,
    pub rest: bool,
    pub pda: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedInstructionArg {
    pub name: String,
    pub type_label: String,
    pub value: String,
}

pub fn local_wallet_instruction_preview(request: Value) -> Result<LocalWalletInstructionReport> {
    let request: LocalWalletInstructionRequest =
        serde_json::from_value(request).context("failed to parse IDL instruction request")?;
    let prepared = prepare_instruction(&request)?;
    Ok(report_from_prepared(prepared, "previewed", None, None))
}

pub fn local_wallet_instruction_plan(request: Value) -> Result<LocalWalletInstructionPlanReport> {
    let request: LocalWalletInstructionRequest =
        serde_json::from_value(request).context("failed to parse IDL instruction request")?;
    instruction_plan(&request)
}

pub async fn local_wallet_instruction_submit(
    profile: Value,
    request: Value,
) -> Result<LocalWalletInstructionReport> {
    local_wallet_instruction_submit_inner(profile, request, None).await
}

pub(crate) async fn local_wallet_instruction_submit_to(
    profile: Value,
    request: Value,
    sequencer_endpoint: String,
) -> Result<LocalWalletInstructionReport> {
    local_wallet_instruction_submit_inner(profile, request, Some(sequencer_endpoint)).await
}

async fn local_wallet_instruction_submit_inner(
    profile: Value,
    request: Value,
    sequencer_endpoint: Option<String>,
) -> Result<LocalWalletInstructionReport> {
    #[cfg(not(feature = "local-wallet-runtime"))]
    {
        let _ = (profile, request, sequencer_endpoint);
        bail!(
            "local wallet instruction submission is unavailable in this build; use a Basecamp wallet provider that supports typed instruction signing"
        );
    }

    #[cfg(feature = "local-wallet-runtime")]
    {
        let wallet_home = resolve_instruction_wallet_home(profile)?;
        let request: LocalWalletInstructionRequest =
            serde_json::from_value(request).context("failed to parse IDL instruction request")?;
        let prepared = prepare_instruction(&request)?;
        let (tx_hash, shared_secret_count) = submit_instruction(
            wallet_home,
            &request,
            &prepared,
            sequencer_endpoint.as_deref(),
        )
        .await?;
        Ok(report_from_prepared(
            prepared,
            "submitted",
            Some(tx_hash),
            shared_secret_count,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use anyhow::{Result, bail};
    use lee::AccountId;
    use serde::Serialize;
    use serde_json::json;

    use super::*;

    fn sample_request(account: &str) -> LocalWalletInstructionRequest {
        LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "set_value",
                    "accounts": [{"name": "target", "signer": true}],
                    "args": [{"name": "value", "type": "u32"}]
                }]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "set_value".to_owned(),
            accounts: BTreeMap::from([("target".to_owned(), account.to_owned())]),
            args: BTreeMap::from([("value".to_owned(), "7".to_owned())]),
            ..Default::default()
        }
    }

    #[test]
    fn actor_preview_binds_the_deployment_root_and_borsh_message() -> Result<()> {
        let sender = AccountId::new([8; 32]);
        let program = AccountId::new([9; 32]);
        let request = json!({
            "idlJson": json!({
                "name": "sample",
                "instructions": [{"name":"reset"}, {
                    "name": "set_owner",
                    "variant_index": 1,
                    "accounts": [
                        {"name": "sender", "signer": true},
                        {"name": "target", "pda":{"seeds":[{"kind":"arg","path":"owner"}]}}
                    ],
                    "args": [{"name": "owner", "type": "account_id"}, {"name":"value", "type":"u16"}]
                }]
            }).to_string(),
            "programIdHex": "11".repeat(32),
            "programAccountId": format!("Public/{program}"),
            "rootAccount": "target",
            "instruction": "set_owner",
            "accounts": {"sender": sender.to_string()},
            "args": {"owner": sender.to_string(), "value":"513"}
        });
        let report = local_wallet_instruction_preview(request.clone())?;
        let target =
            AccountId::for_public_pda(&program, &lee_core::program::PdaSeed::new(*sender.value()));
        if report.message_hex != Some(hex::encode(borsh::to_vec(&(1_u8, sender, 513_u16))?))
            || report.root_account.as_deref() != Some("target")
            || report.program_account_id != Some(program.to_string())
            || !report.instruction_words.is_empty()
            || !report
                .accounts
                .iter()
                .any(|row| row.pda && row.account_id == target.to_string())
        {
            bail!("actor preview does not match the selected deployment: {report:?}");
        }
        let mut reordered: LocalWalletInstructionRequest = serde_json::from_value(request)?;
        reordered.root_account.clear();
        reordered.idl_json = json!({"instructions":[{
            "name":"set_owner",
            "accounts":[
                {"name":"target", "pda":{"seeds":[{"kind":"const", "value":"seed"}]}},
                {"name":"sender", "signer":true}
            ]
        }]})
        .to_string();
        let report = local_wallet_instruction_preview(serde_json::to_value(&reordered)?)?;
        if report.root_account.as_deref() != Some("target") {
            bail!("actor root must follow the IDL order, including PDAs");
        }
        reordered
            .accounts
            .insert("sender".to_owned(), format!("{sender}@{program}"));
        if !prepare_instruction(&reordered)
            .is_err_and(|error| error.to_string().contains("one deployed program"))
        {
            bail!("unsupported cross-program actor was not rejected");
        }
        Ok(())
    }

    #[test]
    fn private_actor_preview_pins_the_first_signer_and_rejects_unsigned_calls() -> Result<()> {
        let private = format!("Private/{}", AccountId::new([8; 32]));
        let public = format!("Public/{}", AccountId::new([7; 32]));
        let binary = tempfile::NamedTempFile::new()?;
        let mut request = sample_request(&private);
        request.accounts.insert("payer".to_owned(), public.clone());
        request.program_account_id = "33".repeat(32);
        request.program_binary = binary.path().display().to_string();
        for (private_signs, public_signs, expected) in [
            (true, true, Some(private.as_str())),
            (false, true, Some(public.as_str())),
            (false, false, None),
        ] {
            request.idl_json = json!({"instructions":[{
                "name":"set_value", "accounts":[
                    {"name":"target","signer": private_signs},
                    {"name":"payer","signer": public_signs}
                ]
            }]})
            .to_string();
            let result = local_wallet_instruction_preview(serde_json::to_value(&request)?);
            if let Some(payer) = expected {
                if result?.fee_payer.as_deref() != Some(payer) {
                    bail!("preview selected an unexpected payer");
                }
            } else if !result.is_err_and(|error| error.to_string().contains("signer to pay")) {
                bail!("unsigned actor call left the fee payer to wallet selection");
            }
        }
        request.program_account_id.clear();
        if local_wallet_instruction_preview(serde_json::to_value(&request)?)?
            .fee_payer
            .is_some()
        {
            bail!("legacy private preview must not claim an actor fee payer");
        }
        Ok(())
    }

    #[test]
    fn actor_preview_requires_valid_program_account_and_root() -> Result<()> {
        let mut request = sample_request(&"22".repeat(32));
        request.program_account_id = "33".repeat(32);
        let report = local_wallet_instruction_preview(serde_json::to_value(&request)?)?;
        if report.root_account.as_deref() != Some("target")
            || report.message_hex.as_deref() != Some("0007000000")
        {
            bail!("unexpected default actor preview: {report:?}");
        }
        request.root_account = "missing".to_owned();
        if prepare_instruction(&request).is_ok() {
            bail!("accepted an undeclared root actor");
        }
        request.program_account_id.clear();
        if prepare_instruction(&request).is_ok() {
            bail!("an actor request fell back to the legacy encoding");
        }
        request.root_account.clear();
        request.program_account_id = format!("Private/{}", "33".repeat(32));
        if prepare_instruction(&request).is_ok() {
            bail!("accepted a private address as a deployment");
        }
        Ok(())
    }

    #[cfg(feature = "local-wallet-runtime")]
    #[tokio::test]
    async fn image_only_public_submission_fails_before_opening_wallet() -> Result<()> {
        let request = sample_request(&"22".repeat(32));
        let prepared = prepare_instruction(&request)?;
        let result = submit_instruction(std::path::PathBuf::new(), &request, &prepared, None).await;
        if !result.is_err_and(|error| error.to_string().contains("programAccountId")) {
            bail!("public submission must require the deployed program account");
        }
        Ok(())
    }

    #[cfg(feature = "local-wallet-runtime")]
    #[tokio::test]
    async fn image_only_private_submission_refuses_current_wallet_before_legacy_helper()
    -> Result<()> {
        let home = tempfile::tempdir()?;
        std::fs::write(
            home.path().join("wallet_config.json"),
            br#"{"sequencer":{}}"#,
        )?;
        let mut request = sample_request(&format!("Private/{}", "22".repeat(32)));
        let binary = tempfile::NamedTempFile::new()?;
        request.program_binary = binary.path().display().to_string();
        let prepared = prepare_instruction(&request)?;
        let result = submit_instruction(home.path().to_path_buf(), &request, &prepared, None).await;
        if !result.is_err_and(|error| error.to_string().contains("programAccountId")) {
            bail!("current private wallet must require a deployed program account");
        }
        Ok(())
    }

    #[test]
    fn preview_serializes_public_instruction_words() -> Result<()> {
        let account = format!("0x{}", "22".repeat(32));
        let request = serde_json::to_value(sample_request(&account))?;
        let report = local_wallet_instruction_preview(request)?;

        if report.mode != "public" {
            bail!("unexpected mode: {}", report.mode);
        }
        if report.instruction != "set_value" {
            bail!("unexpected instruction: {}", report.instruction);
        }
        if report.instruction_words != vec![0, 7] {
            bail!(
                "unexpected instruction words: {:?}",
                report.instruction_words
            );
        }
        let privacy = report
            .accounts
            .first()
            .map(|account| account.privacy.as_str());
        if privacy != Some("public") {
            bail!("unexpected account privacy: {privacy:?}");
        }
        Ok(())
    }

    #[test]
    fn preview_serializes_account_id_as_canonical_risc0_string() -> Result<()> {
        #[derive(Serialize)]
        enum ReferenceInstruction {
            SetOwner(AccountId, u64),
        }

        let account_id = AccountId::new([7_u8; 32]);
        let program_id_hex = "11".repeat(32);
        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "set_owner",
                    "accounts": [{
                        "name": "derived",
                        "pda": {"seeds": [{"kind": "arg", "path": "owner"}]}
                    }],
                    "args": [
                        {"name": "owner", "type": "account_id"},
                        {"name": "value", "type": "u64"}
                    ]
                }]
            })
            .to_string(),
            program_id_hex: program_id_hex.clone(),
            instruction: "set_owner".to_owned(),
            args: BTreeMap::from([
                ("owner".to_owned(), format!("Private/{account_id}")),
                ("value".to_owned(), "9".to_owned()),
            ]),
            ..Default::default()
        };

        let report = local_wallet_instruction_preview(serde_json::to_value(request)?)?;
        let expected_words = risc0_zkvm::serde::to_vec(&ReferenceInstruction::SetOwner(
            account_id, 9,
        ))
        .map_err(|error| anyhow::anyhow!("failed to serialize reference instruction: {error}"))?;
        if report.instruction_words != expected_words {
            bail!(
                "account_id words differ from deployed RISC0 serialization: {:?} != {:?}",
                report.instruction_words,
                expected_words
            );
        }
        if report.args.first().map(|arg| arg.value.as_str())
            != Some(account_id.to_string().as_str())
        {
            bail!("account_id report value was not canonical Base58");
        }

        let program_id = crate::decode::instruction_codec::program_id_from_hex(&program_id_hex)?;
        let expected_pda = AccountId::for_public_pda(
            &AccountId::from_builtin_program(program_id),
            &lee_core::program::PdaSeed::new(*account_id.value()),
        );
        if report
            .accounts
            .first()
            .map(|account| account.account_id.as_str())
            != Some(expected_pda.to_string().as_str())
        {
            bail!("account_id arg bytes were not used as the PDA seed");
        }
        Ok(())
    }

    #[test]
    fn preview_serializes_signed_scalars_with_risc0_wire_parity() -> Result<()> {
        #[derive(Serialize)]
        enum ReferenceInstruction {
            SetSigned(i8, i16, i32, i64, i128),
        }

        let values = (
            -17_i8,
            -1_234_i16,
            -56_789_i32,
            -9_876_543_210_i64,
            i128::MIN,
        );
        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "set_signed",
                    "args": [
                        {"name": "tiny", "type": "i8"},
                        {"name": "small", "type": "i16"},
                        {"name": "tick", "type": "i32"},
                        {"name": "cumulative", "type": "i64"},
                        {"name": "gain", "type": "i128"}
                    ]
                }]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "set_signed".to_owned(),
            args: BTreeMap::from([
                ("tiny".to_owned(), values.0.to_string()),
                ("small".to_owned(), values.1.to_string()),
                ("tick".to_owned(), values.2.to_string()),
                ("cumulative".to_owned(), values.3.to_string()),
                ("gain".to_owned(), values.4.to_string()),
            ]),
            ..Default::default()
        };

        let report = local_wallet_instruction_preview(serde_json::to_value(request)?)?;
        let expected_words = risc0_zkvm::serde::to_vec(&ReferenceInstruction::SetSigned(
            values.0, values.1, values.2, values.3, values.4,
        ))
        .map_err(|error| anyhow::anyhow!("failed to serialize reference instruction: {error}"))?;
        if report.instruction_words != expected_words {
            bail!(
                "signed scalar words differ from RISC0 serialization: {:?} != {:?}",
                report.instruction_words,
                expected_words
            );
        }
        let reported_values = report
            .args
            .iter()
            .map(|arg| arg.value.as_str())
            .collect::<Vec<_>>();
        let expected_values = [
            values.0.to_string(),
            values.1.to_string(),
            values.2.to_string(),
            values.3.to_string(),
            values.4.to_string(),
        ];
        if reported_values
            != expected_values
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        {
            bail!("signed scalar report values were not canonical decimals");
        }
        Ok(())
    }

    #[test]
    fn preview_rejects_out_of_range_signed_scalar() -> Result<()> {
        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "set_tick",
                    "args": [{"name": "tick", "type": "i8"}]
                }]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "set_tick".to_owned(),
            args: BTreeMap::from([("tick".to_owned(), "128".to_owned())]),
            ..Default::default()
        };

        let result = local_wallet_instruction_preview(serde_json::to_value(request)?);
        if result.is_ok() {
            bail!("out-of-range i8 was accepted");
        }
        let error = result
            .err()
            .map(|error| format!("{error:#}"))
            .unwrap_or_default();
        if !error.contains("invalid i8") {
            bail!("unexpected signed scalar range error: {error}");
        }
        Ok(())
    }

    #[test]
    fn preview_serializes_u16_with_risc0_wire_parity() -> Result<()> {
        #[derive(Serialize)]
        enum ReferenceInstruction {
            SetLimit(u16, u32),
        }

        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "set_limit",
                    "args": [
                        {"name": "limit", "type": "u16"},
                        {"name": "following", "type": "u32"}
                    ]
                }]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "set_limit".to_owned(),
            args: BTreeMap::from([
                ("limit".to_owned(), u16::MAX.to_string()),
                ("following".to_owned(), "42".to_owned()),
            ]),
            ..Default::default()
        };

        let report = local_wallet_instruction_preview(serde_json::to_value(request)?)?;
        let expected_words =
            risc0_zkvm::serde::to_vec(&ReferenceInstruction::SetLimit(u16::MAX, 42)).map_err(
                |error| anyhow::anyhow!("failed to serialize reference instruction: {error}"),
            )?;
        if report.instruction_words != expected_words {
            bail!(
                "u16 words differ from RISC0 serialization: {:?} != {:?}",
                report.instruction_words,
                expected_words
            );
        }
        if report.args.first().map(|arg| arg.value.as_str()) != Some("65535") {
            bail!("u16 report value was not canonical decimal");
        }
        Ok(())
    }

    #[test]
    fn preview_rejects_out_of_range_u16() -> Result<()> {
        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "set_limit",
                    "args": [{"name": "limit", "type": "u16"}]
                }]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "set_limit".to_owned(),
            args: BTreeMap::from([("limit".to_owned(), "65536".to_owned())]),
            ..Default::default()
        };

        let result = local_wallet_instruction_preview(serde_json::to_value(request)?);
        if result.is_ok() {
            bail!("out-of-range u16 was accepted");
        }
        let error = result
            .err()
            .map(|error| format!("{error:#}"))
            .unwrap_or_default();
        if !error.contains("invalid u16") {
            bail!("unexpected u16 range error: {error}");
        }
        Ok(())
    }

    #[test]
    fn private_instruction_requires_program_binary() -> Result<()> {
        let account = format!("Private/0x{}", "33".repeat(32));
        let request = serde_json::to_value(sample_request(&account))?;
        let result = local_wallet_instruction_preview(request);

        if result.is_ok() {
            bail!("expected private preview without program binary to fail");
        }
        let error = result
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        if !error.contains("program binary") {
            bail!("unexpected error: {error}");
        }
        Ok(())
    }

    #[test]
    fn submitted_private_instruction_reports_private_sync_pending() -> Result<()> {
        let account = format!("Private/0x{}", "33".repeat(32));
        let mut request = sample_request(&account);
        let program_binary = tempfile::NamedTempFile::new()?;
        request.program_binary = program_binary.path().to_string_lossy().into_owned();
        let prepared = prepare_instruction(&request)?;
        let report =
            report::report_from_prepared(prepared, "submitted", Some("ab".repeat(32)), Some(1));

        if !report.private_sync_pending {
            bail!("submitted private instruction did not require private sync");
        }
        if !report.operation_detail.contains("private sync pending") {
            bail!("private sync state was not included in the instruction receipt");
        }
        Ok(())
    }

    #[test]
    fn instruction_plan_reports_fields_and_completion() -> Result<()> {
        let account = format!("Private/0x{}", "33".repeat(32));
        let mut request = sample_request(&account);
        request.program_binary = "/tmp/program.bin".to_owned();
        let report = local_wallet_instruction_plan(serde_json::to_value(request)?)?;

        if report.instruction != "set_value" {
            bail!("unexpected instruction: {}", report.instruction);
        }
        if !report.private_mode {
            bail!("private mode was not detected");
        }
        if !report.program_binary_required {
            bail!("program binary was not required");
        }
        if !report.inputs_complete {
            bail!("complete request was reported incomplete");
        }
        let account_name = report.accounts.first().map(|field| field.name.as_str());
        if account_name != Some("target") {
            bail!("unexpected account field: {account_name:?}");
        }
        let arg_type = report.args.first().map(|field| field.type_label.as_str());
        if arg_type != Some("u32") {
            bail!("unexpected arg type: {arg_type:?}");
        }
        Ok(())
    }

    #[test]
    fn instruction_plan_rejects_unsupported_defined_args_before_preview() -> Result<()> {
        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instructions": [{
                    "name": "create",
                    "args": [
                        {
                            "name": "definition",
                            "type": {"defined": "NewTokenDefinition"}
                        },
                        {"name": "metadata", "type": {"defined": "Box"}}
                    ]
                }]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "create".to_owned(),
            args: BTreeMap::from([("definition".to_owned(), "unsafe value".to_owned())]),
            ..Default::default()
        };

        let result = local_wallet_instruction_plan(serde_json::to_value(request)?);
        if result.is_ok() {
            bail!("unsupported defined argument reached an actionable plan");
        }
        let error = result
            .err()
            .map(|error| format!("{error:#}"))
            .unwrap_or_default();
        if !error.contains("instruction `create` argument `definition` cannot be used")
            || !error.contains(
                "defined IDL arg type `NewTokenDefinition` is not supported for direct interaction",
            )
        {
            bail!("unexpected plan error: {error}");
        }
        Ok(())
    }

    #[test]
    fn instruction_plan_rejects_external_type_without_complete_variant_map() -> Result<()> {
        let request = LocalWalletInstructionRequest {
            idl_json: json!({
                "name": "sample",
                "instruction_type": "external::Instruction",
                "instructions": [
                    {"name": "first", "variant_index": 0, "args": []},
                    {"name": "second", "args": []}
                ]
            })
            .to_string(),
            program_id_hex: "11".repeat(32),
            instruction: "first".to_owned(),
            ..Default::default()
        };

        let result = local_wallet_instruction_plan(serde_json::to_value(request)?);
        if result.is_ok() {
            bail!("partial external variant map reached an actionable plan");
        }
        let error = result
            .err()
            .map(|error| format!("{error:#}"))
            .unwrap_or_default();
        if !error.contains("instruction `second` must declare a u32 variant_index") {
            bail!("unexpected external variant map error: {error}");
        }
        Ok(())
    }

    #[test]
    fn preview_uses_explicit_external_variant_indices() -> Result<()> {
        #[derive(Serialize)]
        enum ReferenceInstruction {
            Transfer,
            NewFungibleDefinition,
            NewDefinitionWithMetadata,
            InitializeAccount,
            Burn,
            Mint,
            MintWithAuthority,
            PrintNft,
            SetAuthority(Option<AccountId>),
            SetAuthorityWithAuthority(Option<AccountId>),
        }

        let prefix = [
            ReferenceInstruction::Transfer,
            ReferenceInstruction::NewFungibleDefinition,
            ReferenceInstruction::NewDefinitionWithMetadata,
            ReferenceInstruction::InitializeAccount,
            ReferenceInstruction::Burn,
            ReferenceInstruction::Mint,
            ReferenceInstruction::MintWithAuthority,
        ];
        for (expected, instruction) in prefix.into_iter().enumerate() {
            let words = risc0_zkvm::serde::to_vec(&instruction).map_err(|error| {
                anyhow::anyhow!("failed to serialize reference instruction: {error}")
            })?;
            if words.first().copied() != Some(expected as u32) {
                bail!("unexpected reference variant index for prefix instruction {expected}");
            }
        }

        let idl = json!({
            "name": "token",
            "instruction_type": "token_core::Instruction",
            "instructions": [
                {"name": "transfer", "variant_index": 0, "args": []},
                {"name": "new_fungible_definition", "variant_index": 1, "args": []},
                {"name": "new_definition_with_metadata", "variant_index": 2, "args": []},
                {"name": "initialize_account", "variant_index": 3, "args": []},
                {"name": "burn", "variant_index": 4, "args": []},
                {"name": "mint", "variant_index": 5, "args": []},
                {"name": "mint_with_authority", "variant_index": 6, "args": []},
                {
                    "name": "set_authority",
                    "variant_index": 8,
                    "args": [{"name": "new_authority", "type": {"option": "account_id"}}]
                },
                {
                    "name": "set_authority_with_authority",
                    "variant_index": 9,
                    "args": [{"name": "new_authority", "type": {"option": "account_id"}}]
                },
                {"name": "print_nft", "variant_index": 7, "args": []}
            ]
        })
        .to_string();
        let cases = [
            ("print_nft", BTreeMap::new(), ReferenceInstruction::PrintNft),
            (
                "set_authority",
                BTreeMap::from([("new_authority".to_owned(), "none".to_owned())]),
                ReferenceInstruction::SetAuthority(None),
            ),
            (
                "set_authority_with_authority",
                BTreeMap::from([("new_authority".to_owned(), "none".to_owned())]),
                ReferenceInstruction::SetAuthorityWithAuthority(None),
            ),
        ];

        for (instruction, args, expected) in cases {
            let request = LocalWalletInstructionRequest {
                idl_json: idl.clone(),
                program_id_hex: "11".repeat(32),
                instruction: instruction.to_owned(),
                args,
                ..Default::default()
            };
            let report = local_wallet_instruction_preview(serde_json::to_value(request)?)?;
            let expected_words = risc0_zkvm::serde::to_vec(&expected).map_err(|error| {
                anyhow::anyhow!("failed to serialize reference instruction: {error}")
            })?;
            if report.instruction_words != expected_words {
                bail!(
                    "{instruction} words differ from explicit external variant mapping: {:?} != {:?}",
                    report.instruction_words,
                    expected_words
                );
            }
        }
        Ok(())
    }

    #[test]
    fn instruction_plan_rejects_args_missing_schema_fields() -> Result<()> {
        for (arg, expected) in [
            (
                json!({"type": "u32"}),
                "instruction `create` has an IDL argument missing its name",
            ),
            (
                json!({"name": "value"}),
                "instruction `create` argument `value` is missing its type",
            ),
        ] {
            let request = LocalWalletInstructionRequest {
                idl_json: json!({
                    "name": "sample",
                    "instructions": [{"name": "create", "args": [arg]}]
                })
                .to_string(),
                program_id_hex: "11".repeat(32),
                instruction: "create".to_owned(),
                ..Default::default()
            };

            let result = local_wallet_instruction_plan(serde_json::to_value(request)?);
            if result.is_ok() {
                bail!("malformed argument schema reached an actionable plan");
            }
            let error = result
                .err()
                .map(|error| format!("{error:#}"))
                .unwrap_or_default();
            if !error.contains(expected) {
                bail!("unexpected malformed schema error: {error}");
            }
        }
        Ok(())
    }

    #[test]
    fn blank_instruction_plan_bootstraps_instruction_choices() -> Result<()> {
        let mut request = sample_request(&format!("Private/0x{}", "33".repeat(32)));
        request.idl_json = json!({
            "name": "sample",
            "instruction_type": "external::Instruction",
            "instructions": [
                {
                    "name": "set_value",
                    "accounts": [{"name": "target", "signer": true}],
                    "args": [{"name": "value", "type": "u32"}]
                },
                {
                    "name": "close",
                    "accounts": [{"name": "target", "signer": true}],
                    "args": []
                }
            ]
        })
        .to_string();
        request.instruction.clear();
        request.program_binary = "/tmp/stale-program.bin".to_owned();

        let report = local_wallet_instruction_plan(serde_json::to_value(request)?)?;

        if !report.instruction.is_empty()
            || report.instructions != ["set_value", "close"]
            || !report.accounts.is_empty()
            || !report.args.is_empty()
            || report.private_mode
            || report.program_binary_required
            || report.inputs_complete
        {
            bail!("blank plan did not return selector bootstrap state");
        }
        Ok(())
    }
}

#[cfg(all(test, not(feature = "local-wallet-runtime")))]
mod basecamp_build_tests {
    use anyhow::{Context as _, Result, bail};
    use serde_json::json;

    use super::local_wallet_instruction_submit;

    #[tokio::test]
    async fn instruction_submission_does_not_fall_back_to_a_local_wallet_runtime() -> Result<()> {
        let error = local_wallet_instruction_submit(json!({}), json!({}))
            .await
            .err()
            .context("Basecamp build unexpectedly accepted local instruction submission")?;
        if !error
            .to_string()
            .contains("use a Basecamp wallet provider that supports typed instruction signing")
        {
            bail!("unexpected Basecamp instruction submission error: {error:#}");
        }
        Ok(())
    }
}
