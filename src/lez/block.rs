use std::io::Cursor;

use anyhow::Result;
#[cfg(test)]
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use borsh::BorshDeserialize as _;
use common::block::{BedrockStatus, Block, BlockBody, BlockHeader};
use serde::Serialize;

use super::{TransactionSummary, legacy, summarize_transaction};

#[derive(Debug, Clone, Serialize)]
pub struct BlockSummary {
    pub block_id: u64,
    pub header_hash: String,
    pub parent_hash: String,
    pub timestamp: u64,
    pub bedrock_status: String,
    pub tx_count: usize,
    pub transactions: Vec<TransactionSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_warning: Option<String>,
}

#[cfg(test)]
pub(crate) fn decode_sequencer_block(encoded: &str) -> Result<BlockSummary> {
    let bytes = BASE64_STANDARD
        .decode(encoded)
        .map_err(|_| super::evidence_protocol_error("Sequencer block is not valid base64"))?;

    decode_sequencer_block_bytes(&bytes).map(|block| block.summary)
}

#[derive(Debug)]
pub(crate) struct VerifiedBlock {
    pub block_id: u64,
    pub hash: common::HashType,
    pub signature: Option<String>,
    pub summary: BlockSummary,
}

enum WireBlock {
    Current(Block),
    Legacy(legacy::Block),
}

impl WireBlock {
    fn parse(bytes: &[u8]) -> Result<Option<Self>> {
        let mut remaining = bytes;
        let current = Block::deserialize(&mut remaining);
        if remaining.is_empty()
            && let Ok(block) = current
        {
            return Ok(Some(Self::Current(block)));
        }
        let mut remaining = bytes;
        let legacy = legacy::Block::deserialize(&mut remaining);
        if remaining.is_empty()
            && let Ok(block) = legacy
        {
            return Ok(Some(Self::Legacy(block)));
        }
        if current.is_ok() || legacy.is_ok() {
            return Err(super::evidence_protocol_error(
                "Sequencer block has trailing bytes",
            ));
        }
        Ok(None)
    }

    fn valid_hash(&self) -> Result<bool> {
        match self {
            Self::Current(block) => Ok(block.recompute_hash() == block.header.hash),
            Self::Legacy(block) => Ok(block.recompute_hash()? == block.header.hash),
        }
    }

    fn verify(self) -> Result<VerifiedBlock> {
        if !self.valid_hash()? {
            return Err(hash_mismatch());
        }
        let (header, signature, summary) = match &self {
            Self::Current(block) => (&block.header, None, summarize_block(block)),
            Self::Legacy(block) => (
                &block.header,
                Some(block.signature.to_string()),
                block.summary()?,
            ),
        };
        Ok(VerifiedBlock {
            block_id: header.block_id,
            hash: header.hash,
            signature,
            summary,
        })
    }
}

/// Inscription classification distinguishes arbitrary data from a structurally
/// valid block with an invalid content hash. It never uses the header fallback.
pub(crate) fn sequencer_block_integrity(bytes: &[u8]) -> Result<Option<bool>> {
    let Ok(Some(block)) = WireBlock::parse(bytes) else {
        return Ok(None);
    };
    block.valid_hash().map(Some)
}

pub(crate) fn decode_sequencer_block_bytes(bytes: &[u8]) -> Result<VerifiedBlock> {
    WireBlock::parse(bytes)?
        .ok_or_else(|| super::evidence_protocol_error("Sequencer block has invalid layout"))?
        .verify()
}

pub(crate) fn decode_sequencer_block_summary_bytes(bytes: &[u8]) -> Result<BlockSummary> {
    if let Some(block) = WireBlock::parse(bytes)? {
        return Ok(block.verify()?.summary);
    }
    let mut reader = Cursor::new(bytes);
    let header = common::block::BlockHeader::deserialize_reader(&mut reader)
        .map_err(|_| super::evidence_protocol_error("Sequencer block has invalid header"))?;
    let transaction_count = u32::deserialize_reader(&mut reader).map_err(|_| {
        super::evidence_protocol_error("Sequencer block has invalid transaction count")
    })?;
    let transaction_count = usize::try_from(transaction_count).map_err(|_| {
        super::evidence_protocol_error("Sequencer block transaction count is too large")
    })?;
    Ok(BlockSummary {
        block_id: header.block_id,
        header_hash: header.hash.to_string(),
        parent_hash: header.prev_block_hash.to_string(),
        timestamp: header.timestamp,
        bedrock_status: "Unknown".to_owned(),
        tx_count: transaction_count,
        transactions: Vec::new(),
        decode_warning: Some(
            "Some Sequencer transactions could not be decoded; block header retained.".to_owned(),
        ),
    })
}

fn hash_mismatch() -> anyhow::Error {
    super::evidence_protocol_error("LEZ block content hash does not match its header")
}

pub(crate) fn verify_block_content_hash(block: &Block) -> Result<()> {
    if block.recompute_hash() != block.header.hash {
        return Err(hash_mismatch());
    }
    Ok(())
}

#[must_use]
pub fn summarize_block(block: &Block) -> BlockSummary {
    summarize_block_parts(&block.header, &block.body, &block.bedrock_status, None)
}

#[must_use]
fn summarize_block_parts(
    header: &BlockHeader,
    body: &BlockBody,
    bedrock_status: &BedrockStatus,
    decode_warning: Option<String>,
) -> BlockSummary {
    BlockSummary {
        block_id: header.block_id,
        header_hash: header.hash.to_string(),
        parent_hash: header.prev_block_hash.to_string(),
        timestamp: header.timestamp,
        bedrock_status: format!("{bedrock_status:?}"),
        tx_count: body.transactions.len(),
        transactions: body
            .transactions
            .iter()
            .map(summarize_transaction)
            .collect(),
        decode_warning,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::ensure;

    use super::*;

    const TESTNET_LEGACY_BLOCK_1234: &str = "0gQAAAAAAADgBr/57T2VP8TvanoE/U28V0Cdzfe66q1YCY203VHHaPZH+D0d+RhX4Qtz8m7atlbEG6J5XguGFqEPUWLQ8+1kb3u3+Z4BAADGt772EW9LB3inITN2BUfOdP8fHmTlcvpFP45NvGI01KYmibPzb/BkLygy6fTsHB4Oc4XoVVMp+k7Rp8xdjpgGAQAAAADiMVjm57Su7ujTA26v18dZ5R2KCU2Ce5JXELoh3v+PRgMAAAAvTEVaL0Nsb2NrUHJvZ3JhbUFjY291bnQvMDAwMDAwMS9MRVovQ2xvY2tQcm9ncmFtQWNjb3VudC8wMDAwMDEwL0xFWi9DbG9ja1Byb2dyYW1BY2NvdW50LzAwMDAwNTAAAAAAAgAAAG97t/meAQAAAAAAAAI=";

    fn current_block() -> Block {
        common::block::HashableBlockData {
            block_id: 172,
            prev_block_hash: common::HashType([9; 32]),
            timestamp: 42,
            transactions: vec![super::super::test_public_transaction()],
            receipts: vec![common::block::TransactionReceipt::EXEMPT],
        }
        .into_pending_block()
    }

    #[test]
    fn current_block_verifies_receipts_and_preserves_the_root_message() -> Result<()> {
        let mut block = current_block();
        let bytes = borsh::to_vec(&block)?;
        let verified = decode_sequencer_block_bytes(&bytes)?;
        ensure!(verified.signature.is_none());
        ensure!(verified.hash == block.header.hash);
        ensure!(verified.block_id == 172);
        ensure!(sequencer_block_integrity(&bytes)? == Some(true));
        let summary = verified.summary;
        let tx = summary
            .transactions
            .first()
            .ok_or_else(|| anyhow::anyhow!("transaction missing"))?;
        ensure!(tx.instruction_data.is_empty());
        ensure!(tx.message_bytes.as_deref() == Some([1, 2, 3].as_slice()));
        ensure!(tx.raw_signature_valid.is_none());
        let receipt = block
            .body
            .receipts
            .first_mut()
            .ok_or_else(|| anyhow::anyhow!("receipt missing"))?;
        receipt.success = false;
        let tampered = borsh::to_vec(&block)?;
        ensure!(decode_sequencer_block_summary_bytes(&tampered).is_err());
        ensure!(sequencer_block_integrity(&tampered)? == Some(false));
        Ok(())
    }

    #[test]
    fn decode_sequencer_block_fixture_without_warning() {
        let summary = decode_sequencer_block(TESTNET_LEGACY_BLOCK_1234);

        assert!(summary.is_ok(), "{summary:?}");
        let Ok(summary) = summary else {
            return;
        };
        assert_eq!(summary.block_id, 1234);
        assert_eq!(summary.tx_count, 1);
        assert_eq!(summary.transactions.len(), 1);
        assert_eq!(summary.header_hash.len(), 64);
        assert_eq!(summary.parent_hash.len(), 64);
        assert_eq!(
            summary.transactions.first().map(|tx| tx.kind.as_str()),
            Some("Public")
        );
        assert_eq!(summary.bedrock_status, "Finalized");
        assert!(summary.decode_warning.is_none());
    }

    #[test]
    fn malformed_body_retains_verified_header_fields_with_warning() -> Result<()> {
        let header = BlockHeader {
            block_id: 2480,
            prev_block_hash: common::HashType([1_u8; 32]),
            hash: common::HashType([2_u8; 32]),
            timestamp: 42,
        };
        let mut bytes = borsh::to_vec(&header)?;
        bytes.extend_from_slice(&1_u32.to_le_bytes());
        bytes.push(1);

        let summary = decode_sequencer_block_summary_bytes(&bytes)?;
        ensure!(summary.block_id == 2480, "header block id was lost");
        ensure!(summary.tx_count == 1, "raw transaction count was lost");
        ensure!(
            summary.transactions.is_empty(),
            "malformed tx was fabricated"
        );
        ensure!(
            summary.bedrock_status == "Unknown",
            "fallback status was not explicit"
        );
        ensure!(
            summary.decode_warning.is_some(),
            "fallback warning was lost"
        );
        Ok(())
    }

    #[test]
    fn trailing_bytes_are_rejected_before_header_fallback() -> Result<()> {
        let mut bytes = BASE64_STANDARD.decode(TESTNET_LEGACY_BLOCK_1234)?;
        bytes.push(0);

        let result = decode_sequencer_block_summary_bytes(&bytes);
        let error = result
            .err()
            .map(|error| error.to_string())
            .ok_or_else(|| anyhow::anyhow!("trailing block bytes were accepted"))?;
        ensure!(
            error == "Sequencer block has trailing bytes",
            "unexpected trailing-byte error: {error}"
        );
        Ok(())
    }

    #[test]
    fn block_content_verification_rejects_tampering() -> Result<()> {
        let mut legacy = BASE64_STANDARD.decode(TESTNET_LEGACY_BLOCK_1234)?;
        let timestamp_byte = legacy
            .get_mut(72)
            .ok_or_else(|| anyhow::anyhow!("legacy timestamp missing"))?;
        *timestamp_byte ^= 1;
        ensure!(decode_sequencer_block_summary_bytes(&legacy).is_err());
        ensure!(sequencer_block_integrity(&legacy)? == Some(false));
        let mut block = current_block();
        block.header.timestamp = block.header.timestamp.saturating_add(1);

        let result = verify_block_content_hash(&block);
        ensure!(
            result.is_err(),
            "tampered block passed content verification"
        );
        let error = result.err().map(|error| error.to_string());
        ensure!(
            error.as_deref() == Some("LEZ block content hash does not match its header"),
            "tampered block returned unstable error"
        );
        let tampered_bytes = borsh::to_vec(&block)?;
        let summary_result = decode_sequencer_block_summary_bytes(&tampered_bytes);
        ensure!(
            summary_result.is_err(),
            "tampered fully decoded block was downgraded to a header-only summary"
        );
        Ok(())
    }
}
