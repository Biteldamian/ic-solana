use std::{cell::RefCell, str::FromStr};

use candid::{CandidType, Deserialize};
use ic_cdk::{
    api::management_canister::main::CanisterId,
    storage::{stable_restore, stable_save},
};
use ic_stable_structures::{memory_manager::{MemoryId, MemoryManager, VirtualMemory}, DefaultMemoryImpl, StableBTreeMap};
use serde::Serialize;
use solana_sdk::signature::Keypair;

use crate::eddsa::SchnorrKey;

type Memory = VirtualMemory<DefaultMemoryImpl>;

thread_local! {
    static MEMORY_MANAGER: RefCell<MemoryManager<DefaultMemoryImpl>> = RefCell::new(
        MemoryManager::init(DefaultMemoryImpl::default())
    );

    pub static STATE: RefCell<State> = RefCell::default();

    pub static EPHEMERALS: RefCell<StableBTreeMap<u64, (Vec<u8>, u64), Memory>> = RefCell::new(
        StableBTreeMap::init(
            MEMORY_MANAGER.with(|m| m.borrow().get(MemoryId::new(2)))
        )
    );
}

#[derive(Debug, Deserialize, CandidType, Clone)]
pub struct InitArgs {
    pub sol_canister: Option<CanisterId>,
    pub schnorr_key: Option<String>,
}

#[derive(CandidType, Clone, Debug, Deserialize, Serialize)]
pub struct SavedState {
    pub sol_canister: Option<CanisterId>,
    pub schnorr_key: Option<crate::eddsa::SchnorrKey>,
    pub battle_counter: u64,
}

#[derive(Default)]
pub struct State {
    pub sol_canister: Option<CanisterId>,
    pub schnorr_key: Option<crate::eddsa::SchnorrKey>,
    pub battle_counter: u64,
}

impl State {
    pub fn init(args: InitArgs) {
        let state = State {
            sol_canister: args.sol_canister,
            schnorr_key: args
                .schnorr_key
                .and_then(|s| crate::eddsa::SchnorrKey::from_str(&s).ok()),
            battle_counter: 0,
        };
        replace_state(state);
        start_cleanup_timer();
    }

    pub fn pre_upgrade() {
        take_state(|state| {
            let saved = SavedState {
                sol_canister: state.sol_canister,
                schnorr_key: state.schnorr_key,
                battle_counter: state.battle_counter,
            };
            stable_save((saved,)).expect("failed to save state")
        })
    }

    pub fn post_upgrade(args: Option<InitArgs>) {
        let (mut saved,): (SavedState,) = stable_restore().expect("failed to restore state");
        if let Some(args) = args {
            if let Some(sol_canister) = args.sol_canister {
                saved.sol_canister = Some(sol_canister);
            }
            if let Some(schnorr_key) = args.schnorr_key {
                saved.schnorr_key = Some(crate::eddsa::SchnorrKey::from_str(&schnorr_key).expect("Invalid schnorr key"));
            }
        }
        let state = State {
            sol_canister: saved.sol_canister,
            schnorr_key: saved.schnorr_key,
            battle_counter: saved.battle_counter,
        };
        replace_state(state);
        start_cleanup_timer();
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "Solana canister: {:?}", self.sol_canister)?;
        writeln!(f, "Schnorr key: {:?}", self.schnorr_key)?;
        Ok(())
    }
}

/// Take the current state.
///
/// After calling this function, the state won't be initialized anymore.
/// Panics if there is no state.
pub fn take_state<F, R>(f: F) -> R
where
    F: FnOnce(State) -> R,
{
    STATE.with(|s| f(s.take()))
}

/// Read (part of) the current state using `f`.
///
/// Panics if there is no state.
pub fn read_state<R>(f: impl FnOnce(&State) -> R) -> R {
    STATE.with(|s| f(&*s.borrow()))
}

/// Mutates (part of) the current state using `f`.
///
/// Panics if there is no state.
pub fn mutate_state<F, R>(f: F) -> R
where
    F: FnOnce(&mut State) -> R,
{
    STATE.with(|s| f(&mut *s.borrow_mut()))
}

/// Replaces the current state.
pub fn replace_state(state: State) {
    STATE.with(|s| {
        *s.borrow_mut() = state;
    });
}

pub fn init_state() {
    EPHEMERALS.with(|e| {
        *e.borrow_mut() = StableBTreeMap::init(
            MEMORY_MANAGER.with(|m| m.borrow().get(MemoryId::new(2)))
        );
    });
}

use ic_cdk_timers::{set_timer_interval, TimerId};
pub fn start_cleanup_timer() {
    set_timer_interval(std::time::Duration::from_secs(3600), move || {
        let now = ic_cdk::api::time();
        EPHEMERALS.with(|e| {
            let mut to_remove = Vec::new();
            for (id, (_, expiry)) in e.borrow().iter() {
                if expiry < now {
                    to_remove.push(id);
                }
            }
            let mut ephemerals = e.borrow_mut();
            for id in to_remove {
                ephemerals.remove(&id);
            }
        });
    });
}
