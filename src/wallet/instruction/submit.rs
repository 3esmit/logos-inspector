use std::{
    collections::HashMap,
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
};

use ::wallet::{
    AccountIdentity, AccountMention, FeeParams, WalletCore, WalletSequencerClient,
    account::AccountIdWithPrivacy, config::WalletConfig,
};
use anyhow::{Context as _, Result, bail};
use common::config::BasicAuth;
use lee::{
    AccountId, Actor, ProgramId, privacy_preserving_transaction::circuit::ProgramCatalog,
    program::Program,
};
use lee_core::program::{PROGRAM_LOADER_ACCOUNT_ID, ProgramHeader};
use program_loader_core::LoaderActorState as _;
use url::Url;

use super::super::testnet_v02::{HelperAccount, HelperAccountPrivacy, SubmitPrivateIdlRequest};
use super::{
    LocalWalletInstructionRequest,
    model::{
        AccountPrivacy, InstructionMode, InstructionPayload, PreparedAccount, PreparedInstruction,
    },
};

pub(super) async fn submit_instruction(
    wallet_home: PathBuf,
    request: &LocalWalletInstructionRequest,
    prepared: &PreparedInstruction,
    sequencer_endpoint: Option<&str>,
) -> Result<(String, Option<usize>)> {
    let (program, root, message) = match &prepared.payload {
        InstructionPayload::TestnetV02(words) => {
            if prepared.mode != InstructionMode::Private {
                bail!("public submission requires programAccountId for the deployed LEZ program");
            }
            let config: serde_json::Value = serde_json::from_reader(BufReader::new(
                File::open(wallet_home.join("wallet_config.json"))
                    .context("failed to open local wallet configuration")?,
            ))
            .context("failed to parse local wallet configuration")?;
            if config.get("sequencer").is_some() {
                bail!("LEZ actor submission requires programAccountId for the deployed program");
            }
            // The isolated helper verifies both legacy program IDs before building a proof.
            return super::super::testnet_v02::submit_private_idl(SubmitPrivateIdlRequest {
                wallet_home,
                sequencer_endpoint: sequencer_endpoint.map(ToOwned::to_owned),
                expected_program_id: prepared.program_id,
                program_binary: PathBuf::from(&prepared.program_binary),
                dependency_binaries: request
                    .dependency_binaries
                    .iter()
                    .map(PathBuf::from)
                    .collect(),
                accounts: prepared.accounts.iter().map(helper_account).collect(),
                instruction_words: words.clone(),
            })
            .await
            .map(|(tx_hash, secret_count)| (tx_hash, Some(secret_count)));
        }
        InstructionPayload::Actor {
            program,
            root,
            message,
        } => (*program, *root, message.clone()),
    };

    let config_path = wallet_home.join("wallet_config.json");
    let storage_path = wallet_home.join("storage.json");
    if ::wallet::storage::Storage::is_encrypted(&storage_path)?
        && !super::super::profile::wallet_password_available()
    {
        bail!("encrypted wallet requires LEE_WALLET_PASSWORD for non-interactive signing");
    }
    let password = ::wallet::utils::read_password(&storage_path)?;
    let mut wallet = if let Some(endpoint) = sequencer_endpoint {
        // Build the client from the validated snapshot. WalletConfigOverrides logs the
        // entire nested Sequencer configuration (including credentials) at warning level.
        let targeted = targeted_wallet_config(&config_path, endpoint)?;
        let client = WalletCore::client_from_config(&targeted)?;
        let wallet = WalletCore::new_update_chain_with_client(
            config_path,
            storage_path,
            None,
            &password,
            client,
        )
        .context("failed to open local wallet state")?;
        verify_effective_target(wallet.config(), &targeted)?;
        wallet
    } else {
        WalletCore::new_update_chain(config_path, storage_path, None, &password)
            .context("failed to open local wallet state")?
    };
    drop(password);
    ensure_controlled_public_signers(&prepared.accounts, |account_id| {
        wallet
            .storage()
            .key_chain()
            .pub_account_secret(account_id)
            .is_some()
    })?;
    let mut accounts = prepared
        .accounts
        .iter()
        .map(|account| actor_mention(account, program, |id| wallet.resolve_private_account(id)))
        .collect::<Result<Vec<_>>>()?;
    if let Some(pinned) = wallet.config().zone_id {
        // WalletCore::zone() echoes a configured pin, so ask the selected Sequencer directly.
        let remote = wallet
            .client()
            .get_zone_id()
            .await
            .context("failed to verify the Sequencer zone against the wallet pin")?;
        verify_zone_pin(pinned.0, remote)?;
    }
    verify_deployment(&wallet, program, prepared.program_id).await?;

    match prepared.mode {
        InstructionMode::Public => {
            let tx_hash = wallet
                .send_pub_tx(accounts, root, message)
                .await
                .map_err(|error| anyhow::anyhow!("failed to submit public transaction: {error}"))?;
            Ok((tx_hash.to_string(), None))
        }
        InstructionMode::Private => {
            let fees = private_fee_params(prepared.fee_payer)?;
            if let Some(AccountIdWithPrivacy::Public(payer)) = fees.payer {
                include_public_fee_balance(&mut accounts, payer);
            }
            wallet.set_fee_params(fees);
            let privacy_circuit = wallet
                .get_program_ids()
                .await
                .context("failed to query the Sequencer program profile")?
                .get("privacy_preserving_circuit")
                .copied()
                .context("Sequencer did not report a privacy circuit program")?;
            if privacy_circuit != lee::PRIVACY_PRESERVING_CIRCUIT_ID {
                bail!(
                    "Sequencer privacy circuit is incompatible with the selected LEZ actor program"
                );
            }
            let catalog = load_program_with_dependencies(
                program,
                prepared.program_id,
                Path::new(&prepared.program_binary),
                &request.dependency_binaries,
            )?;
            for (&account_id, dependency) in &catalog.programs {
                if account_id != program {
                    verify_deployment(&wallet, account_id, dependency.program.id()).await?;
                }
            }
            let (tx_hash, shared_secrets) = wallet
                .send_privacy_preserving_tx(accounts, root, message, &catalog)
                .await
                .map_err(|error| {
                    anyhow::anyhow!("failed to submit privacy-preserving transaction: {error}")
                })?;
            Ok((tx_hash.to_string(), Some(shared_secrets.len())))
        }
    }
}

fn verify_zone_pin(pinned: [u8; 32], remote: [u8; 32]) -> Result<()> {
    if pinned != remote {
        bail!("selected Sequencer zone does not match the wallet's pinned zone");
    }
    Ok(())
}

// A public payer of a private proof must load its native balance for
// the reserve check. Append this read without changing the root position
// or granting the program authority over the native token actor.
fn include_public_fee_balance(accounts: &mut Vec<AccountMention>, payer: AccountId) {
    let balance = AccountIdentity::Public(payer)
        .balance()
        .without_authorization();
    if !accounts
        .iter()
        .any(|entry| entry.actor() == balance.actor())
    {
        accounts.push(balance);
    }
}

fn private_fee_params(payer: Option<(AccountPrivacy, AccountId)>) -> Result<FeeParams> {
    let (privacy, id) = payer.context("missing private transaction fee payer")?;
    Ok(FeeParams {
        payer: Some(match privacy {
            AccountPrivacy::Private => AccountIdWithPrivacy::Private(id),
            AccountPrivacy::Public => AccountIdWithPrivacy::Public(id),
        }),
        ..FeeParams::default()
    })
}

async fn verify_deployment<C: WalletSequencerClient>(
    wallet: &WalletCore<C>,
    program: AccountId,
    expected_id: ProgramId,
) -> Result<()> {
    let account = wallet
        .get_account_view(Actor::new(program, PROGRAM_LOADER_ACCOUNT_ID))
        .await?
        .context("deployed program account is missing")?;
    verify_program_header(
        account.data.actor_state(PROGRAM_LOADER_ACCOUNT_ID),
        expected_id,
    )
}

fn verify_program_header(bytes: &[u8], expected_id: ProgramId) -> Result<()> {
    let header = ProgramHeader::from_loader_actor_state(bytes)
        .context("deployed program account does not contain a program header")?;
    if header.image_id != expected_id {
        bail!("deployed program image differs from the selected program ID");
    }
    Ok(())
}

fn helper_account(account: &PreparedAccount) -> HelperAccount {
    HelperAccount {
        account_id: *account.account_id.value(),
        privacy: match account.privacy {
            AccountPrivacy::Public => HelperAccountPrivacy::Public,
            AccountPrivacy::Private => HelperAccountPrivacy::Private,
        },
        signer: account.signer,
    }
}

fn targeted_wallet_config(config_path: &Path, sequencer_endpoint: &str) -> Result<WalletConfig> {
    let target = validated_sequencer_endpoint(sequencer_endpoint)?;
    let file = File::open(config_path).context("failed to open local wallet configuration")?;
    let config: WalletConfig = serde_json::from_reader(BufReader::new(file))
        .context("failed to parse local wallet configuration")?;
    Ok(config_for_target(config, target))
}

fn config_for_target(mut config: WalletConfig, target: Url) -> WalletConfig {
    if config.sequencer.sequencer_addr.origin() != target.origin() {
        config.sequencer.basic_auth = None;
    }
    config.sequencer.sequencer_addr = target;
    config
}

fn verify_effective_target(reloaded: &WalletConfig, targeted: &WalletConfig) -> Result<()> {
    let effective = config_for_target(reloaded.clone(), targeted.sequencer.sequencer_addr.clone());
    if effective.zone_id != targeted.zone_id {
        bail!("wallet configuration changed while binding the Sequencer target");
    }
    verify_effective_basic_auth(
        effective.sequencer.basic_auth.as_ref(),
        targeted.sequencer.basic_auth.as_ref(),
    )
}

fn verify_effective_basic_auth(
    effective: Option<&BasicAuth>,
    expected: Option<&BasicAuth>,
) -> Result<()> {
    let matches = match (effective, expected) {
        (None, None) => true,
        (Some(effective), Some(expected)) => {
            effective.username == expected.username && effective.password == expected.password
        }
        _ => false,
    };
    if !matches {
        bail!("wallet configuration changed while binding the Sequencer target");
    }
    Ok(())
}

fn validated_sequencer_endpoint(value: &str) -> Result<Url> {
    let endpoint = Url::parse(value).context("verified Sequencer endpoint is not a valid URL")?;
    if endpoint.cannot_be_a_base() {
        bail!("verified Sequencer endpoint must be a hierarchical URL");
    }
    if endpoint.scheme() != "http" && endpoint.scheme() != "https" {
        bail!("verified Sequencer endpoint scheme must be http or https");
    }
    if endpoint.host().is_none() {
        bail!("verified Sequencer endpoint must include a host");
    }
    if !endpoint.username().is_empty() || endpoint.password().is_some() {
        bail!("verified Sequencer endpoint cannot contain authentication");
    }
    if endpoint.query().is_some() || endpoint.fragment().is_some() {
        bail!("verified Sequencer endpoint cannot contain a query or fragment");
    }
    Ok(endpoint)
}

fn actor_mention(
    account: &PreparedAccount,
    program: AccountId,
    resolve_private: impl FnOnce(AccountId) -> Option<AccountIdentity>,
) -> Result<AccountMention> {
    let identity = match (account.privacy, account.pda) {
        (AccountPrivacy::Public, Some(seed)) => AccountIdentity::PublicPda { program, seed },
        (AccountPrivacy::Public, None) if account.signer => {
            AccountIdentity::Public(account.account_id)
        }
        (AccountPrivacy::Public, None) => AccountIdentity::PublicNoSign(account.account_id),
        (AccountPrivacy::Private, _) => resolve_private(account.account_id).with_context(|| {
            format!(
                "private account `{}` is not held by the selected wallet",
                account.name
            )
        })?,
    };
    let mention = identity.select_program_actor_state(program);
    Ok(if account.signer {
        mention
    } else {
        mention.without_authorization()
    })
}

fn ensure_controlled_public_signers(
    accounts: &[PreparedAccount],
    mut has_signing_key: impl FnMut(lee::AccountId) -> bool,
) -> Result<()> {
    for account in accounts {
        if account.privacy != AccountPrivacy::Public || !account.signer {
            continue;
        }
        if !has_signing_key(account.account_id) {
            bail!(
                "Required public signer `{}` ({}) is not controlled by the selected local wallet. \
                 Import it or choose a locally controlled signer.",
                account.name,
                account.account_id,
            );
        }
    }
    Ok(())
}

fn load_program_with_dependencies(
    account_id: AccountId,
    expected_id: ProgramId,
    program_path: &Path,
    dependency_paths: &[String],
) -> Result<ProgramCatalog> {
    let program = load_program(program_path)?;
    if program.id() != expected_id {
        bail!("private instruction binary does not match the selected program ID");
    }
    let mut programs = HashMap::from([(account_id, program)]);
    for entry in dependency_paths {
        let (address, path) = entry
            .split_once('=')
            .context("LEZ dependency requires a deployed account and binary as <account>=<path>")?;
        let id = crate::parse_account_id(address).context("invalid dependency program account")?;
        if programs.contains_key(&id) {
            bail!("duplicate program account in LEZ dependency catalog");
        }
        programs.insert(id, load_program(Path::new(path))?);
    }
    Ok(programs.into_iter().collect())
}

fn load_program(path: &Path) -> Result<Program> {
    let bytes = fs::read(path)
        .with_context(|| format!("failed to read program binary at {}", path.display()))?;
    Program::new(bytes.into())
        .map_err(|error| anyhow::anyhow!("failed to parse program binary: {error:?}"))
}

#[cfg(test)]
mod tests {
    use anyhow::{Result, bail};
    use lee::AccountId;
    use tempfile::tempdir;

    use super::*;

    fn config_with_auth(endpoint: &str) -> Result<WalletConfig> {
        Ok(WalletConfig {
            sequencer: ::wallet::config::SequencerConnectionData {
                sequencer_addr: Url::parse(endpoint)?,
                basic_auth: Some(BasicAuth {
                    username: "wallet-user".to_owned(),
                    password: Some("test-password".to_owned()),
                }),
            },
            ..WalletConfig::default()
        })
    }

    fn write_config(path: &Path, config: &WalletConfig) -> Result<()> {
        let file = File::create(path)?;
        serde_json::to_writer(file, config)?;
        Ok(())
    }

    fn public_account(name: &str, value: u8, signer: bool) -> PreparedAccount {
        PreparedAccount {
            name: name.to_owned(),
            account_id: AccountId::new([value; 32]),
            privacy: AccountPrivacy::Public,
            signer,
            rest: false,
            pda: None,
        }
    }

    fn private_account(name: &str, value: u8, signer: bool) -> PreparedAccount {
        PreparedAccount {
            name: name.to_owned(),
            account_id: AccountId::new([value; 32]),
            privacy: AccountPrivacy::Private,
            signer,
            rest: false,
            pda: None,
        }
    }

    #[test]
    fn pinned_zone_requires_independent_sequencer_match() {
        assert!(verify_zone_pin([1; 32], [1; 32]).is_ok());
        assert!(verify_zone_pin([1; 32], [2; 32]).is_err());
    }

    #[test]
    fn mixed_proof_reads_public_payers_balance_without_authorizing_it() -> Result<()> {
        let program = AccountId::new([8; 32]);
        let payer = public_account("sender", 1, true);
        let receiver = private_account("root", 2, false);
        let mut accounts = vec![
            actor_mention(&payer, program, |_| None)?,
            actor_mention(&receiver, program, |id| {
                Some(AccountIdentity::PrivateOwned(id))
            })?,
        ];
        include_public_fee_balance(&mut accounts, payer.account_id);
        include_public_fee_balance(&mut accounts, payer.account_id);
        let [signer, root, balance] = accounts.as_slice() else {
            bail!("expected a single appended balance read");
        };
        anyhow::ensure!(signer.authorizes);
        anyhow::ensure!(root.actor() == Actor::new(receiver.account_id, program));
        anyhow::ensure!(balance.actor() == Actor::native_balance(payer.account_id));
        anyhow::ensure!(!balance.authorizes);
        Ok(())
    }

    #[test]
    fn proof_fees_bind_the_confirmed_signer_with_its_privacy() -> Result<()> {
        let id = AccountId::new([6; 32]);
        if private_fee_params(Some((AccountPrivacy::Public, id)))?.payer
            != Some(AccountIdWithPrivacy::Public(id))
            || private_fee_params(Some((AccountPrivacy::Private, id)))?.payer
                != Some(AccountIdWithPrivacy::Private(id))
            || private_fee_params(None).is_ok()
        {
            bail!("private proof fees were not bound to the confirmed signer");
        }
        Ok(())
    }

    #[test]
    fn deployed_header_must_match_selected_image() -> Result<()> {
        let bytes = ProgramHeader {
            image_id: [4; 8],
            program_first_segment: AccountId::new([9; 32]),
            immutable: false,
        }
        .to_loader_actor_state();
        verify_program_header(&bytes, [4; 8])?;
        if verify_program_header(&bytes, [5; 8]).is_ok()
            || verify_program_header(&[], [4; 8]).is_ok()
        {
            bail!("unexpected or absent deployment accepted");
        }
        Ok(())
    }

    #[test]
    fn actor_mentions_authorize_only_requested_signers() -> Result<()> {
        let program = AccountId::new([5; 32]);
        let signer = public_account("sender", 1, true);
        let recipient = private_account("recipient", 2, false);
        let signed = actor_mention(&signer, program, |_| None)?;
        let unsigned = actor_mention(&recipient, program, |id| {
            Some(AccountIdentity::PrivateOwned(id))
        })?;
        if signed.actor() != Actor::new(signer.account_id, program)
            || !signed.authorizes
            || unsigned.authorizes
            || unsigned.actor() != Actor::new(recipient.account_id, program)
            || actor_mention(&recipient, program, |_| None).is_ok()
        {
            bail!("actor authorization did not match the IDL");
        }
        Ok(())
    }

    #[test]
    fn rejects_required_public_signer_without_local_key() -> Result<()> {
        let sender = public_account("sender", 1, true);
        let recipient = public_account("recipient", 2, false);
        let lookup_count = std::cell::Cell::new(0_u8);

        let result = ensure_controlled_public_signers(&[sender.clone(), recipient], |_| {
            lookup_count.set(lookup_count.get() + 1);
            false
        });

        if result.is_ok() {
            bail!("uncontrolled required signer was accepted");
        }
        let error = result
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        if !error.contains("sender")
            || !error.contains("not controlled by the selected local wallet")
            || !error.contains("Import it or choose a locally controlled signer")
        {
            bail!("unexpected signer ownership error: {error}");
        }
        if lookup_count.get() != 1 {
            bail!(
                "unexpected public-signer lookup count: {}",
                lookup_count.get()
            );
        }
        Ok(())
    }

    #[test]
    fn permits_controlled_signers_and_external_non_signers() -> Result<()> {
        let sender = public_account("sender", 1, true);
        let recipient = public_account("recipient", 2, false);
        let result = ensure_controlled_public_signers(&[sender.clone(), recipient.clone()], |id| {
            id == sender.account_id
        });
        if let Err(error) = result {
            bail!("valid signer with external recipient was rejected: {error}");
        }
        Ok(())
    }

    #[test]
    fn rejects_uncontrolled_public_signer_alongside_private_account() -> Result<()> {
        let public_signer = public_account("public_signer", 1, true);
        let private_signer = private_account("private_signer", 2, true);
        let lookup_count = std::cell::Cell::new(0_u8);

        let result = ensure_controlled_public_signers(&[private_signer, public_signer], |_| {
            lookup_count.set(lookup_count.get() + 1);
            false
        });

        if result.is_ok() {
            bail!("mixed instruction accepted an uncontrolled public signer");
        }
        if !result
            .err()
            .map(|error| error.to_string().contains("public_signer"))
            .unwrap_or(false)
        {
            bail!("mixed instruction did not identify the uncontrolled public signer");
        }
        if lookup_count.get() != 1 {
            bail!(
                "mixed instruction looked up an unexpected number of public signing keys: {}",
                lookup_count.get()
            );
        }
        Ok(())
    }

    #[test]
    fn target_override_preserves_basic_auth_for_same_origin() -> Result<()> {
        let config = config_with_auth("https://sequencer.example.test/api")?;
        let target = validated_sequencer_endpoint("https://sequencer.example.test/rpc")?;
        let config = config_for_target(config, target);
        let auth = config
            .sequencer
            .basic_auth
            .as_ref()
            .context("same-origin target cleared basic authentication")?;
        if auth.username != "wallet-user" || auth.password.as_deref() != Some("test-password") {
            bail!("same-origin target changed basic authentication");
        }
        if config.sequencer.sequencer_addr.as_str() != "https://sequencer.example.test/rpc" {
            bail!("same-origin target was not applied");
        }
        Ok(())
    }

    #[test]
    fn target_override_clears_basic_auth_for_different_origin() -> Result<()> {
        let config = config_with_auth("https://sequencer.example.test/api")?;
        let target = validated_sequencer_endpoint("https://other-sequencer.example.test/rpc")?;
        let config = config_for_target(config, target);
        if config.sequencer.basic_auth.is_some() {
            bail!("cross-origin target retained basic authentication");
        }
        if config.sequencer.sequencer_addr.as_str() != "https://other-sequencer.example.test/rpc" {
            bail!("cross-origin target was not applied");
        }
        Ok(())
    }

    #[test]
    fn target_override_rejects_invalid_url_without_exposing_input() -> Result<()> {
        let directory = tempdir()?;
        let config_path = directory.path().join("wallet_config.json");
        let config = config_with_auth("https://sequencer.example.test")?;
        write_config(&config_path, &config)?;
        let before = fs::read(&config_path)?;
        let invalid_target = "private-value-not-a-url";
        let result = targeted_wallet_config(&config_path, invalid_target);

        if result.is_ok() {
            bail!("invalid target was accepted");
        }
        let error = result
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        if !error.contains("not a valid URL") {
            bail!("unexpected invalid-target error: {error}");
        }
        if error.contains(invalid_target) || error.contains("test-password") {
            bail!("invalid-target error exposed sensitive input");
        }
        if fs::read(&config_path)? != before {
            bail!("invalid target changed wallet configuration file");
        }
        Ok(())
    }

    #[test]
    fn targeted_config_rejects_reloaded_credentials() -> Result<()> {
        let directory = tempdir()?;
        let config_path = directory.path().join("wallet_config.json");
        let original = config_with_auth("https://sequencer.example.test/api")?;
        write_config(&config_path, &original)?;

        let targeted = targeted_wallet_config(&config_path, "https://sequencer.example.test/rpc")?;

        let mut replacement = config_with_auth("https://other-sequencer.example.test/api")?;
        let replacement_auth = replacement
            .sequencer
            .basic_auth
            .as_mut()
            .context("replacement config has no basic authentication")?;
        replacement_auth.username = "replacement-user".to_owned();
        replacement_auth.password = Some("replacement-password".to_owned());
        write_config(&config_path, &replacement)?;
        let replacement_file = File::open(&config_path)?;
        let reloaded: WalletConfig = serde_json::from_reader(BufReader::new(replacement_file))?;
        let result = verify_effective_target(&reloaded, &targeted);
        if result.is_ok() {
            bail!("reloaded credentials were accepted after origin policy decision");
        }
        let error = result
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        if !error.contains("configuration changed") {
            bail!("unexpected reloaded-credentials error: {error}");
        }
        if error.contains("test-password") || error.contains("replacement-password") {
            bail!("reloaded-credentials error exposed a password");
        }
        Ok(())
    }
}
