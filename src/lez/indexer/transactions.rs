use std::collections::BTreeSet;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use lee::{PublicKey, SignedTransaction as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::transactions::TransactionSummary;
use crate::{
    enum_payload, normalize_account_id_text, normalize_program_id_hex, value_list_strings,
    value_to_string,
};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AccountTransactionSummary {
    pub index: usize,
    pub hash: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_id_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_bytes: Option<Vec<u8>>,
    pub account_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signer_account_ids: Vec<String>,
    pub nonces: Vec<String>,
    pub instruction_data: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transfer_outputs: Vec<TransactionTransferOutputSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytecode_len: Option<usize>,
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct TransactionTransferOutputSummary {
    pub recipient: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<String>,
}

impl From<&AccountTransactionSummary> for TransactionSummary {
    fn from(summary: &AccountTransactionSummary) -> Self {
        Self {
            hash: summary.hash.clone(),
            kind: summary.kind.clone(),
            program_id_hex: summary.program_id_hex.clone(),
            program_account_id: summary.program_account_id.clone(),
            message_bytes: summary.message_bytes.clone(),
            account_ids: summary.account_ids.clone(),
            nonces: summary.nonces.clone(),
            instruction_data: summary.instruction_data.clone(),
            bytecode_len: summary.bytecode_len,
            raw_signature_valid: None,
            message_prehash: None,
            prehash_signature_valid: None,
        }
    }
}

pub(crate) fn summarize_indexer_transaction(
    value: &Value,
    index: usize,
) -> AccountTransactionSummary {
    if let Some(kind) = compact_transaction_kind(value) {
        let program_account_id = value
            .get("program_account_id")
            .and_then(Value::as_str)
            .and_then(normalize_account_id_text);
        let message_bytes = program_account_id
            .as_ref()
            .and_then(|_| value.get("instruction_data")?.as_str())
            .and_then(|encoded| hex::decode(encoded).ok());
        return AccountTransactionSummary {
            index,
            hash: value
                .get("hash")
                .map(value_to_string)
                .unwrap_or_else(|| "-".to_owned()),
            kind,
            direction: None,
            program_id_hex: value
                .get("program_id")
                .map(value_to_string)
                .map(|program_id| normalize_program_id_hex(&program_id).unwrap_or(program_id)),
            account_ids: compact_transaction_account_field_strings(value, "account_id"),
            signer_account_ids: transaction_signer_account_ids(value),
            nonces: compact_transaction_account_field_strings(value, "nonce"),
            instruction_data: if program_account_id.is_some() {
                Vec::new()
            } else {
                value_list_u32(value.get("instruction_data"))
            },
            program_account_id,
            message_bytes,
            transfer_outputs: summarize_transfer_outputs(value),
            bytecode_len: value_usize(value.get("bytecode_size")),
            raw: value.clone(),
        };
    }

    if let Ok(indexed) =
        serde_json::from_value::<indexer_service_protocol::Transaction>(value.clone())
    {
        let hash = indexed.hash().to_string();
        if let Ok(transaction) = common::transaction::LeeTransaction::try_from(indexed) {
            let summary = crate::lez::summarize_transaction(&transaction);
            let nonces = match &transaction {
                common::transaction::LeeTransaction::Public(tx) => tx.nonces(),
                common::transaction::LeeTransaction::PrivacyPreserving(tx) => tx.nonces(),
            };
            return AccountTransactionSummary {
                index,
                hash,
                kind: summary.kind,
                direction: None,
                program_id_hex: summary.program_id_hex,
                program_account_id: summary.program_account_id,
                message_bytes: summary.message_bytes,
                account_ids: summary.account_ids,
                signer_account_ids: nonces.keys().map(ToString::to_string).collect(),
                nonces: summary.nonces,
                instruction_data: summary.instruction_data,
                transfer_outputs: summarize_transfer_outputs(value),
                bytecode_len: summary.bytecode_len,
                raw: value.clone(),
            };
        }
    }

    let (kind, payload) = enum_payload(value);
    let empty = Value::Null;
    let message = payload.get("message").unwrap_or(&empty);
    let bytecode_len = message.get("bytecode").and_then(|bytecode| match bytecode {
        Value::Array(items) => Some(items.len()),
        Value::String(value) => BASE64_STANDARD.decode(value).ok().map(|bytes| bytes.len()),
        _ => None,
    });
    AccountTransactionSummary {
        index,
        hash: payload
            .get("hash")
            .map(value_to_string)
            .unwrap_or_else(|| "-".to_owned()),
        kind: kind.to_owned(),
        direction: None,
        program_account_id: None,
        message_bytes: None,
        program_id_hex: message
            .get("program_id")
            .map(value_to_string)
            .map(|program_id| normalize_program_id_hex(&program_id).unwrap_or(program_id)),
        account_ids: indexer_transaction_account_ids(message),
        signer_account_ids: transaction_signer_account_ids(payload),
        nonces: value_list_strings(message.get("nonces")),
        instruction_data: value_list_u32(message.get("instruction_data")),
        transfer_outputs: summarize_transfer_outputs(value),
        bytecode_len,
        raw: value.clone(),
    }
}

pub(super) fn is_legacy_rpc_transaction(value: &Value) -> bool {
    let (kind, payload) = enum_payload(value);
    kind == "ProgramDeployment"
        || payload
            .pointer("/witness_set/signatures_and_public_keys")
            .is_some()
        || payload.pointer("/message/program_id").is_some()
        || payload.pointer("/message/instruction_data").is_some()
        || payload.pointer("/message/public_account_ids").is_some()
}

pub(crate) fn verified_indexer_transaction_summary(
    value: &Value,
    expected_hash: &str,
) -> anyhow::Result<TransactionSummary> {
    let (advertised_hash, summary) = if is_legacy_rpc_transaction(value) {
        crate::lez::legacy::indexer::transaction(value)?
    } else {
        let indexed = indexer_service_protocol::Transaction::deserialize(value).map_err(|_| {
            crate::lez::evidence_protocol_error("Indexer transaction has invalid layout")
        })?;
        let hash = indexed.hash().to_string();
        let transaction: common::transaction::LeeTransaction =
            indexed.try_into().map_err(|_| {
                crate::lez::evidence_protocol_error("Indexer transaction conversion failed")
            })?;
        (hash, crate::lez::summarize_transaction(&transaction))
    };
    let requested_hash = crate::parse_hash(expected_hash, "transaction hash")?.to_string();
    if advertised_hash != summary.hash || requested_hash != summary.hash {
        return Err(crate::lez::evidence_protocol_error(
            "Indexer transaction content hash does not match requested hash",
        ));
    }
    Ok(summary)
}

pub(crate) fn validated_indexer_module_transaction_summary(
    value: &Value,
    expected_hash: &str,
) -> anyhow::Result<TransactionSummary> {
    let indexed = validated_compact_indexer_transaction(value, 0)?;
    let advertised_hash = crate::parse_hash(&indexed.hash, "indexed transaction hash")?;
    let requested_hash = crate::parse_hash(expected_hash, "transaction hash")?;
    if advertised_hash != requested_hash {
        return Err(crate::lez::evidence_protocol_error(
            "Indexer module transaction hash does not match requested hash",
        ));
    }
    Ok((&indexed).into())
}

pub(super) fn validated_compact_indexer_transaction(
    value: &Value,
    index: usize,
) -> anyhow::Result<AccountTransactionSummary> {
    let Some(kind) = compact_transaction_kind(value) else {
        return Err(compact_transaction_error());
    };
    let Some(hash) = value.get("hash").and_then(Value::as_str) else {
        return Err(compact_transaction_error());
    };
    crate::parse_hash(hash, "indexed transaction hash").map_err(|_| compact_transaction_error())?;

    match kind.as_str() {
        "Public" => validate_compact_public_transaction(value)?,
        "PrivacyPreserving" => validate_compact_private_transaction(value)?,
        "ProgramDeployment" => validate_compact_program_deployment(value)?,
        _ => return Err(compact_transaction_error()),
    }
    Ok(summarize_indexer_transaction(value, index))
}

fn validate_compact_public_transaction(value: &Value) -> anyhow::Result<()> {
    if let Some(program) = value.get("program_account_id") {
        validate_compact_accounts(value)?;
        if program
            .as_str()
            .and_then(normalize_account_id_text)
            .is_none()
            || value.get("program_id").is_some()
            || value
                .get("accounts")
                .and_then(Value::as_array)
                .is_none_or(|accounts| {
                    accounts.iter().any(|account| {
                        account
                            .get("program_account_id")
                            .and_then(Value::as_str)
                            .and_then(normalize_account_id_text)
                            .is_none()
                    })
                })
            || value
                .get("instruction_data")
                .and_then(Value::as_str)
                .and_then(|encoded| hex::decode(encoded).ok())
                .is_none()
            || compact_u64(value.get("signature_count")).is_none()
        {
            return Err(compact_transaction_error());
        }
        let fee = value.get("fee").ok_or_else(compact_transaction_error)?;
        if !fee.is_null()
            && (fee
                .get("payer")
                .and_then(Value::as_str)
                .and_then(normalize_account_id_text)
                .is_none()
                || compact_u64(fee.get("gas_limit")).is_none()
                || compact_u64(fee.get("tip")).is_none()
                || compact_u128(fee.get("max_fee")).is_none())
        {
            return Err(compact_transaction_error());
        }
        return Ok(());
    }
    let program_id = value
        .get("program_id")
        .and_then(Value::as_str)
        .ok_or_else(compact_transaction_error)?;
    normalize_program_id_hex(program_id).map_err(|_| compact_transaction_error())?;
    validate_compact_accounts(value)?;
    let instruction_data = value
        .get("instruction_data")
        .and_then(Value::as_array)
        .ok_or_else(compact_transaction_error)?;
    if !instruction_data.iter().all(|word| {
        word.as_u64()
            .and_then(|word| u32::try_from(word).ok())
            .is_some()
    }) || compact_u64(value.get("signature_count")).is_none()
    {
        return Err(compact_transaction_error());
    }
    Ok(())
}

fn validate_compact_private_transaction(value: &Value) -> anyhow::Result<()> {
    validate_compact_accounts(value)?;
    let fields: &[&str] = if value.get("private_actions_count").is_some() {
        &["private_actions_count", "signature_count", "proof_size"]
    } else {
        &[
            "new_commitments_count",
            "nullifiers_count",
            "encrypted_states_count",
            "signature_count",
            "proof_size",
        ]
    };
    let counts_are_valid = fields
        .iter()
        .all(|field| compact_u64(value.get(*field)).is_some());
    let validity_start = compact_u64(value.get("validity_window_start"));
    let validity_end = compact_u64(value.get("validity_window_end"));
    if !counts_are_valid
        || validity_start.is_none()
        || validity_end.is_none()
        || validity_start > validity_end
    {
        return Err(compact_transaction_error());
    }
    Ok(())
}

fn validate_compact_program_deployment(value: &Value) -> anyhow::Result<()> {
    if compact_u64(value.get("bytecode_size")).is_none() {
        return Err(compact_transaction_error());
    }
    Ok(())
}

fn validate_compact_accounts(value: &Value) -> anyhow::Result<()> {
    let accounts = value
        .get("accounts")
        .and_then(Value::as_array)
        .ok_or_else(compact_transaction_error)?;
    if accounts.iter().any(|account| {
        account
            .get("account_id")
            .and_then(Value::as_str)
            .and_then(normalize_account_id_text)
            .is_none()
            || compact_u128(account.get("nonce")).is_none()
    }) {
        return Err(compact_transaction_error());
    }
    Ok(())
}

fn compact_u64(value: Option<&Value>) -> Option<u64> {
    value.and_then(|value| {
        value
            .as_u64()
            .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
    })
}

fn compact_u128(value: Option<&Value>) -> Option<u128> {
    value.and_then(|value| {
        value
            .as_number()
            .and_then(serde_json::Number::as_u128)
            .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
    })
}

fn compact_transaction_error() -> anyhow::Error {
    crate::lez::evidence_protocol_error("Indexer module transaction has invalid compact evidence")
}

pub(crate) fn with_account_direction(
    mut summary: AccountTransactionSummary,
    account_id: &str,
) -> AccountTransactionSummary {
    let Some(normalized_account_id) = normalize_account_id_text(account_id) else {
        return summary;
    };
    if summary.signer_account_ids.iter().any(|signer| {
        normalize_account_id_text(signer).as_deref() == Some(normalized_account_id.as_str())
    }) {
        summary.direction = Some("outgoing".to_owned());
    // The official compact module response gives a signature count and
    // padded nonces. Neither identifies which accounts actually signed.
    } else if summary.raw.get("signature_count").is_none()
        && summary.account_ids.iter().any(|account| {
            normalize_account_id_text(account).as_deref() == Some(normalized_account_id.as_str())
        })
    {
        summary.direction = Some("incoming".to_owned());
    }
    summary
}

fn indexer_transaction_account_ids(message: &Value) -> Vec<String> {
    let mut account_ids = value_list_strings(message.get("account_ids"));
    for account_id in value_list_strings(message.get("public_account_ids")) {
        if !account_ids.iter().any(|value| value == &account_id) {
            account_ids.push(account_id);
        }
    }
    account_ids
}

fn compact_transaction_kind(value: &Value) -> Option<String> {
    value
        .get("type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(ToOwned::to_owned)
}

fn compact_transaction_account_field_strings(value: &Value, field: &str) -> Vec<String> {
    value
        .get("accounts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|account| account.get(field))
        .map(value_to_string)
        .collect()
}

fn value_list_u32(value: Option<&Value>) -> Vec<u32> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                item.as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .or_else(|| item.as_str().and_then(parse_u32_text))
            })
            .collect(),
        Some(Value::String(value)) => value.split(',').filter_map(parse_u32_text).collect(),
        Some(value) => value
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .into_iter()
            .collect(),
        None => Vec::new(),
    }
}

fn value_usize(value: Option<&Value>) -> Option<usize> {
    value
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|value| value.trim().parse().ok()))
        })
        .and_then(|value| usize::try_from(value).ok())
}

fn parse_u32_text(value: &str) -> Option<u32> {
    value.trim().parse().ok()
}

fn transaction_signer_account_ids(payload: &Value) -> Vec<String> {
    let Some(signatures) = payload
        .get("witness_set")
        .and_then(|witness_set| witness_set.get("signatures_and_public_keys"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    signatures
        .iter()
        .filter_map(transaction_signature_public_key)
        .filter_map(|public_key| {
            // Full v0.2 indexer JSON uses Base64 keys, some summaries use hex.
            public_key.parse::<PublicKey>().ok().or_else(|| {
                let bytes = BASE64_STANDARD.decode(public_key).ok()?.try_into().ok()?;
                PublicKey::try_new(bytes).ok()
            })
        })
        .map(|public_key| crate::lez::legacy::signer_account_id(&public_key).to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn transaction_signature_public_key(signature: &Value) -> Option<String> {
    match signature {
        Value::Array(items) => items.get(1).map(value_to_string),
        Value::Object(object) => object
            .get("public_key")
            .or_else(|| object.get("publicKey"))
            .map(value_to_string),
        _ => None,
    }
}

pub(crate) fn summarize_transfer_outputs(value: &Value) -> Vec<TransactionTransferOutputSummary> {
    let mut outputs = Vec::new();
    collect_transfer_outputs(value, &mut outputs);
    outputs
}

fn collect_transfer_outputs(value: &Value, outputs: &mut Vec<TransactionTransferOutputSummary>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if transfer_outputs_key(key) {
                    if let Some(items) = value.as_array() {
                        outputs.extend(items.iter().filter_map(transaction_transfer_output));
                    }
                } else {
                    collect_transfer_outputs(value, outputs);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_transfer_outputs(item, outputs);
            }
        }
        _ => {}
    }
}

fn transaction_transfer_output(value: &Value) -> Option<TransactionTransferOutputSummary> {
    let Value::Object(object) = value else {
        return None;
    };
    let recipient = first_output_field(
        object,
        &[
            "recipient",
            "recipient_id",
            "recipientId",
            "account_id",
            "accountId",
            "to",
            "address",
            "public_key",
            "publicKey",
        ],
    )?;
    Some(TransactionTransferOutputSummary {
        recipient,
        amount: first_output_field(object, &["amount", "value", "quantity", "balance"]),
    })
}

fn first_output_field(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| object.get(*key))
        .map(value_to_string)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value != "null")
}

fn transfer_outputs_key(key: &str) -> bool {
    matches!(key, "outputs" | "transfer_outputs" | "transferOutputs")
}

#[cfg(test)]
mod tests {
    use anyhow::{Context as _, Result, bail};

    use crate::lez::programs::{program_id_base58, program_id_hex};

    use super::*;

    #[test]
    fn summarize_transfer_outputs_accepts_output_aliases() -> Result<()> {
        let raw = serde_json::json!({
            "nested": {
                "transferOutputs": [
                    { "accountId": "account-1", "quantity": "9" }
                ],
                "transfer_outputs": [
                    { "public_key": "key-2", "balance": 4 }
                ]
            }
        });

        let outputs = summarize_transfer_outputs(&raw);

        if outputs.len() != 2 {
            bail!("unexpected transfer output count: {}", outputs.len());
        }
        let first = outputs
            .first()
            .context("first transfer output is missing")?;
        let second = outputs
            .get(1)
            .context("second transfer output is missing")?;
        if first.recipient != "account-1" {
            bail!("unexpected first recipient: {}", first.recipient);
        }
        if first.amount.as_deref() != Some("9") {
            bail!("unexpected first amount: {:?}", first.amount);
        }
        if second.recipient != "key-2" {
            bail!("unexpected second recipient: {}", second.recipient);
        }
        if second.amount.as_deref() != Some("4") {
            bail!("unexpected second amount: {:?}", second.amount);
        }
        Ok(())
    }

    #[test]
    fn signed_sdk_transaction_uses_nonce_keys_as_signers_and_checks_root_bytes() -> Result<()> {
        use lee::{
            Actor, Authority, PublicTransaction, public_transaction,
            signature::{INITIAL_KEY_TYPE, PublicAccountSecret, Signer},
        };
        use lee_core::account::Nonce;

        let nonce = Nonce(u128::MAX - 1);
        let signer = Signer::new(
            &PublicAccountSecret::new([8; 32]),
            nonce,
            INITIAL_KEY_TYPE,
            INITIAL_KEY_TYPE,
        );
        let signer_id = signer.account_id();
        let actor = Actor::native_balance(signer_id);
        let message = public_transaction::Message::try_new_with_fees(
            actor,
            [(actor, Authority::Signer)],
            std::collections::BTreeMap::from([(signer_id, nonce)]),
            lee::native_token::Message::ReadState,
            lee::FeeDeclaration::new(signer_id, 50, 0, u128::MAX),
        )?;
        let witnesses = public_transaction::WitnessSet::sign(&message, &[3; 32], &[signer]);
        let transaction =
            common::transaction::LeeTransaction::Public(PublicTransaction::new(message, witnesses));
        let hash = transaction.hash().to_string();
        // Exercise JSON text parsing as well as the SDK conversion. Both
        // native numbers exceed u64 and must survive to reproduce the hash.
        let encoded =
            serde_json::to_string(&indexer_service_protocol::Transaction::from(transaction))?;
        let mut raw: Value = serde_json::from_str(&encoded)?;
        anyhow::ensure!(
            compact_u128(raw.pointer("/Public/message/fee/max_fee")) == Some(u128::MAX)
        );
        let verified = verified_indexer_transaction_summary(&raw, &hash)?;
        anyhow::ensure!(verified.message_bytes == Some(vec![2]));
        anyhow::ensure!(verified.nonces == vec![nonce.0.to_string()]);
        anyhow::ensure!(verified.raw_signature_valid.is_none());
        let indexed = with_account_direction(
            summarize_indexer_transaction(&raw, 0),
            &signer_id.to_string(),
        );
        anyhow::ensure!(indexed.direction.as_deref() == Some("outgoing"));
        anyhow::ensure!(indexed.signer_account_ids == vec![signer_id.to_string()]);
        anyhow::ensure!(TransactionSummary::from(&indexed) == verified);
        let mut mixed = raw.clone();
        mixed
            .pointer_mut("/Public/message")
            .and_then(Value::as_object_mut)
            .context("missing public message")?
            .insert("instruction_data".to_owned(), serde_json::json!([2]));
        anyhow::ensure!(verified_indexer_transaction_summary(&mixed, &hash).is_err());
        *raw.pointer_mut("/Public/message/root/message/0")
            .context("missing actor message")? = serde_json::json!(0);
        anyhow::ensure!(verified_indexer_transaction_summary(&raw, &hash).is_err());
        Ok(())
    }

    #[test]
    fn v02_witness_preserves_key_encoding_and_instruction_words() -> Result<()> {
        let account = "CntQ7q2MHGxso9ebbdv6XVYtzhKnGJYHnhYA1V6Aaxg5";
        let hash = "040ca08767997b8ba33dfe980ed2af8e70c2839e1462fd671e7bd033103693b1";
        let raw = serde_json::json!({"Public": {
            "hash": hash,
            "message": {
                "program_id": lee::AccountId::new([2; 32]),
                "account_ids": [account], "nonces": [7], "instruction_data": [0, 123]
            },
            "witness_set": {
                "signatures_and_public_keys": [["00".repeat(64), "eb5mfvncu6xVoGKVzocLBwKb/NstzijZWfKBWxb4F5g="]],
                "proof": null
            }
        }});
        let summary = verified_indexer_transaction_summary(&raw, hash)?;
        // Matching content hashes do not turn a bad witness into a valid signature.
        anyhow::ensure!(summary.raw_signature_valid == Some(false));
        let indexed = with_account_direction(summarize_indexer_transaction(&raw, 0), account);
        anyhow::ensure!(indexed.direction.as_deref() == Some("outgoing"));
        anyhow::ensure!(indexed.signer_account_ids == vec![account]);
        let report = crate::lez::inspect_transaction_summary_with_idl(
            &summary,
            r#"{"instructions":[{"name":"set","args":[{"name":"amount","type":"u32"}]}]}"#,
        )?;
        let decoded = report
            .decoded_instruction
            .context("missing legacy instruction")?;
        anyhow::ensure!(decoded.args.first().map(|field| field.value.as_str()) == Some("123"));
        anyhow::ensure!(decoded.program_id == "02".repeat(32));
        Ok(())
    }

    #[test]
    fn v02_private_and_deployment_hashes_cover_proof_and_bytecode() -> Result<()> {
        let hash = "90b5784f84a3e7a1c46bb08aa8da2a0a0b47dfb81ba114262f74b5cd8da5eadb";
        let mut private = serde_json::json!({"PrivacyPreserving": {
            "hash": hash,
            "message": {
                "public_account_ids": [lee::AccountId::new([1; 32])],
                "nonces": [7],
                "public_post_states": [{
                    "program_owner": lee::AccountId::new([2; 32]),
                    "balance": 5, "data": "AQI=", "nonce": 8
                }],
                "encrypted_private_post_states": [{"ciphertext": "AwQ=", "epk": "BQY=", "view_tag": 7}],
                "new_commitments": [BASE64_STANDARD.encode([3; 32])],
                "new_nullifiers": [[BASE64_STANDARD.encode([4; 32]), BASE64_STANDARD.encode([5; 32])]],
                "block_validity_window": [1, 42], "timestamp_validity_window": [null, null]
            },
            "witness_set": {"signatures_and_public_keys": [], "proof": "AQID"}
        }});
        let summary = verified_indexer_transaction_summary(&private, hash)?;
        anyhow::ensure!(summary.account_ids == vec![lee::AccountId::new([1; 32]).to_string()]);
        anyhow::ensure!(summary.nonces == vec!["7"]);
        for proof in [serde_json::json!("AA=="), Value::Null] {
            *private
                .pointer_mut("/PrivacyPreserving/witness_set/proof")
                .context("missing proof")? = proof;
            anyhow::ensure!(verified_indexer_transaction_summary(&private, hash).is_err());
        }
        let hash = "fb39ba6662126daedefd13a832f1878ef1cc49354fe8c99808f156ca6355bc35";
        let mut deployment = serde_json::json!({"ProgramDeployment": {
            "hash": hash, "message": {"bytecode": "AQIDBA=="}
        }});
        anyhow::ensure!(
            verified_indexer_transaction_summary(&deployment, hash)?.bytecode_len == Some(4)
        );
        *deployment
            .pointer_mut("/ProgramDeployment/message/bytecode")
            .context("missing bytecode")? = serde_json::json!("AQID");
        anyhow::ensure!(verified_indexer_transaction_summary(&deployment, hash).is_err());
        Ok(())
    }

    #[test]
    fn summarize_indexer_transaction_maps_public_payload() {
        let raw = serde_json::json!({
            "Public": {
                "hash": "abcd",
                "message": {
                    "program_id": "program-1",
                    "account_ids": ["acct-a", "acct-b"],
                    "nonces": [1, "2"],
                    "instruction_data": [3, "4"]
                }
            }
        });

        let summary = summarize_indexer_transaction(&raw, 7);

        assert_eq!(summary.index, 7);
        assert_eq!(summary.hash, "abcd");
        assert_eq!(summary.kind, "Public");
        assert_eq!(summary.program_id_hex.as_deref(), Some("program-1"));
        assert_eq!(summary.account_ids, vec!["acct-a", "acct-b"]);
        assert_eq!(summary.nonces, vec!["1", "2"]);
        assert_eq!(summary.instruction_data, vec![3, 4]);
        assert_eq!(summary.raw, raw);
    }

    #[test]
    fn summarize_indexer_transaction_maps_compact_public_payload() {
        let program_id = [1_u32; 8];
        let program_id_base58 = program_id_base58(program_id);
        let program_id_hex = program_id_hex(program_id);
        let raw = serde_json::json!({
            "type": "Public",
            "hash": "tx-public",
            "program_id": program_id_base58,
            "accounts": [
                { "account_id": "acct-a", "nonce": 1 },
                { "account_id": "acct-b", "nonce": "2" }
            ],
            "instruction_data": [3, "4"],
            "signature_count": 2
        });

        let summary = summarize_indexer_transaction(&raw, 2);

        assert_eq!(summary.index, 2);
        assert_eq!(summary.hash, "tx-public");
        assert_eq!(summary.kind, "Public");
        assert_eq!(
            summary.program_id_hex.as_deref(),
            Some(program_id_hex.as_str())
        );
        assert_eq!(summary.account_ids, vec!["acct-a", "acct-b"]);
        assert_eq!(summary.nonces, vec!["1", "2"]);
        assert_eq!(summary.instruction_data, vec![3, 4]);
        assert_eq!(summary.raw, raw);
    }

    #[test]
    fn validates_official_module_compact_transaction_identity() -> anyhow::Result<()> {
        let hash = "e2c0e3a95fda8489754a5994d350abcb96df5f231eb11d16fb64a63f0630bdae";
        let raw = serde_json::json!({
            "accounts": [{
                "account_id": "4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNU",
                "nonce": "0"
            }],
            "hash": hash,
            "instruction_data": [574796258, 415],
            "program_id": "884e693a302d57de1ac4c405ca5bea1df707d1de11d9f87de51b78845aa98e63",
            "signature_count": 0,
            "type": "Public"
        });

        let summary = validated_indexer_module_transaction_summary(&raw, hash)?;

        anyhow::ensure!(summary.hash == hash);
        anyhow::ensure!(
            validated_indexer_module_transaction_summary(&raw, &"00".repeat(32)).is_err(),
            "compact module transaction accepted a mismatched requested hash"
        );
        Ok(())
    }

    #[test]
    fn summarize_indexer_transaction_maps_compact_privacy_payload() {
        let raw = serde_json::json!({
            "type": "PrivacyPreserving",
            "hash": "tx-private",
            "accounts": [
                { "account_id": "acct-a", "nonce": "9" }
            ],
            "new_commitments_count": 3,
            "nullifiers_count": 1,
            "encrypted_states_count": 2,
            "validity_window_start": "10",
            "validity_window_end": "20",
            "signature_count": 1,
            "proof_size": 4096
        });

        let summary = summarize_indexer_transaction(&raw, 0);

        assert_eq!(summary.hash, "tx-private");
        assert_eq!(summary.kind, "PrivacyPreserving");
        assert_eq!(summary.account_ids, vec!["acct-a"]);
        assert_eq!(summary.nonces, vec!["9"]);
        assert!(summary.instruction_data.is_empty());
        assert_eq!(
            summary
                .raw
                .get("proof_size")
                .and_then(serde_json::Value::as_u64),
            Some(4096)
        );
    }

    #[test]
    fn summarize_indexer_transaction_maps_compact_program_deployment_payload() {
        let raw = serde_json::json!({
            "type": "ProgramDeployment",
            "hash": "tx-deploy",
            "bytecode_size": "1234"
        });

        let summary = summarize_indexer_transaction(&raw, 0);

        assert_eq!(summary.hash, "tx-deploy");
        assert_eq!(summary.kind, "ProgramDeployment");
        assert_eq!(summary.bytecode_len, Some(1234));
    }

    #[test]
    fn summarize_indexer_transaction_preserves_privacy_public_account_ids() {
        let raw = serde_json::json!({
            "PrivacyPreserving": {
                "hash": "tx-a",
                "message": {
                    "public_account_ids": ["account-111111111111"]
                }
            }
        });

        let summary = summarize_indexer_transaction(&raw, 0);

        assert_eq!(summary.account_ids, vec!["account-111111111111"]);
    }

    #[test]
    fn summarize_indexer_transaction_counts_decoded_bytecode_bytes() {
        let raw = serde_json::json!({
            "ProgramDeployment": {
                "hash": "tx-a",
                "message": {
                    "bytecode": "AQIDBA=="
                }
            }
        });

        let summary = summarize_indexer_transaction(&raw, 0);

        assert_eq!(summary.bytecode_len, Some(4));
    }
}
