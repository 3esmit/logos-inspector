.import "../../utils/UiFormat.js" as UiFormat

function deployProgramOperationDetail(value) {
    const report = value || {}
    const program = String(report.program_id_base58 || report.program_id_hex || "")
    const tx = String(report.deployment_tx_hash || "")
    if (program.length > 0 && tx.length > 0) {
        return qsTr("%1, tx %2").arg(UiFormat.shortHash(program)).arg(UiFormat.shortHash(tx))
    }
    if (tx.length > 0) {
        return qsTr("tx %1").arg(UiFormat.shortHash(tx))
    }
    return qsTr("submitted")
}

function idlInstructionOperationDetail(value) {
    const report = value || {}
    const tx = String(report.tx_hash || report.txHash || "")
    if (tx.length > 0) {
        return qsTr("%1 %2, tx %3")
            .arg(String(report.mode || "tx"))
            .arg(String(report.instruction || "instruction"))
            .arg(UiFormat.shortHash(tx))
    }
    if (validMessageHex(report.message_hex)) {
        return qsTr("%1 %2, %3 Borsh byte(s)")
            .arg(String(report.mode || "preview"))
            .arg(String(report.instruction || "instruction"))
            .arg(report.message_hex.length / 2)
    }
    const words = Array.isArray(report.instruction_words) ? report.instruction_words.length : 0
    return qsTr("%1 %2, %3 word(s)")
        .arg(String(report.mode || "preview"))
        .arg(String(report.instruction || "instruction"))
        .arg(words)
}

function validMessageHex(value) {
    return typeof value === "string" && value.length > 0
        && value.length % 2 === 0 && !/[^0-9a-fA-F]/.test(value)
}

// Preserve the two wire formats without guessing a fallback for malformed input.
function receiptPayload(words, messageHex, programAccountId) {
    if (messageHex !== undefined || programAccountId !== undefined) {
        if (!validMessageHex(messageHex) || typeof programAccountId !== "string"
                || !programAccountId.trim().length
                || (words !== undefined && (!Array.isArray(words) || words.length))) {
            return null
        }
        return { messageHex: messageHex, programAccountId: programAccountId }
    }
    if (!Array.isArray(words) || !words.length) {
        return null
    }
    const normalized = []
    for (const value of words) {
        const word = Number(value)
        if (!Number.isFinite(word) || word < 0 || word > 4294967295 || Math.floor(word) !== word) {
            return null
        }
        normalized.push(word)
    }
    return { instructionWords: normalized }
}
