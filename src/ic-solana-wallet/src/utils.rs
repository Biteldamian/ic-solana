use candid::Principal;
use solana_sdk::signature::Keypair;

pub fn validate_caller_not_anonymous() -> Principal {
    let caller = ic_cdk::caller();
    if caller == Principal::anonymous() {
        panic!("Anonymous principal not allowed to make calls.")
    }
    caller
}

pub fn keypair_to_bytes(keypair: &Keypair) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(64);
    bytes.extend_from_slice(&keypair.to_bytes());
    bytes
}

pub fn bytes_to_keypair(bytes: &[u8]) -> Keypair {
    Keypair::from_bytes(bytes).expect("Invalid keypair bytes")
}
