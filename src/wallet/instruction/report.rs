use super::{
    LocalWalletInstructionReport, ResolvedInstructionAccount,
    model::{InstructionPayload, PreparedInstruction},
};
use crate::wallet::unix_time_text;

pub(super) fn report_from_prepared(
    prepared: PreparedInstruction,
    status: &str,
    tx_hash: Option<String>,
    shared_secret_count: Option<usize>,
) -> LocalWalletInstructionReport {
    let submitted_at = tx_hash.as_ref().map(|_| unix_time_text());
    let (program_account_id, root_account, message_hex, instruction_words, size) =
        match prepared.payload {
            InstructionPayload::Actor {
                program,
                root,
                message,
            } => (
                Some(program.to_string()),
                prepared
                    .accounts
                    .get(root)
                    .map(|account| account.name.clone()),
                Some(hex::encode(&message)),
                Vec::new(),
                format!("{} Borsh byte(s)", message.len()),
            ),
            InstructionPayload::TestnetV02(words) => {
                let size = format!("{} RISC0 word(s)", words.len());
                (None, None, None, words, size)
            }
        };
    let operation_detail = instruction_operation_detail(
        prepared.mode.as_str(),
        &prepared.instruction,
        tx_hash.as_deref(),
        &size,
        status == "submitted" && prepared.mode.as_str() == "private",
    );
    LocalWalletInstructionReport {
        source: "local_wallet_direct".to_owned(),
        status: status.to_owned(),
        mode: prepared.mode.as_str().to_owned(),
        instruction: prepared.instruction,
        program_id_hex: prepared.program_id_hex,
        command: "wallet direct IDL instruction".to_owned(),
        operation_detail,
        program_binary_required: prepared.program_binary_required,
        program_binary: prepared.program_binary,
        fee_payer: prepared.fee_payer.map(|(privacy, account)| match privacy {
            super::model::AccountPrivacy::Public => format!("Public/{account}"),
            super::model::AccountPrivacy::Private => format!("Private/{account}"),
        }),
        accounts: prepared
            .accounts
            .into_iter()
            .map(|account| ResolvedInstructionAccount {
                name: account.name,
                account_id: account.account_id.to_string(),
                privacy: account.privacy.as_str().to_owned(),
                signer: account.signer,
                rest: account.rest,
                pda: account.pda.is_some(),
            })
            .collect(),
        args: prepared.args,
        program_account_id,
        root_account,
        message_hex,
        instruction_words_hex: instruction_words
            .iter()
            .map(|word| format!("{word:08x}"))
            .collect(),
        instruction_words,
        tx_hash,
        shared_secret_count,
        private_sync_pending: status == "submitted" && prepared.mode.as_str() == "private",
        submitted_at,
    }
}

fn instruction_operation_detail(
    mode: &str,
    instruction: &str,
    tx_hash: Option<&str>,
    size: &str,
    private_sync_pending: bool,
) -> String {
    if let Some(tx_hash) = tx_hash.filter(|value| !value.is_empty()) {
        let detail = format!("{mode} {instruction}, tx {}", short_hash(tx_hash));
        return if private_sync_pending {
            format!("{detail}; private sync pending")
        } else {
            detail
        };
    }
    format!("{mode} {instruction}, {size}")
}

fn short_hash(value: &str) -> String {
    let value = value.trim();
    if value.len() <= 18 {
        return value.to_owned();
    }
    format!("{}...{}", &value[..10], &value[value.len() - 6..])
}
