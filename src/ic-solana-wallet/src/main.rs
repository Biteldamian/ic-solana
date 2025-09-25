use std::str::FromStr;

use candid::candid_method;
use ic_cdk::update;
use ic_solana::{
    rpc_client::{RpcConfig, RpcResult, RpcServices},
    types::{BlockHash, RpcSendTransactionConfig},
};
use ic_solana_wallet::{
    eddsa::{eddsa_public_key, sign_with_eddsa},
    state::{read_state, InitArgs, State},
    utils::validate_caller_not_anonymous,
};
use solana_sdk::{pubkey::Pubkey, transaction::Transaction, hash::Hash, signature::{Keypair, Signer}, system_instruction, message::Message};
use serde_bytes::ByteBuf;
use candid::{CandidType, Deserialize};
use ic_solana_wallet::utils::{bytes_to_keypair, keypair_to_bytes};
use ic_solana_wallet::state::{mutate_state, EPHEMERALS};

/// Returns the public key of the Solana wallet associated with the caller.
///
/// # Returns
///
/// - `String`: The Solana public key as a string.
#[update]
#[candid_method]
pub async fn address() -> String {
    let caller = validate_caller_not_anonymous();
    let key_name = read_state(|s| s.schnorr_key.clone().unwrap());
    let derived_path = vec![ByteBuf::from(caller.as_slice())];
    let pk = eddsa_public_key(key_name, derived_path).await;
    Pubkey::try_from(pk.as_slice()).expect("Invalid public key").to_string()
}

/// Signs a provided message using the caller's Eddsa key.
///
/// # Parameters
///
/// - `message` (`String`): The message to be signed.
///
/// # Returns
///
/// - `RpcResult<String>`: The signature as a base58 encoded string on success, or an `RpcError` on
///   failure.
#[update(name = "signMessage")]
#[candid_method(query, rename = "signMessage")]
pub async fn sign_message(message: String) -> Vec<u8> {
    let caller = validate_caller_not_anonymous();
    let key_name = read_state(|s| s.schnorr_key.clone().unwrap());
    let derived_path = vec![ByteBuf::from(caller.as_slice())];
    sign_with_eddsa(key_name, derived_path, message.as_bytes().into()).await
}

/// Signs and sends a transaction to the Solana network.
///
/// # Parameters
///
/// - `provider` (`String`): The Solana RPC provider ID.
/// - `raw_transaction` (`String`): The serialized unsigned transaction.
/// - `config` (`Option<RpcSendTransactionConfig>`): Optional configuration for sending the
///   transaction.
///
/// # Returns
///
/// - `RpcResult<String>`: The transaction signature as a string on success, or an `RpcError` on
///   failure.
#[update(name = "sendTransaction")]
#[candid_method(query, rename = "sendTransaction")]
pub async fn send_transaction(
    source: RpcServices,
    config: Option<RpcConfig>,
    raw_transaction: String,
    params: Option<RpcSendTransactionConfig>,
) -> RpcResult<String> {
    let caller = validate_caller_not_anonymous();
    let sol_canister = read_state(|s| s.sol_canister.expect("Sol canister not set"));

    let bytes = bs58::decode(&raw_transaction).into_vec().expect("Invalid base58");
    let mut tx: Transaction = bincode::deserialize(&bytes).expect("Invalid transaction");

    // Fetch the recent blockhash if it's not set
    if tx.message.recent_blockhash == Hash::default() {
        let response =
            ic_cdk::call::<_, (RpcResult<String>,)>(sol_canister, "sol_getLatestBlockhash", (&source,)).await?;
        tx.message.recent_blockhash = Hash::from_str(&response.0?).expect("Invalid recent blockhash");
    }

    let key_name = read_state(|s| s.schnorr_key.clone().unwrap());
    let derived_path = vec![ByteBuf::from(caller.as_slice())];

    let signature = sign_with_eddsa(key_name, derived_path, tx.message_data())
        .await
        .try_into()
        .expect("Invalid signature");

    tx.signatures.push(signature);

    let response = ic_cdk::call::<_, (RpcResult<String>,)>(
        sol_canister,
        "sol_sendTransaction",
        (&source, config, bs58::encode(bincode::serialize(&tx).expect("Serialization failed")).into_string(), params),
    )
    .await?;

    response.0
}

#[update]
#[candid_method]
pub async fn create_battle_pot(stake_lamports: u64) -> String {
    let caller = validate_caller_not_anonymous();
    mutate_state(|s| s.battle_counter += 1);
    let battle_id = read_state(|s| s.battle_counter);
    let ephemeral = Keypair::new();
    let temp_pubkey = ephemeral.pubkey();

    let sol_canister = read_state(|s| s.sol_canister.expect("Sol canister not set"));
    let (blockhash_str,): (RpcResult<String>,) = ic_cdk::call(sol_canister, "sol_getLatestBlockhash", (RpcServices::Mainnet,)).await.expect("RPC call failed");
    let blockhash_str = blockhash_str.expect("RPC error");
    let recent_blockhash = Hash::from_str(&blockhash_str).expect("Invalid blockhash");

    let fee_payer_pubkey = {
        let key_name = read_state(|s| s.schnorr_key.clone().unwrap());
        let derived_path = vec![ByteBuf::from(caller.as_slice())];
        let pk = eddsa_public_key(key_name, derived_path).await;
        Pubkey::try_from(pk.as_slice()).expect("Invalid public key")
    };

    let create_ix = system_instruction::create_account(
        &fee_payer_pubkey,
        &temp_pubkey,
        stake_lamports * 2 + 890880,
        0,
        &solana_sdk::system_program::id(),
    );

    let message = Message::new(&[create_ix], Some(&fee_payer_pubkey));
    let mut tx = Transaction::new_unsigned(message);

    let key_name = read_state(|s| s.schnorr_key.clone().unwrap());
    let derived_path = vec![ByteBuf::from(caller.as_slice())];
    let msg_hash = tx.message.hash().to_bytes().to_vec();
    let threshold_sig = sign_with_eddsa(key_name, derived_path, msg_hash.into()).await;
    tx.signatures = vec![threshold_sig.try_into().expect("Invalid signature")];

    tx.sign(&[&ephemeral], recent_blockhash);

    let serialized = bs58::encode(bincode::serialize(&tx).expect("Serialization failed")).into_string();
    let (txid,): (RpcResult<String>,) = ic_cdk::call(sol_canister, "sol_sendTransaction", (RpcServices::Mainnet, None::<RpcConfig>, serialized, None::<RpcSendTransactionConfig>)).await.expect("Send failed");

    EPHEMERALS.with(|e| {
        e.borrow_mut().insert(battle_id, (keypair_to_bytes(&ephemeral), ic_cdk::api::time() + 3_600_000_000_000));
    });

    temp_pubkey.to_string()
}

#[update]
#[candid_method]
pub async fn payout_battle(battle_id: u64, winner_principal: candid::Principal, amount: u64) -> RpcResult<String> {
    let ephemeral_bytes = EPHEMERALS.with(|e| {
        e.borrow_mut().remove(&battle_id).expect("Invalid battle").0
    });
    let ephemeral = bytes_to_keypair(&ephemeral_bytes);

    let winner_pubkey = {
        let key_name = read_state(|s| s.schnorr_key.clone().unwrap());
        let derived_path = vec![ByteBuf::from(winner_principal.as_slice())];
        let pk = eddsa_public_key(key_name, derived_path).await;
        Pubkey::try_from(pk.as_slice()).expect("Invalid public key")
    };

    let sol_canister = read_state(|s| s.sol_canister.expect("Sol canister not set"));
    let (blockhash_str,): (RpcResult<String>,) = ic_cdk::call(sol_canister, "sol_getLatestBlockhash", (RpcServices::Mainnet,)).await?;
    let blockhash_str = blockhash_str?;
    let recent_blockhash = Hash::from_str(&blockhash_str).expect("Invalid blockhash");

    let transfer_ix = system_instruction::transfer(&ephemeral.pubkey(), &winner_pubkey, amount);
    let message = Message::new(&[transfer_ix], Some(&ephemeral.pubkey()));
    let mut tx = Transaction::new_unsigned(message);

    tx.sign(&[&ephemeral], recent_blockhash);

    let serialized = bs58::encode(bincode::serialize(&tx).expect("Serialization failed")).into_string();
    let (txid,): (RpcResult<String>,) = ic_cdk::call(sol_canister, "sol_sendTransaction", (RpcServices::Mainnet, None::<RpcConfig>, serialized, None::<RpcSendTransactionConfig>)).await?;

    txid
}

#[ic_cdk::init]
fn init(args: InitArgs) {
    State::init(args)
}

#[ic_cdk::pre_upgrade]
fn pre_upgrade() {
    State::pre_upgrade()
}

#[ic_cdk::post_upgrade]
fn post_upgrade(args: Option<InitArgs>) {
    State::post_upgrade(args)
}

fn main() {}

ic_cdk::export_candid!();

/// Returns the public key of the Solana wallet associated with the caller.

#[derive(CandidType, Deserialize)]
pub struct BattleId(pub u64);
