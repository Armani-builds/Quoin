use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, symbol_short,
    Address, Env, Vec, Map, BytesN, Bytes, xdr::ToXdr
};
use shared::governance::{GovernanceRole};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeConfig {
    pub admin: Address,
    pub fee_collector: Address,
    pub is_paused: bool,
    pub validator_threshold: u32,
    pub chain_id: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RateLimit {
    pub limit: i128,
    pub window: u64,
    pub current_usage: i128,
    pub last_update: u64,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum BridgeError {
    Unauthorized = 3001,
    Paused = 3002,
    RateLimitExceeded = 3003,
    InvalidSignature = 3004,
    ReplayAttack = 3005,
    InsufficientValidators = 3006,
    AlreadyInitialized = 3007,
    NotInitialized = 3008,
    MessageNotVerified = 3009,
    MessageAlreadyProcessed = 3010,
    WrongDestination = 3011,
}

/// Storage key marking a withdrawal message as consumed (keyed by message hash).
fn consumed_key(message_hash: &BytesN<32>) -> (soroban_sdk::Symbol, BytesN<32>) {
    (symbol_short!("consumed"), message_hash.clone())
}

#[contract]
pub struct StellaraBridge;

fn validate_address(address: &Address) {
    if !address.exists() {
        panic!("invalid address");
    }
}

#[contractimpl]
impl StellaraBridge {
    pub fn initialize(env: Env, admin: Address, fee_collector: Address, validator_threshold: u32, chain_id: u32) {
        validate_address(&admin);
        validate_address(&fee_collector);

        if env.storage().persistent().has(&symbol_short!("config")) {
            panic!("Already initialized");
        }

        let config = BridgeConfig {
            admin: admin.clone(),
            fee_collector,
            is_paused: false,
            validator_threshold,
            chain_id,
        };

        env.storage().persistent().set(&symbol_short!("config"), &config);

        let mut roles: Map<Address, GovernanceRole> = Map::new(&env);
        roles.set(admin, GovernanceRole::Admin);
        env.storage().persistent().set(&symbol_short!("roles"), &roles);
        env.storage().persistent().set(&symbol_short!("init"), &true);
    }

    pub fn deposit(env: Env, from: Address, asset: Address, amount: i128, dest_chain: u32, recipient: Address) -> BytesN<32> {
        validate_address(&from);
        validate_address(&asset);
        validate_address(&recipient);
        from.require_auth();
        let config: BridgeConfig = Self::get_config_internal(&env);
        if config.is_paused {
            panic!("Bridge paused");
        }

        Self::check_rate_limit(&env, &asset, amount);

        let nonce = env.ledger().sequence() as u64;
        let mut data = Bytes::new(&env);
        data.append(&from.clone().to_xdr(&env));
        data.append(&asset.clone().to_xdr(&env));
        data.append(&amount.to_xdr(&env));
        data.append(&dest_chain.to_xdr(&env));
        data.append(&recipient.clone().to_xdr(&env));
        data.append(&nonce.to_xdr(&env));
        
        let deposit_id: BytesN<32> = env.crypto().sha256(&data).into();

        env.events().publish(
            (symbol_short!("deposit"), from, asset, dest_chain),
            (amount, recipient, deposit_id.clone(), nonce)
        );

        deposit_id
    }

    /// Release funds for a message that originated on `source_chain`.
    ///
    /// The signed message is bound to its destination: `dest_chain` must equal
    /// this bridge's configured `chain_id`, and both the destination chain and
    /// this bridge's contract address are part of the signed message hash, so a
    /// message signed for one network cannot be replayed on another (CT-32).
    ///
    /// Every message hash is recorded once consumed; a duplicate submission is
    /// rejected before any destination action is performed (CT-31).
    pub fn withdraw(
        env: Env,
        to: Address,
        asset: Address,
        amount: i128,
        source_chain: u32,
        dest_chain: u32,
        nonce: u64,
        signatures: Vec<BytesN<64>>,
    ) -> BytesN<32> {
        validate_address(&to);
        validate_address(&asset);
        let config: BridgeConfig = Self::get_config_internal(&env);
        if config.is_paused {
            panic!("Bridge paused");
        }

        // Domain binding: refuse messages addressed to another network.
        if dest_chain != config.chain_id {
            panic_with_error!(&env, BridgeError::WrongDestination);
        }

        let message_hash =
            Self::compute_withdrawal_hash(env.clone(), to.clone(), asset.clone(), amount, source_chain, dest_chain, nonce);

        // Replay protection: check consumption before doing anything else.
        let consumed = consumed_key(&message_hash);
        if env.storage().persistent().has(&consumed) {
            panic_with_error!(&env, BridgeError::MessageAlreadyProcessed);
        }
        let nonce_key = (symbol_short!("nonce"), source_chain, nonce);
        if env.storage().persistent().has(&nonce_key) {
            panic_with_error!(&env, BridgeError::ReplayAttack);
        }

        Self::verify_validator_signatures(&env, &message_hash, &signatures, config.validator_threshold);

        // Mark consumed before emitting the destination action.
        env.storage().persistent().set(&consumed, &true);
        env.storage().persistent().set(&nonce_key, &true);

        let withdrawal_id = message_hash;
        env.events().publish(
            (symbol_short!("withdraw"), to, asset, source_chain),
            (amount, withdrawal_id.clone(), nonce, dest_chain)
        );

        withdrawal_id
    }

    /// Hash that validators sign for a withdrawal. It commits to the source
    /// chain, the destination chain and this bridge's contract address, so a
    /// signature is only valid for one destination domain.
    pub fn compute_withdrawal_hash(
        env: Env,
        to: Address,
        asset: Address,
        amount: i128,
        source_chain: u32,
        dest_chain: u32,
        nonce: u64,
    ) -> BytesN<32> {
        let mut data = Bytes::new(&env);
        data.append(&to.to_xdr(&env));
        data.append(&asset.to_xdr(&env));
        data.append(&amount.to_xdr(&env));
        data.append(&source_chain.to_xdr(&env));
        data.append(&dest_chain.to_xdr(&env));
        data.append(&env.current_contract_address().to_xdr(&env));
        data.append(&nonce.to_xdr(&env));
        env.crypto().sha256(&data).into()
    }

    /// Whether a withdrawal message (by hash) has already been consumed.
    pub fn is_message_consumed(env: Env, message_hash: BytesN<32>) -> bool {
        env.storage().persistent().has(&consumed_key(&message_hash))
    }

    pub fn add_validator(env: Env, validator: Address) {
        validate_address(&validator);
        let config: BridgeConfig = Self::get_config_internal(&env);
        config.admin.require_auth();

        let mut validators: Vec<Address> = env.storage().persistent().get(&symbol_short!("validator")).unwrap_or(Vec::new(&env));
        if !validators.iter().any(|v| v == validator) {
            validators.push_back(validator);
            env.storage().persistent().set(&symbol_short!("validator"), &validators);
        }
    }

    pub fn remove_validator(env: Env, validator: Address) {
        validate_address(&validator);
        let config: BridgeConfig = Self::get_config_internal(&env);
        config.admin.require_auth();

        let validators: Vec<Address> = env.storage().persistent().get(&symbol_short!("validator")).unwrap_or(Vec::new(&env));
        let mut new_validators = Vec::new(&env);
        for v in validators.iter() {
            if v != validator {
                new_validators.push_back(v);
            }
        }

        env.storage().persistent().set(&symbol_short!("validator"), &new_validators);
    }

    pub fn set_rate_limit(env: Env, asset: Address, limit: i128, window: u64) {
        validate_address(&asset);
        let config: BridgeConfig = Self::get_config_internal(&env);
        config.admin.require_auth();

        let rl = RateLimit {
            limit,
            window,
            current_usage: 0,
            last_update: env.ledger().timestamp(),
        };
        env.storage().persistent().set(&(symbol_short!("rl"), asset), &rl);
    }

    pub fn set_paused(env: Env, paused: bool) {
        let mut config: BridgeConfig = Self::get_config_internal(&env);
        config.admin.require_auth();
        config.is_paused = paused;
        env.storage().persistent().set(&symbol_short!("config"), &config);
    }

    pub fn get_config(env: Env) -> BridgeConfig {
        Self::get_config_internal(&env)
    }

    fn get_config_internal(env: &Env) -> BridgeConfig {
        env.storage().persistent().get(&symbol_short!("config")).expect("Not initialized")
    }

    fn check_rate_limit(env: &Env, asset: &Address, amount: i128) {
        let rl_key = (symbol_short!("rl"), asset.clone());
        if let Some(mut rl) = env.storage().persistent().get::<_, RateLimit>(&rl_key) {
            let now = env.ledger().timestamp();
            if now >= rl.last_update + rl.window {
                rl.current_usage = 0;
                rl.last_update = now;
            }

            if rl.current_usage + amount > rl.limit {
                panic!("Rate limit exceeded");
            }

            rl.current_usage += amount;
            env.storage().persistent().set(&rl_key, &rl);
        }
    }

    fn verify_validator_signatures(env: &Env, _hash: &BytesN<32>, signatures: &Vec<BytesN<64>>, threshold: u32) {
        if (signatures.len() as u32) < threshold {
            panic!("Insufficient signatures");
        }

        let validators: Vec<Address> = env.storage().persistent().get(&symbol_short!("validator")).unwrap_or(Vec::new(env));
        if (validators.len() as u32) < threshold {
            panic!("Not enough registered validators");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Address, Env};

    #[test]
    fn initialize_rejects_nonexistent_fee_collector() {
        let env = Env::default();
        let contract_id = env.register_contract(None, StellaraBridge);
        let client = StellaraBridgeClient::new(&env, &contract_id);
        let admin = env.register_contract(None, StellaraBridge);
        let nonexistent_fee_collector = Address::generate(&env);

        assert!(client
            .try_initialize(&admin, &nonexistent_fee_collector, &1, &1)
            .is_err());
    }
}
