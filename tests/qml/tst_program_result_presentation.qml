import QtQuick
import QtTest
import "../../qml/state/programs/ProgramResultPresentation.js" as ProgramResultPresentation

TestCase {
    id: testRoot

    name: "ProgramResultPresentation"

    QtObject {
        id: root

        property var responseValue: null

        function numberText(value) { return String(value) }
        function valueText(value) { return String(value) }
    }

    function test_program_file_summary_uses_presenter_hash_helper() {
        root.responseValue = {
            path: "/tmp/program.bin",
            bytecode_len: 282360,
            program_id_hex: "f614e573eb6feeebc7d20ab75293f017cdae83694871bd65ff0314e0824fba01",
            program_id_base58: "HZbmvE7dNLyvNvtjtkfXRaAeN5UqXMAxdFHz5oEphqGC",
            deployment_tx_hash: "7c7bd41c1a34ea094969319fbc16a01f82e1fd47201d4f4700c0422ddbba393c"
        }

        compare(ProgramResultPresentation.responseProgramText(root), "f614e573...4fba01")
        compare(ProgramResultPresentation.responseProgramDelta(root), "282360 bytes")
        const rows = ProgramResultPresentation.programFileRows(root)
        compare(rows.length, 5)
        compare(rows[4].linkKind, "transaction")
        compare(rows[4].value, root.responseValue.deployment_tx_hash)
    }

    function test_loader_inspection_and_submission_only_link_reported_transactions() {
        const binary = {
            path: "/tmp/program.elf",
            bytecode_len: 282360,
            program_id_hex: "f614e573eb6feeebc7d20ab75293f017cdae83694871bd65ff0314e0824fba01",
            program_id_base58: "HZbmvE7dNLyvNvtjtkfXRaAeN5UqXMAxdFHz5oEphqGC",
            segment_count: 3
        }
        root.responseValue = binary
        compare(ProgramResultPresentation.responseProgramText(root), "f614e573...4fba01")
        compare(ProgramResultPresentation.responseProgramDelta(root), "282360 bytes")
        const rows = ProgramResultPresentation.programFileRows(root)
        compare(rows.find(row => row.label === "Segment accounts required").value, "3")
        verify(!rows.some(row => row.linkKind === "transaction"))
        verify(!ProgramResultPresentation.isProgramFile({ program_id_hex: binary.program_id_hex }))

        const deployment = Object.assign({}, binary, { program_account_id: "header" })
        root.responseValue = deployment
        const pending = ProgramResultPresentation.programFileRows(root)
        compare(pending.find(row => row.linkKind === "account").value, "header")
        verify(!pending.some(row => row.linkKind === "transaction"))

        root.responseValue = Object.assign({}, deployment, { deployment_tx_hash: "header-hash" })
        const submitted = ProgramResultPresentation.programFileRows(root)
        compare(submitted.find(row => row.linkKind === "transaction").value, "header-hash")
    }

    function test_loader_confirmation_names_the_payers_for_all_transactions() {
        const deployment = { segments: ["one", "two"] }
        compare(ProgramResultPresentation.deploymentFeeText(deployment),
                "Each segment account and the header account pay their own fee.")
        deployment.payer = "Public/funded"
        compare(ProgramResultPresentation.deploymentFeeText(deployment),
                "Public/funded pays the fees for all 3 transactions.")
    }
}
