//! LEZ v0.2 indexer JSON. Reconstruct the old Borsh payload before checking its
//! hash. A v0.4 actor call cannot stand in for an image id and RISC Zero words.

use anyhow::Result;
use indexer_service_protocol as rpc;
use lee::{AccountId, ProgramId, PublicKey, Signature};
use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::Value;

use super::{Block, BlockHeader, HashType, PrivateMessage, PublicMessage, Transaction, Witnesses};
use crate::lez::{AccountReport, TransactionSummary, evidence_protocol_error};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexedBlock {
    header: Header,
    body: Body,
    bedrock_status: rpc::BedrockStatus,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    block_id: u64,
    prev_block_hash: HashType,
    hash: HashType,
    timestamp: u64,
    signature: Signature,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    transactions: Vec<IndexedTransaction>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum IndexedTransaction {
    Public {
        hash: HashType,
        message: PublicMessage,
        witness_set: WitnessSet,
    },
    PrivacyPreserving {
        hash: HashType,
        message: Box<IndexedPrivateMessage>,
        witness_set: WitnessSet,
    },
    ProgramDeployment {
        hash: HashType,
        message: DeploymentMessage,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WitnessSet {
    signatures_and_public_keys: Vec<(Signature, rpc::PublicKey)>,
    proof: Option<rpc::Proof>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeploymentMessage {
    #[serde(deserialize_with = "base64_bytes")]
    bytecode: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexedPrivateMessage {
    public_account_ids: Vec<AccountId>,
    nonces: Vec<u128>,
    public_post_states: Vec<Account>,
    encrypted_private_post_states: Vec<EncryptedState>,
    new_commitments: Vec<rpc::Commitment>,
    new_nullifiers: Vec<(rpc::Nullifier, rpc::CommitmentSetDigest)>,
    block_validity_window: (Option<u64>, Option<u64>),
    timestamp_validity_window: (Option<u64>, Option<u64>),
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Account {
    #[serde(deserialize_with = "program_id")]
    program_owner: ProgramId,
    balance: u128,
    #[serde(deserialize_with = "account_data")]
    data: Vec<u8>,
    nonce: u128,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EncryptedState {
    ciphertext: rpc::Ciphertext,
    epk: rpc::EphemeralPublicKey,
    view_tag: u8,
}

fn base64_bytes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    STANDARD
        .decode(String::deserialize(deserializer)?)
        .map_err(D::Error::custom)
}

fn account_data<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let data = base64_bytes(deserializer)?;
    // v0.2 lee_core::account::data::DATA_MAX_LENGTH.
    if data.len() > super::ACCOUNT_DATA_MAX_LENGTH {
        return Err(D::Error::custom("account data exceeds 100 KiB"));
    }
    Ok(data)
}

pub(in crate::lez) fn account_report(value: &Value, id: AccountId) -> Result<AccountReport> {
    let account = Account::deserialize(value)
        .map_err(|_| evidence_protocol_error("Indexer account has invalid legacy layout"))?;
    super::account_report(
        super::LegacyAccount {
            program_owner: account.program_owner,
            balance: account.balance,
            data: account.data,
            nonce: account.nonce,
        },
        id,
    )
}

pub(super) fn program_id<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ProgramId, D::Error> {
    // The old RPC encodes the eight little-endian words as one Base58 string.
    let bytes = rpc::AccountId::deserialize(deserializer)?.value;
    borsh::from_slice(&bytes).map_err(D::Error::custom)
}

fn invalid_transaction() -> anyhow::Error {
    evidence_protocol_error("Indexer transaction has invalid legacy layout")
}

impl IndexedPrivateMessage {
    fn into_message(self) -> Result<PrivateMessage> {
        if [self.block_validity_window, self.timestamp_validity_window]
            .iter()
            .any(|(start, end)| matches!((start, end), (Some(lo), Some(hi)) if lo >= hi))
        {
            return Err(invalid_transaction());
        }
        Ok(PrivateMessage {
            public_account_ids: self.public_account_ids,
            nonces: self.nonces,
            public_post_states: self
                .public_post_states
                .into_iter()
                .map(|a| (a.program_owner, a.balance, a.data, a.nonce))
                .collect(),
            encrypted_private_post_states: self
                .encrypted_private_post_states
                .into_iter()
                .map(|s| (s.ciphertext.0, s.epk.0, s.view_tag))
                .collect(),
            new_commitments: self.new_commitments.into_iter().map(|c| c.0).collect(),
            new_nullifiers: self
                .new_nullifiers
                .into_iter()
                .map(|(n, root)| (n.0, root.0))
                .collect(),
            block_validity_window: self.block_validity_window,
            timestamp_validity_window: self.timestamp_validity_window,
        })
    }
}

impl WitnessSet {
    fn into_signatures(self) -> Result<Witnesses> {
        self.signatures_and_public_keys
            .into_iter()
            .map(|(signature, key)| {
                let key = PublicKey::try_from(key).map_err(|_| invalid_transaction())?;
                Ok((signature, key))
            })
            .collect()
    }
}

impl IndexedTransaction {
    fn into_transaction(self) -> Result<(HashType, Transaction)> {
        match self {
            Self::Public {
                hash,
                message,
                witness_set,
            } => {
                if witness_set.proof.is_some() {
                    return Err(invalid_transaction());
                }
                Ok((
                    hash,
                    Transaction::Public(message, witness_set.into_signatures()?),
                ))
            }
            Self::PrivacyPreserving {
                hash,
                message,
                mut witness_set,
            } => {
                let proof = witness_set.proof.take().ok_or_else(invalid_transaction)?;
                Ok((
                    hash,
                    Transaction::PrivacyPreserving(
                        Box::new(message.into_message()?),
                        witness_set.into_signatures()?,
                        proof.0,
                    ),
                ))
            }
            Self::ProgramDeployment { hash, message } => {
                Ok((hash, Transaction::ProgramDeployment(message.bytecode)))
            }
        }
    }
}

pub(in crate::lez) fn transaction(value: &Value) -> Result<(String, TransactionSummary)> {
    let (hash, transaction) = IndexedTransaction::deserialize(value)
        .map_err(|_| invalid_transaction())?
        .into_transaction()?;
    Ok((hash.to_string(), transaction.summary()?))
}

pub(in crate::lez) fn block(value: &Value) -> Result<Block> {
    let IndexedBlock {
        header,
        body,
        bedrock_status,
    } = IndexedBlock::deserialize(value)
        .map_err(|_| evidence_protocol_error("Indexer block has invalid legacy layout"))?;
    Ok(Block {
        header: BlockHeader {
            block_id: header.block_id,
            prev_block_hash: header.prev_block_hash,
            hash: header.hash,
            timestamp: header.timestamp,
        },
        signature: header.signature,
        // The caller checks every advertised transaction hash against its summary.
        transactions: body
            .transactions
            .into_iter()
            .map(|tx| tx.into_transaction().map(|(_, tx)| tx))
            .collect::<Result<_>>()?,
        bedrock_status: bedrock_status.into(),
    })
}
