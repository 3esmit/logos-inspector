import QtQuick
import QtQuick.Controls.Basic
import QtTest
import "../../qml/features/wallet/pages"
import "../../qml/services"
import "../../qml/state"
import "../../qml/theme"
import "fixtures"

TestCase {
    id: testRoot

    name: "LocalWalletPage"
    when: windowShown
    width: 900
    height: 700

    BridgeHostFixture {
        id: fakeHost
    }

    BridgeClient {
        id: bridgeClient

        host: fakeHost
    }

    Theme {
        id: theme
    }

    AppModel {
        id: model

        bridge: bridgeClient
        localWalletTab: "controls"
        walletBinary: "/usr/bin/wallet"
        walletHome: "/tmp/wallet-home"
    }

    ApplicationWindow {
        id: testWindow

        width: testRoot.width
        height: testRoot.height
        visible: true
        color: theme.background

        ScrollView {
            id: pageScroll

            anchors.fill: parent
            contentWidth: availableWidth
            contentHeight: page.implicitHeight

            LocalWalletPage {
                id: page

                theme: theme
                model: model
                width: pageScroll.availableWidth
            }
        }
    }

    function init() {
        fakeHost.reset()
        model.shell.busy = false
        model.localWalletTab = "controls"
        model.walletStateLoaded = true
        model.walletBinary = "/usr/bin/wallet"
        model.walletHome = "/tmp/wallet-home"
        model.localWalletStatus = readyWalletStatus()
        model.walletCreatePrivacy = "public"
        model.walletCreateLabel = ""
        model.walletSendFrom = ""
        model.walletSendTo = ""
        model.walletSendToKeys = ""
        model.walletSendToNpk = ""
        model.walletSendToVpk = ""
        model.walletSendToInitialKey = ""
        model.walletSendToIdentifier = ""
        model.walletSendAmount = ""
        model.walletAdvancedCommand = ""
        model.walletPublicKeyProbe = ""
        model.bedrockWalletBalanceTip = ""
        model.bedrockWalletBalanceValue = null
        model.bedrockWalletBalanceError = ""
        model.localWalletOperations = []
        model.runtimeOperationHistory = []
        closeAllPopups()
        pageScroll.contentItem.contentY = 0
    }

    function compareArgs(actual, expected) {
        verify(actual !== null)
        compare(actual.length, expected.length)
        for (let i = 0; i < expected.length; ++i) {
            compare(actual[i], expected[i])
        }
    }

    function closeAllPopups() {
        const names = ["privateSyncConfirm", "createAccountConfirm", "sendTransactionConfirm", "readIncomingConfirm", "advancedWalletConfirm"]
        for (let i = 0; i < names.length; ++i) {
            const popup = findChild(page, names[i])
            if (popup) {
                popup.close()
            }
        }
    }

    function waitForChild(parent, objectName) {
        let child = null
        tryVerify(function () {
            child = findChild(parent, objectName)
            return child !== null
        })
        verify(!!child, "Object exists")
        return child
    }

    function configureWalletProfile() {
        model.walletStateLoaded = true
        model.walletBinary = "/usr/bin/wallet"
        model.walletHome = "/tmp/wallet-home"
        model.localWalletStatus = readyWalletStatus()
    }

    function readyWalletStatus() {
        return {
            status: "ok",
            home_source: "profile",
            readiness: {
                wallet_binary_ready: true,
                wallet_home_ready: true,
                wallet_config_ready: true,
                wallet_storage_ready: true,
                command_ready: true,
                accounts_ready: true,
                instruction_submit_ready: true,
                backup_encryption_ready: true
            }
        }
    }

    function configureWalletOperation(operation) {
        configureWalletProfile()
        switch (operation) {
        case "send":
            model.walletSendFrom = "Public/source"
            model.walletSendTo = "Private/recipient"
            model.walletSendAmount = "37"
            break
        case "advanced":
            model.walletAdvancedCommand = "account get --account-id Public/abc"
            break
        default:
            break
        }
    }

    function openWalletConfirmation(operation, tab, buttonName, popupName) {
        configureWalletOperation(operation)
        model.localWalletTab = tab

        // The asynchronous tab can expose a button before its layout is ready.
        tryCompare(waitForChild(page, "localWalletTabLoader"), "status", Loader.Ready)
        verify(waitForPolish(testWindow))
        const button = waitForChild(page, buttonName)
        const popup = waitForChild(page, popupName)
        compare(popup.opened, false)
        verify(button.enabled)
        verify(button.visible && button.width > 0 && button.height > 0)
        const center = button.mapToItem(page, button.width / 2, button.height / 2)
        pageScroll.contentItem.contentY = Math.max(0, Math.min(
            pageScroll.contentHeight - pageScroll.availableHeight,
            center.y - pageScroll.availableHeight / 2))
        const point = button.mapToItem(testWindow.contentItem, button.width / 2, button.height / 2)
        verify(testWindow.contentItem.contains(point))

        mouseClick(button, button.width / 2, button.height / 2)
        tryCompare(popup, "opened", true)
        return popup
    }

    function test_wallet_actions_open_expected_confirmation_popups_data() {
        return [
            { tag: "create account", operation: "create", tab: "controls", buttonName: "createAccountButton", popupName: "createAccountConfirm", title: qsTr("Create account") },
            { tag: "send transaction", operation: "send", tab: "controls", buttonName: "sendTransactionButton", popupName: "sendTransactionConfirm", title: qsTr("Send transaction") },
            { tag: "read incoming", operation: "read", tab: "controls", buttonName: "readIncomingButton", popupName: "readIncomingConfirm", title: qsTr("Read incoming") },
            { tag: "advanced command", operation: "advanced", tab: "controls", buttonName: "advancedWalletButton", popupName: "advancedWalletConfirm", title: qsTr("Run wallet command") },
            { tag: "private sync", operation: "sync", tab: "privateSync", buttonName: "privateSyncButton", popupName: "privateSyncConfirm", title: qsTr("Sync private wallet") }
        ]
    }

    function test_wallet_actions_open_expected_confirmation_popups(data) {
        const popup = openWalletConfirmation(data.operation, data.tab, data.buttonName, data.popupName)
        tryCompare(popup, "title", data.title)
    }

    function test_operations_tab_mouse_selects_operations_page() {
        let operationsTab = null
        tryVerify(function () {
            operationsTab = findAccessibleByName(page, qsTr("Operations"))
            return operationsTab !== null
        })
        verify(!!operationsTab, "Object exists")
        compare(operationsTab.Accessible.role, Accessible.PageTab)

        mouseClick(operationsTab, operationsTab.width / 2, operationsTab.height / 2)

        tryCompare(model, "localWalletTab", "operations")
        tryCompare(operationsTab, "checked", true)
    }

    function test_operations_tab_gives_multiline_error_its_own_bounded_row() {
        const detail = "wallet binary cannot read configured wallet home\nCaused by: invalid type: map, expected a string\nline three must remain inside this operation\nline four must be elided instead of overlapping the next row"
        model.localWalletOperations = [{
            time: "12:34:56",
            label: qsTr("Profile status"),
            status: "down",
            detail: detail
        }]
        model.localWalletTab = "operations"

        let row = null
        tryVerify(function () {
            row = findChild(page, "walletOperationRow")
            return row !== null && row.visible
        })
        verify(!!row, "Object exists")
        tryVerify(function () {
            return row.height > 40
        })
        verify(row.height < 96)
        compare(
            row.Accessible.description,
            qsTr("%1. %2").arg("12:34:56").arg(detail)
        )
    }

    function test_submitted_transaction_row_keeps_full_id_copyable() {
        const transactionId = "ab".repeat(32)
        model.localWalletOperations = [{
            time: "12:34:56",
            label: qsTr("Send transaction"),
            status: "submitted",
            detail: "tx abcd...wxyz",
            transaction_id: transactionId
        }]
        model.localWalletTab = "operations"

        let row = null
        tryVerify(function () {
            row = findChild(page, "walletOperationRow")
            return row !== null && row.visible
        })
        verify(!!row, "Operation row exists")
        compare(row.transactionId, transactionId)

        let detail = null
        tryVerify(function () {
            detail = findObjectByName(row, "walletOperationTransactionDetail")
            return detail !== null && detail.visible
        })
        verify(!!detail, "Transaction detail exists")
        compare(detail.copyText, transactionId)

        let copy = null
        tryVerify(function () {
            copy = findAccessibleByName(row,
                qsTr("Copy full submitted transaction ID %1").arg(transactionId))
            return copy !== null
        })
        verify(!!copy, "Copy action exists")
        compare(copy.Accessible.role, Accessible.Button)
        compare(copy.Accessible.description,
            qsTr("Copies the complete submitted transaction ID."))
    }

    function test_accepting_create_account_popup_calls_model_command() {
        model.walletCreatePrivacy = "private"
        model.walletCreateLabel = "receiver"
        fakeHost.responses = {
            localWalletCreateAccount: {
                ok: true,
                value: {
                    source: "local_wallet_cli",
                    status: "created",
                    command: "wallet account new private",
                    account_id: "Private/abc123"
                },
                text: "OK",
                error: ""
            }
        }

        const popup = openWalletConfirmation("create", "controls", "createAccountButton", "createAccountConfirm")
        const confirmButton = waitForChild(popup.contentItem, "confirmButton")
        verify(confirmButton.enabled)

        mouseClick(confirmButton, confirmButton.width / 2, confirmButton.height / 2)
        tryCompare(popup, "opened", false)
        tryVerify(function () {
            return fakeHost.calls.some(function (call) {
                return call.method === "localWalletCreateAccount"
            })
        })

        const calls = fakeHost.calls.filter(function (call) {
            return call.method === "localWalletCreateAccount"
        })
        compare(calls.length, 1)
        compare(calls[0].args[1], "private")
        compare(calls[0].args[2], "receiver")
        compare(calls[0].args[3], "confirm-create-account")
        tryCompare(model, "walletCreateLabel", "")
        tryVerify(function () {
            return model.localWalletOperations.length === 1
                && model.localWalletOperations[0].label === qsTr("Create account")
                && model.localWalletOperations[0].status === "created"
        })
    }

    function test_bedrock_balance_json_exposes_exact_accessible_text() {
        const publicKey = "26".repeat(32)
        model.walletPublicKeyProbe = publicKey
        model.bedrockWalletBalanceValue = {
            address: publicKey,
            balance: 1000,
            notes: { "note-id": 1000 },
            tip: "ab".repeat(32)
        }
        model.localWalletTab = "bedrockNotes"

        const balanceText = waitForChild(page, "bedrockBalanceJson")
        tryCompare(balanceText, "visible", true)
        const expected = page.balanceJson()
        compare(balanceText.text, expected)
        compare(balanceText.Accessible.role, Accessible.StaticText)
        compare(
            balanceText.Accessible.name,
            qsTr("Bedrock REST balance response: %1").arg(expected)
        )
    }

    function test_profile_incompatibility_exposes_complete_actionable_detail() {
        const detail = "wallet home configured; wallet binary responded; wallet binary cannot read configured wallet home: incompatible wallet storage schema"
        model.localWalletStatus = {
            status: "down",
            detail: detail,
            readiness: {
                command_ready: false,
                accounts_ready: false
            }
        }
        model.localWalletTab = "profiles"

        const message = waitForChild(page, "walletProfileReadinessMessage")
        tryCompare(message, "visible", true)
        compare(message.tone, "error")
        compare(message.title, qsTr("Profile not ready"))
        compare(message.message, detail)
        compare(
            message.Accessible.name,
            qsTr("%1. %2").arg(qsTr("Profile not ready")).arg(detail)
        )
    }

    function test_account_list_actions_require_account_readiness() {
        model.localWalletStatus = {
            status: "degraded",
            detail: "wallet accounts are unavailable",
            readiness: {
                command_ready: true,
                accounts_ready: false
            }
        }
        model.localWalletTab = "controls"

        const controlsButton = waitForChild(page, "controlsListAccountsButton")
        tryCompare(controlsButton, "visible", true)
        compare(controlsButton.enabled, false)

        model.localWalletTab = "lezAccounts"
        const accountsButton = waitForChild(page, "accountsListAccountsButton")
        tryCompare(accountsButton, "visible", true)
        compare(accountsButton.enabled, false)
    }

    function test_parse_wallet_command_line_preserves_backslash_paths() {
        compareArgs(
            page.parseWalletCommandLine("account import \"C:\\wallet\\recipient.keys\""),
            ["account", "import", "C:\\wallet\\recipient.keys"]
        )
        compareArgs(
            page.parseWalletCommandLine("account import C:\\wallet\\recipient.keys"),
            ["account", "import", "C:\\wallet\\recipient.keys"]
        )
    }

    function test_parse_wallet_command_line_keeps_targeted_escapes() {
        compareArgs(
            page.parseWalletCommandLine("account get --label Token\\ Label"),
            ["account", "get", "--label", "Token Label"]
        )
        compareArgs(
            page.parseWalletCommandLine("account get --label \"Token \\\"A\\\"\""),
            ["account", "get", "--label", "Token \"A\""]
        )
    }

    function test_short_text_keeps_middle_truncation() {
        compare(page.shortText("", 12), "-")
        compare(page.shortText("abcdefghijklmnopqrstuvwxyz", 12), "abcd...uvwxyz")
    }

    function findAccessibleByName(item, expectedName) {
        if (!item) {
            return null
        }
        if (item.Accessible && String(item.Accessible.name || "") === expectedName
                && item.visible) {
            return item
        }
        const children = item.children || []
        for (let index = 0; index < children.length; ++index) {
            const match = findAccessibleByName(children[index], expectedName)
            if (match) {
                return match
            }
        }
        return null
    }

    function findObjectByName(item, expectedName) {
        if (!item) {
            return null
        }
        if (String(item.objectName || "") === expectedName) {
            return item
        }
        const children = item.children || []
        for (let index = 0; index < children.length; ++index) {
            const match = findObjectByName(children[index], expectedName)
            if (match) {
                return match
            }
        }
        return null
    }
}
