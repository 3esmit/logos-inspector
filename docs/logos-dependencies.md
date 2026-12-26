# Logos dependencies

## Official modules

[`flake.nix`](../flake.nix) pins the following sources by commit.
[`flake.lock`](../flake.lock) records the resolved graph. The two untagged
repositories report their versions in module metadata.

| Module | Upstream | Version | Revision |
| --- | --- | --- | --- |
| Blockchain | [logos-blockchain/logos-blockchain-module](https://github.com/logos-blockchain/logos-blockchain-module) | 0.5.0-rc.1 | `58dbef1b` |
| Storage | [logos-co/logos-storage-module](https://github.com/logos-co/logos-storage-module) | v3.2.0 | `ecea43ae` |
| Delivery | [logos-co/logos-delivery-module](https://github.com/logos-co/logos-delivery-module) | v0.4.2 | `c35b100c` |
| Execution Zone | [logos-blockchain/logos-execution-zone-module](https://github.com/logos-blockchain/logos-execution-zone-module) | 0.8.2, untagged | `8f165ae2` |
| LEZ Indexer | [logos-blockchain/lez-indexer-module](https://github.com/logos-blockchain/lez-indexer-module) | 1.2.2, untagged | `55cf6c7f` |

All five use the same `logos-co/logos-module-builder` 0.4.0. The native
host uses that builder's `logos-co/logos-protocol` revision `9d59f5de`.
The protocol supplies the v1 client ABI. A host without instance selection
cannot open a channel-specific indexer through a global client. Use an
explicit RPC endpoint for that channel. The separately pinned
`3esmit/logos-modules-release-action` handles release publishing and the
Darwin Metal build environment.

## Direct Rust dependencies

| Consumer | SDK | Circuit bundle |
| --- | --- | --- |
| Bedrock and Mantle | Logos Blockchain 0.5.0-rc.1 (`91ba15d6`) | `v0.8.0-rc.1+putxos.2` |
| LEZ v0.4.1 (`34782113`) via Zone SDK v0.2.1 | Logos Blockchain 0.4.0 | `v0.5.7` |
| Separate Testnet v0.2 prover | Historical LEZ revision `1a94c861` | `v0.5.3` |

The Zone SDK pins its own Blockchain version. Keep its dependencies and
circuits together. The historical prover runs as a separate process because
old deployments verify proofs against a different image. The main workspace
uses the current SDK for signing. Nix fetches the historical recursion
archive from the official RISC Zero source tree. For a Cargo build of the
legacy helper, download [the same archive](https://media.githubusercontent.com/media/risc0/risc0/1cc70cf05033a79ebc90f07c679cb4bd1cd301b9/risc0/circuit/recursion/src/recursion_zkr.zip),
verify its SHA-256 against `risc0RecursionArtifactHash` in `flake.nix`, and
set `RECURSION_SRC_PATH` to its absolute path. See [build instructions](../README.md#build-from-source)
for the platform cache layout.

## Compatibility

- LEZ 0.4 transactions carry an actor message in Borsh and a deployed
  program account. Inspector keeps legacy instruction words separate.
  Signature verification requires the correct zone and signing key history.
  The absence of a verification result means the evidence is insufficient.
  Older sequencers support read-only inspection of legacy accounts, blocks
  and transactions. Commitment proofs require the current RPC that returns
  a matching root. The compact module lists a signature count, so Inspector
  leaves direction unknown when it cannot identify signers.
- The module's current account response includes the balance, nonce, and
  actor state sizes. Use Indexer RPC for complete state bytes and exact
  historical reads. A moving head is reported when two consecutive reads
  cannot bracket the current account at a stable block.
- The official Storage module advertises uploaded content. A local-only
  file download needs a transport that enforces that constraint. Backup
  retrieval requires operation-specific download events or a compatible
  REST source. See [backup guidance](inspect-and-interact.md#back-up-and-restore-inspector-state).

For direct actor submissions, specify `programAccountId` for the deployed
header and `programIdHex` for its expected image. The optional `rootAccount`
is an IDL account name and defaults to the first account. Review the receiver,
fee payer, endpoint, and exact message before signing. Encrypted SDK signing
requires `LEE_WALLET_PASSWORD` in the signing process. Inspector does not
forward this password to profile-selected CLI binaries.

For loader deployments the wallet profile's `deployment` object contains
`header`, an ordered `segments` array, and optional `payer` and `immutable`
fields. Supply one wallet-controlled public account per segment, plus a
distinct header account. Segments are submitted separately. If interrupted,
check their on-chain state before retrying.

## Updating pins

1. Check official release tags, including release candidates, and verify
   module metadata at the selected commits. Update the flake and the matching
   expected repositories and revisions in `scripts/check-release-workflow.py`.
2. Update direct SDK revisions in `Cargo.toml` and the release, revision,
   and per-platform hashes in `build-artifacts.json`. Regenerate the lockfiles
   with `nix flake lock` and Cargo. Inspect changes to transitive SDK pins.
3. Run `python3 scripts/check-build-pipeline.py ci-policy` and
   `python3 scripts/check-build-pipeline.py local`. Test the native ABI
   against the selected protocol and confirm the method signatures against
   each module's published interface before releasing packages.
