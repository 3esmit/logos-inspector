use anyhow::{Context as _, Result};
use lee::AccountId;
use lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID;
use serde::Serialize;
use serde_json::{Value, json};

use super::indexer::{
    AccountTransactionSummary, summarize_indexer_transaction, with_account_direction,
};
#[cfg(test)]
use crate::decode_account_data_hex_with_idl;
use crate::{
    AccountIdlDecodeReport, parse_account_id,
    rpc::{raw_json_rpc, raw_json_rpc_optional_result},
};

#[derive(Debug, Clone, Serialize)]
pub struct AccountReport {
    pub account_id: String,
    pub account_id_base58: String,
    pub account_id_hex: String,
    pub account: Value,
    pub balance: String,
    pub nonce: String,
    pub owner_base58: String,
    pub owner_hex: String,
    pub data_hex: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_transactions: Option<Vec<AccountTransactionSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_transactions_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SequencerAccountIdlReport {
    pub account: AccountReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode: Option<AccountIdlDecodeReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_error: Option<String>,
}

pub async fn sequencer_account(endpoint: &str, account_id: &str) -> Result<Option<AccountReport>> {
    let id = parse_account_id(account_id)?;
    // v0.2 and v0.4 use the same method and account id but different result layouts.
    let response = raw_json_rpc(endpoint, "getAccount", json!([id]))
        .await
        .with_context(|| format!("failed to fetch sequencer account {account_id}"))?;
    sequencer_account_response(&response, id)
}

fn sequencer_account_response(response: &Value, id: AccountId) -> Result<Option<AccountReport>> {
    if response.get("error").is_some() {
        return Err(super::evidence_protocol_error(
            "Sequencer account read returned an RPC error",
        ));
    }
    let result = response.get("result").ok_or_else(|| {
        super::evidence_protocol_error("Sequencer account read omitted its result")
    })?;
    if result.is_null() {
        return Ok(None);
    }
    if result.get("program_owner").is_some() || result.get("balance").is_some() {
        return super::legacy::sequencer_account_report(result, id).map(Some);
    }
    let account = serde_json::from_value::<lee::Account>(result.clone())
        .map_err(|_| super::evidence_protocol_error("Sequencer account has invalid layout"))?;
    account_report(id, account).map(Some)
}

pub(crate) fn indexer_account_report(value: &Value, account_id: &str) -> Result<AccountReport> {
    let parsed_account_id = parse_account_id(account_id)?;
    if value.get("program_owner").is_some() || value.get("balance").is_some() {
        return super::legacy::indexer::account_report(value, parsed_account_id);
    }
    let account = serde_json::from_value::<indexer_service_protocol::Account>(value.clone())
        .map_err(|_| crate::lez::evidence_protocol_error("Indexer account has invalid layout"))?
        .into();
    account_report(parsed_account_id, account)
}

/// The local indexer supplies shard sizes, never the shard bytes. Only accept
/// this shape on the module transport, where full RPC evidence is unavailable.
pub(crate) fn indexer_module_account_report(
    value: &Value,
    account_id: &str,
) -> Result<AccountReport> {
    let Some(shards) = value.get("shards") else {
        return indexer_account_report(value, account_id);
    };
    let invalid =
        || super::evidence_protocol_error("Indexer module account has invalid shard evidence");
    let decimal = |key| {
        value
            .get(key)
            .and_then(Value::as_str)
            .and_then(|value| value.parse::<u128>().ok())
            .ok_or_else(invalid)
    };
    let balance = decimal("balance")?;
    let nonce = decimal("nonce")?;
    let mut programs = std::collections::BTreeSet::new();
    for shard in shards.as_array().ok_or_else(invalid)? {
        let program = shard
            .get("program_account_id")
            .and_then(Value::as_str)
            .and_then(|id| id.parse::<AccountId>().ok())
            .ok_or_else(invalid)?;
        let size = shard
            .get("data_size")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        if !programs.insert(program) || (program == NATIVE_TOKEN_PROGRAM_ID && size != 16) {
            return Err(invalid());
        }
    }
    if programs.contains(&NATIVE_TOKEN_PROGRAM_ID) != (balance != 0) {
        return Err(invalid());
    }
    let id = parse_account_id(account_id)?;
    Ok(AccountReport {
        account_id: id.to_string(),
        account_id_base58: id.to_string(),
        account_id_hex: hex::encode(id.value()),
        account: value.clone(),
        balance: balance.to_string(),
        nonce: nonce.to_string(),
        owner_base58: String::new(),
        owner_hex: String::new(),
        data_hex: String::new(),
        related_transactions: None,
        related_transactions_error: None,
    })
}

fn account_report(
    parsed_account_id: AccountId,
    account: lee_core::account::Account,
) -> Result<AccountReport> {
    let balance = account
        .data
        .native_balance()
        .map_err(|_| super::evidence_protocol_error("Account has an invalid native balance"))?;
    let account_json = serde_json::to_value(&account).context("failed to serialize account")?;
    // Preserve all actor states in account_json. Only populate the legacy
    // single-program projection when exactly one non-native actor owns data.
    let mut states = account
        .data
        .actor_states
        .iter()
        .filter(|(program, _)| **program != NATIVE_TOKEN_PROGRAM_ID);
    let (owner_base58, owner_hex, data_hex) = match (states.next(), states.next()) {
        (Some((program, data)), None) => (
            program.to_string(),
            hex::encode(program.value()),
            hex::encode(data),
        ),
        _ => (String::new(), String::new(), String::new()),
    };
    let account_id_base58 = parsed_account_id.to_string();
    let account_id_hex = hex::encode(parsed_account_id.value());
    Ok(AccountReport {
        account_id: account_id_base58.clone(),
        account_id_base58,
        account_id_hex,
        account: account_json,
        balance: balance.to_string(),
        nonce: account.nonce.0.to_string(),
        owner_base58,
        owner_hex,
        data_hex,
        related_transactions: None,
        related_transactions_error: None,
    })
}

pub async fn account_transactions_by_account(
    indexer_endpoint: &str,
    account_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<AccountTransactionSummary>> {
    let account_id = parse_account_id(account_id)?.to_string();
    let result = raw_json_rpc_optional_result(
        indexer_endpoint,
        "getTransactionsByAccount",
        json!([account_id.as_str(), offset, limit]),
    )
    .await
    .with_context(|| format!("failed to fetch transactions for account {account_id}"))?;
    if result.is_null() {
        return Ok(Vec::new());
    }
    let transactions = result
        .as_array()
        .context("getTransactionsByAccount result was not an array")?;
    Ok(transactions
        .iter()
        .enumerate()
        .map(|(index, transaction)| {
            summarize_account_transaction(transaction, offset + index, &account_id)
        })
        .collect())
}

#[cfg(test)]
fn account_report_with_optional_idl_decode(
    account: AccountReport,
    idl_json: &str,
    account_type: Option<&str>,
) -> SequencerAccountIdlReport {
    match decode_account_data_hex_with_idl(
        idl_json,
        account_type,
        &account.data_hex,
        Some(&account.account_id),
    ) {
        Ok(decode) => SequencerAccountIdlReport {
            account,
            decode: Some(decode),
            decode_error: None,
        },
        Err(error) => SequencerAccountIdlReport {
            account,
            decode: None,
            decode_error: Some(format!("{error:#}")),
        },
    }
}

pub(crate) fn summarize_account_transaction(
    value: &Value,
    index: usize,
    account_id: &str,
) -> AccountTransactionSummary {
    with_account_direction(summarize_indexer_transaction(value, index), account_id)
}

#[cfg(test)]
mod tests {
    use anyhow::{Result, bail};
    use lee::{AccountId, PublicKey};

    use super::*;

    #[test]
    fn sequencer_accounts_distinguish_missing_legacy_and_actor_state() -> Result<()> {
        let id = AccountId::new([9; 32]);
        anyhow::ensure!(sequencer_account_response(&json!({"result": null}), id)?.is_none());
        let actor = lee::Account::funded(u128::MAX);
        let modern = sequencer_account_response(&json!({"result": actor}), id)?
            .context("missing actor account")?;
        anyhow::ensure!(modern.balance == u128::MAX.to_string());
        let owner = [0x04030201_u32; 8];
        let old = json!({"program_owner":owner,"balance":u128::MAX,"data":[1,2],"nonce":u128::MAX});
        let report = sequencer_account_response(&json!({"result": old}), id)?
            .context("missing v0.2 account")?;
        anyhow::ensure!(report.account == old);
        anyhow::ensure!(report.owner_hex == "01020304".repeat(8));
        anyhow::ensure!(report.balance == u128::MAX.to_string());
        anyhow::ensure!(report.nonce == u128::MAX.to_string());
        anyhow::ensure!(report.data_hex == "0102");
        anyhow::ensure!(indexer_account_report(&old, &id.to_string()).is_err());

        let mut oversized = old.clone();
        *oversized
            .get_mut("data")
            .context("missing v0.2 account data")? = json!(vec![0_u8; 100 * 1024 + 1]);
        for invalid in [
            json!({}),
            json!({"result": null, "error":{"code":-1}}),
            json!({"result": oversized}),
            json!({"result":{"program_owner":owner,"balance":1,"data":"AQI=","nonce":2}}),
            json!({"result":{"program_owner":owner,"balance":1,"data":{"actor_states":{}},"nonce":2}}),
            json!({"result":{"program_owner":[1],"balance":1,"data":[],"nonce":2}}),
        ] {
            let error = sequencer_account_response(&invalid, id)
                .err()
                .context("accepted invalid account")?;
            anyhow::ensure!(
                crate::lez::is_evidence_protocol_error(&error),
                "expected account protocol error, got {error:#}"
            );
        }
        Ok(())
    }

    #[test]
    fn actor_accounts_expose_native_balance_and_keep_all_states() -> Result<()> {
        let id = AccountId::new([4; 32]);
        let program = AccountId::new([5; 32]);
        let account =
            lee::Account::funded(u128::MAX).with_actor_state(program, vec![0xab, 0x01].into());
        let indexed = indexer_service_protocol::Account::from(account.clone());
        let report = indexer_account_report(&serde_json::to_value(indexed)?, &id.to_string())?;
        anyhow::ensure!(report.balance == u128::MAX.to_string());
        anyhow::ensure!(report.owner_base58 == program.to_string());
        anyhow::ensure!(report.data_hex == "ab01");
        let account = account.with_actor_state(AccountId::new([6; 32]), vec![3].into());
        let multi = account_report(id, account)?;
        anyhow::ensure!(multi.owner_hex.is_empty() && multi.data_hex.is_empty());
        anyhow::ensure!(
            multi
                .account
                .pointer("/data/actor_states")
                .and_then(Value::as_object)
                .map(|states| states.len())
                == Some(3)
        );
        let malformed =
            lee::Account::default().with_actor_state(NATIVE_TOKEN_PROGRAM_ID, vec![0; 16].into());
        anyhow::ensure!(account_report(id, malformed).is_err());
        Ok(())
    }

    #[test]
    fn historical_v02_indexer_accounts_retain_image_and_idl_data() -> Result<()> {
        let id = AccountId::new([9; 32]).to_string();
        let owner = AccountId::new([1; 32]).to_string();
        let raw =
            json!({"balance":u128::MAX, "nonce":u128::MAX, "program_owner":owner, "data":"AQI="});
        let report = indexer_account_report(&raw, &id)?;
        anyhow::ensure!(report.balance == u128::MAX.to_string());
        anyhow::ensure!(report.nonce == u128::MAX.to_string());
        anyhow::ensure!(report.owner_base58 == owner);
        anyhow::ensure!(report.owner_hex == "01".repeat(32));
        anyhow::ensure!(report.data_hex == "0102");
        anyhow::ensure!(report.account.get("data") == Some(&json!([1, 2])));
        let mixed =
            json!({"balance":1, "nonce":2, "program_owner":owner, "data":{"actor_states":{}}});
        anyhow::ensure!(indexer_account_report(&mixed, &id).is_err());
        Ok(())
    }

    #[test]
    fn compact_accounts_validate_shard_sizes_without_inventing_data() -> Result<()> {
        let id = AccountId::new([9; 32]).to_string();
        let raw = json!({"nonce":"3", "balance":"42", "shards":[
            {"program_account_id": NATIVE_TOKEN_PROGRAM_ID.to_string(), "data_size":16},
            {"program_account_id": id, "data_size":19}
        ]});
        let report = indexer_module_account_report(&raw, &id)?;
        anyhow::ensure!(report.balance == "42");
        anyhow::ensure!(report.account == raw);
        anyhow::ensure!(report.data_hex.is_empty());
        anyhow::ensure!(indexer_account_report(&raw, &id).is_err());
        anyhow::ensure!(
            indexer_module_account_report(&json!({"nonce":"3","balance":"42","shards":[]}), &id)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn account_report_with_optional_idl_decode_preserves_account_when_decode_fails() {
        let account = AccountReport {
            account_id: "acct".to_owned(),
            account_id_base58: "acct".to_owned(),
            account_id_hex: "00".to_owned(),
            account: serde_json::json!({ "balance": "0" }),
            balance: "0".to_owned(),
            nonce: "0".to_owned(),
            owner_base58: "owner".to_owned(),
            owner_hex: "00".to_owned(),
            data_hex: "ff".to_owned(),
            related_transactions: Some(Vec::new()),
            related_transactions_error: None,
        };
        let idl = r#"{
            "accounts": [
                {
                    "name": "TooLong",
                    "type": {
                        "kind": "struct",
                        "fields": [
                            { "name": "amount", "type": "u64" }
                        ]
                    }
                }
            ]
        }"#;

        let report = account_report_with_optional_idl_decode(account, idl, Some("TooLong"));

        assert_eq!(report.account.account_id, "acct");
        assert!(report.decode.is_none());
        assert!(
            report
                .decode_error
                .as_deref()
                .is_some_and(|error| error.contains("failed to decode as `TooLong`"))
        );
    }

    #[test]
    fn summarize_account_transaction_marks_signer_outgoing() -> Result<()> {
        let key = lee::PrivateKey::try_new([1_u8; 32]).context("valid private key")?;
        let public_key = PublicKey::new_from_private_key(&key);
        let account_id = super::super::legacy::signer_account_id(&public_key).to_string();
        let raw = serde_json::json!({
            "Public": {
                "hash": "abcd",
                "message": {
                    "account_ids": [account_id.clone()],
                    "nonces": [1]
                },
                "witness_set": {
                    "signatures_and_public_keys": [[
                        "00".repeat(64),
                        public_key.to_string()
                    ]]
                }
            }
        });

        let summary = summarize_account_transaction(&raw, 0, &account_id);

        if summary.direction.as_deref() != Some("outgoing") {
            bail!("expected outgoing direction, got {:?}", summary.direction);
        }
        Ok(())
    }

    #[test]
    fn summarize_account_transaction_marks_touched_non_signer_incoming() -> Result<()> {
        let key = lee::PrivateKey::try_new([1_u8; 32]).context("valid private key")?;
        let public_key = PublicKey::new_from_private_key(&key);
        let account_id = AccountId::new([7_u8; 32]).to_string();
        let raw = serde_json::json!({
            "Public": {
                "hash": "abcd",
                "message": {
                    "account_ids": [account_id.clone()]
                },
                "witness_set": {
                    "signatures_and_public_keys": [[
                        "00".repeat(64),
                        public_key.to_string()
                    ]]
                }
            }
        });

        let summary = summarize_account_transaction(&raw, 0, &account_id);

        if summary.direction.as_deref() != Some("incoming") {
            bail!("expected incoming direction, got {:?}", summary.direction);
        }
        Ok(())
    }

    #[test]
    fn actor_account_membership_does_not_prove_incoming_direction() {
        let account = AccountId::new([7; 32]).to_string();
        let program = AccountId::new([8; 32]).to_string();
        let raw = json!({
            "type": "Public", "hash": "ab".repeat(32), "program_account_id": program,
            "accounts": [{"account_id": account, "program_account_id": program, "nonce": "0"}],
            "signature_count": 1, "instruction_data": "00", "fee": null
        });
        let summary = summarize_account_transaction(&raw, 0, &account);
        assert_eq!(summary.account_ids, [account]);
        assert!(summary.direction.is_none());
    }

    #[test]
    fn summarize_account_transaction_marks_compact_account_incoming() -> Result<()> {
        let account_id = AccountId::new([7_u8; 32]).to_string();
        let raw = serde_json::json!({
            "type": "Public",
            "hash": "abcd",
            "accounts": [
                { "account_id": account_id.clone(), "nonce": "4" }
            ]
        });

        let summary = summarize_account_transaction(&raw, 0, &account_id);

        if summary.direction.as_deref() != Some("incoming") {
            bail!("expected incoming direction, got {:?}", summary.direction);
        }
        Ok(())
    }

    #[test]
    fn account_report_serializes_loaded_empty_related_transactions() {
        let report = AccountReport {
            account_id: "acct-a".to_owned(),
            account_id_base58: "acct-a".to_owned(),
            account_id_hex: "00".to_owned(),
            account: serde_json::json!({}),
            balance: "0".to_owned(),
            nonce: "0".to_owned(),
            owner_base58: "owner".to_owned(),
            owner_hex: "00".to_owned(),
            data_hex: String::new(),
            related_transactions: Some(Vec::new()),
            related_transactions_error: None,
        };

        let value = serde_json::to_value(report);

        assert!(value.is_ok(), "{value:?}");
        let Ok(value) = value else {
            return;
        };
        assert_eq!(
            value.get("related_transactions"),
            Some(&serde_json::json!([]))
        );
    }
}
