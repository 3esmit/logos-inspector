//! Read-only Borsh layouts from the previous LEZ v0.2.0-rc6 SDK.
//! Its domain prefixes use LEE v0.3, independently of the LEZ release tag.
//! Keep these separate from the current SDK. In particular, inserting an empty
//! receipt list into an old block would change the bytes covered by its hash.

pub(super) mod indexer;

use anyhow::Result;
use borsh::{BorshDeserialize, BorshSerialize};
use common::{
    HashType,
    block::{BedrockStatus, BlockHeader},
};
use lee::{AccountId, ProgramId, PublicKey, Signature, program::Program};
use sha2::{Digest as _, Sha256};

use super::{
    AccountReport, BlockSummary, TransactionSummary, evidence_protocol_error, program_id_base58,
    program_id_hex,
};

const ACCOUNT_DATA_MAX_LENGTH: usize = 100 * 1024;

// The v0.2 sequencer serialized the native account directly. Only the
// indexer encoded the image id and account bytes as Base58 and Base64.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct LegacyAccount {
    program_owner: ProgramId,
    balance: u128,
    data: Vec<u8>,
    nonce: u128,
}

pub(super) fn sequencer_account_report(
    value: &serde_json::Value,
    id: AccountId,
) -> Result<AccountReport> {
    let account = <LegacyAccount as serde::Deserialize>::deserialize(value)
        .map_err(|_| evidence_protocol_error("Sequencer account has invalid legacy layout"))?;
    if account.data.len() > ACCOUNT_DATA_MAX_LENGTH {
        return Err(evidence_protocol_error(
            "Sequencer account data exceeds 100 KiB",
        ));
    }
    account_report(account, id)
}

fn account_report(account: LegacyAccount, id: AccountId) -> Result<AccountReport> {
    Ok(AccountReport {
        account_id: id.to_string(),
        account_id_base58: id.to_string(),
        account_id_hex: hex::encode(id.value()),
        account: serde_json::to_value(&account)?,
        balance: account.balance.to_string(),
        nonce: account.nonce.to_string(),
        owner_base58: program_id_base58(account.program_owner),
        owner_hex: program_id_hex(account.program_owner),
        data_hex: hex::encode(account.data),
        related_transactions: None,
        related_transactions_error: None,
    })
}

#[derive(BorshDeserialize)]
pub(super) struct Block {
    pub header: BlockHeader,
    pub signature: Signature,
    transactions: Vec<Transaction>,
    bedrock_status: BedrockStatus,
}

impl Block {
    pub fn recompute_hash(&self) -> Result<HashType> {
        let data = borsh::to_vec(&(
            self.header.block_id,
            self.header.prev_block_hash,
            self.header.timestamp,
            &self.transactions,
        ))?;
        let prefix: &[u8; 32] = b"/LEE/v0.3/Message/Block/\0\0\0\0\0\0\0\0";
        Ok(HashType(
            Sha256::new()
                .chain_update(prefix)
                .chain_update(data)
                .finalize()
                .into(),
        ))
    }

    pub fn summary(&self) -> Result<BlockSummary> {
        Ok(BlockSummary {
            block_id: self.header.block_id,
            header_hash: self.header.hash.to_string(),
            parent_hash: self.header.prev_block_hash.to_string(),
            timestamp: self.header.timestamp,
            bedrock_status: format!("{:?}", self.bedrock_status),
            tx_count: self.transactions.len(),
            transactions: self
                .transactions
                .iter()
                .map(Transaction::summary)
                .collect::<Result<_>>()?,
            decode_warning: None,
        })
    }
}

type Witnesses = Vec<(Signature, PublicKey)>;

#[derive(BorshDeserialize, BorshSerialize)]
pub(super) enum Transaction {
    Public(PublicMessage, Witnesses),
    PrivacyPreserving(Box<PrivateMessage>, Witnesses, Vec<u8>),
    ProgramDeployment(Vec<u8>),
}

#[derive(BorshDeserialize, BorshSerialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PublicMessage {
    #[serde(deserialize_with = "indexer::program_id")]
    program_id: ProgramId,
    account_ids: Vec<AccountId>,
    nonces: Vec<u128>,
    instruction_data: Vec<u32>,
}

#[derive(Clone, BorshDeserialize, BorshSerialize)]
pub(super) struct PrivateMessage {
    public_account_ids: Vec<AccountId>,
    nonces: Vec<u128>,
    public_post_states: Vec<(ProgramId, u128, Vec<u8>, u128)>,
    encrypted_private_post_states: Vec<(Vec<u8>, Vec<u8>, u8)>,
    new_commitments: Vec<[u8; 32]>,
    new_nullifiers: Vec<([u8; 32], [u8; 32])>,
    block_validity_window: (Option<u64>, Option<u64>),
    timestamp_validity_window: (Option<u64>, Option<u64>),
}

impl Transaction {
    pub fn summary(&self) -> Result<TransactionSummary> {
        // The transaction id excludes the outer LeeTransaction variant tag.
        let encoded = borsh::to_vec(self)?;
        let (_, payload) = encoded
            .split_first()
            .ok_or_else(|| super::evidence_protocol_error("Missing legacy transaction kind"))?;
        let mut summary = TransactionSummary {
            hash: hex::encode(Sha256::digest(payload)),
            kind: String::new(),
            program_id_hex: None,
            program_account_id: None,
            account_ids: Vec::new(),
            nonces: Vec::new(),
            instruction_data: Vec::new(),
            message_bytes: None,
            bytecode_len: None,
            raw_signature_valid: None,
            message_prehash: None,
            prehash_signature_valid: None,
        };
        match self {
            Self::Public(message, witnesses) => {
                let prefix: &[u8; 32] = b"/LEE/v0.3/Message/Public/\0\0\0\0\0\0\0";
                let hash: [u8; 32] = Sha256::new()
                    .chain_update(prefix)
                    .chain_update(borsh::to_vec(message)?)
                    .finalize()
                    .into();
                let valid = witnesses
                    .iter()
                    .all(|(signature, key)| signature.is_valid_for(&hash, key));
                summary.kind = "Public".to_owned();
                summary.program_id_hex = Some(program_id_hex(message.program_id));
                summary.account_ids = message
                    .account_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                summary.nonces = message.nonces.iter().map(ToString::to_string).collect();
                summary.instruction_data = message.instruction_data.clone();
                summary.raw_signature_valid = Some(valid);
                summary.message_prehash = Some(hex::encode(hash));
                summary.prehash_signature_valid = Some(valid);
            }
            Self::PrivacyPreserving(message, _, _) => {
                summary.kind = "PrivacyPreserving".to_owned();
                summary.account_ids = message
                    .public_account_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                summary.nonces = message.nonces.iter().map(ToString::to_string).collect();
            }
            Self::ProgramDeployment(bytecode) => {
                summary.kind = "ProgramDeployment".to_owned();
                summary.program_id_hex = Program::new(bytecode.clone().into())
                    .ok()
                    .map(|program| program_id_hex(program.id()));
                summary.bytecode_len = Some(bytecode.len());
            }
        }
        Ok(summary)
    }
}

// v0.2 signers carried the public key directly, before rotating signing keys.
pub(super) fn signer_account_id(key: &PublicKey) -> AccountId {
    let prefix: &[u8; 32] = b"/LEE/v0.3/AccountId/Public/\0\0\0\0\0";
    AccountId::new(
        Sha256::new()
            .chain_update(prefix)
            .chain_update(key.value())
            .finalize()
            .into(),
    )
}
