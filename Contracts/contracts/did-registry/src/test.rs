extern crate std;

use soroban_sdk::{
    symbol_short,
    testutils::Address as _,
    Address, Bytes, Env, Vec,
};

use crate::{DIDRegistryContract, DIDRegistryError, DIDRegistryContractClient, Service, VerificationMethod};

// ── Helpers ───────────────────────────────────────────────────────────────────

fn register_and_init(env: &Env) -> (DIDRegistryContractClient, Address) {
    env.mock_all_auths();
    let contract_id = env.register_contract(None, DIDRegistryContract);
    let client = DIDRegistryContractClient::new(env, &contract_id);

    let admin    = Address::generate(env);
    let approver = Address::generate(env);
    let executor = Address::generate(env);

    let mut approvers = Vec::new(env);
    approvers.push_back(approver);

    // The generated client panics on error; success returns ()
    client.initialize(&admin, &approvers, &executor);

    (client, admin)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[test]
fn test_initialize() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, DIDRegistryContract);
    let client = DIDRegistryContractClient::new(&env, &contract_id);

    let admin    = Address::generate(&env);
    let approver = Address::generate(&env);
    let executor = Address::generate(&env);
    let mut approvers = Vec::new(&env);
    approvers.push_back(approver);

    // First init: generated client panics on error, returns () on success
    client.initialize(&admin, &approvers, &executor);
    assert_eq!(client.get_did_count(), 0);
}

#[test]
fn test_double_initialize_is_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, DIDRegistryContract);
    let client = DIDRegistryContractClient::new(&env, &contract_id);

    let admin    = Address::generate(&env);
    let approver = Address::generate(&env);
    let executor = Address::generate(&env);
    let mut approvers = Vec::new(&env);
    approvers.push_back(approver);

    client.initialize(&admin, &approvers, &executor);

    // try_initialize returns Result<Result<(),VCError>, sdk::Error>
    let result = client.try_initialize(&admin, &approvers, &executor);
    match result {
        Err(Ok(DIDRegistryError::AlreadyInitialized)) => {}
        other => panic!("Expected AlreadyInitialized, got {:?}", other),
    }
}

#[test]
fn test_create_stellar_did() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);

    let owner = Address::generate(&env);
    let mut vms = Vec::new(&env);
    vms.push_back(VerificationMethod {
        id: symbol_short!("key1"),
        type_: symbol_short!("Ed25519"),
        controller: symbol_short!("did"),
        public_key: Bytes::from_slice(&env, b"pk"),
        created_at: 0,
    });

    let did_id = client.create_stellar_did(&admin, &owner, &vms, &Vec::new(&env));

    assert_eq!(client.get_did_count(), 1);
    let doc = client.resolve_did(&did_id);
    assert_eq!(doc.id, did_id);
    assert_eq!(doc.verification_methods.len(), 1);
    assert!(!doc.deactivated);
    assert_eq!(doc.owner, owner);
}

#[test]
fn test_create_key_did() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);

    let pk = Bytes::from_slice(&env, b"z6MkhaXgBZDvotDkL5257");
    let owner = Address::generate(&env);

    let did_id = client.create_key_did(&admin, &pk, &owner, &Vec::new(&env), &Vec::new(&env));

    assert_eq!(client.get_did_count(), 1);
    let doc = client.resolve_did(&did_id);
    assert!(!doc.deactivated);
    assert_eq!(doc.owner, owner);
}

#[test]
fn test_add_verification_method() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);

    let owner = Address::generate(&env);
    let did_id = client.create_stellar_did(&admin, &owner, &Vec::new(&env), &Vec::new(&env));

    client.add_verification_method(&owner, &did_id, &VerificationMethod {
        id: symbol_short!("key2"),
        type_: symbol_short!("Ed25519"),
        controller: symbol_short!("did"),
        public_key: Bytes::from_slice(&env, b"newpk"),
        created_at: 0,
    });

    let doc = client.resolve_did(&did_id);
    assert_eq!(doc.verification_methods.len(), 1);
    assert_eq!(doc.authentication.len(), 1);
}

#[test]
fn test_add_service() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);

    let owner = Address::generate(&env);
    let did_id = client.create_stellar_did(&admin, &owner, &Vec::new(&env), &Vec::new(&env));

    client.add_service(&owner, &did_id, &Service {
        id: symbol_short!("hub1"),
        type_: symbol_short!("IdHub"),
        service_endpoint: symbol_short!("https"),
        created_at: 0,
    });

    let doc = client.resolve_did(&did_id);
    assert_eq!(doc.service.len(), 1);
    assert_eq!(doc.service.get(0).unwrap().id, symbol_short!("hub1"));
}

#[test]
fn test_deactivate_did() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);

    let owner = Address::generate(&env);
    let did_id = client.create_stellar_did(&admin, &owner, &Vec::new(&env), &Vec::new(&env));

    client.deactivate_did(&owner, &did_id);

    assert!(client.resolve_did(&did_id).deactivated);
}

#[test]
fn test_get_all_dids() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);

    let a1 = Address::generate(&env);
    let a2 = Address::generate(&env);
    client.create_stellar_did(&admin, &a1, &Vec::new(&env), &Vec::new(&env));
    client.create_stellar_did(&admin, &a2, &Vec::new(&env), &Vec::new(&env));

    assert_eq!(client.get_all_dids(&admin).len(), 2);
}

// ── CT-33: duplicate identity registration ───────────────────────────────────

fn vm(env: &Env, id: soroban_sdk::Symbol, key: &[u8]) -> VerificationMethod {
    VerificationMethod {
        id,
        type_: symbol_short!("Ed25519"),
        controller: symbol_short!("did"),
        public_key: Bytes::from_slice(env, key),
        created_at: 0,
    }
}

fn one_vm(env: &Env, id: soroban_sdk::Symbol, key: &[u8]) -> Vec<VerificationMethod> {
    let mut v = Vec::new(env);
    v.push_back(vm(env, id, key));
    v
}

#[test]
fn test_stellar_address_cannot_register_twice() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);
    let owner = Address::generate(&env);

    client.create_stellar_did(&admin, &owner, &Vec::new(&env), &Vec::new(&env));
    let dup = client.try_create_stellar_did(&admin, &owner, &Vec::new(&env), &Vec::new(&env));
    assert_eq!(dup.err().unwrap().unwrap(), soroban_sdk::Error::from_contract_error(DIDRegistryError::IdentifierAlreadyBound as u32));
    assert_eq!(client.get_did_count(), 1);
}

#[test]
fn test_key_did_rejects_public_key_bound_to_another_controller() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);
    let pk = Bytes::from_slice(&env, b"z6MkSamePublicKey");
    let alice = Address::generate(&env);
    let mallory = Address::generate(&env);

    let did = client.create_key_did(&admin, &pk, &alice, &Vec::new(&env), &Vec::new(&env));
    assert_eq!(client.get_did_for_key(&pk), Some(did.clone()));

    let dup = client.try_create_key_did(&admin, &pk, &mallory, &Vec::new(&env), &Vec::new(&env));
    assert_eq!(dup.err().unwrap().unwrap(), soroban_sdk::Error::from_contract_error(DIDRegistryError::IdentifierAlreadyBound as u32));
    assert_eq!(client.get_did_count(), 1);
    assert_eq!(client.resolve_did(&did).owner, alice);
}

#[test]
fn test_verification_key_bound_to_other_did_is_rejected() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);
    let alice = Address::generate(&env);
    let bob = Address::generate(&env);

    client.create_stellar_did(&admin, &alice, &one_vm(&env, symbol_short!("k1"), b"alice-key"), &Vec::new(&env));

    // Bob cannot register a DID that claims Alice's key...
    let at_create = client.try_create_stellar_did(&admin, &bob, &one_vm(&env, symbol_short!("k1"), b"alice-key"), &Vec::new(&env));
    assert!(at_create.is_err());

    // ...nor add it to his own DID later.
    let bob_did = client.create_stellar_did(&admin, &bob, &Vec::new(&env), &Vec::new(&env));
    let at_add = client.try_add_verification_method(&bob, &bob_did, &vm(&env, symbol_short!("k9"), b"alice-key"));
    assert!(at_add.is_err());
    assert_eq!(client.resolve_did(&bob_did).verification_methods.len(), 0);

    // ...nor swap it in through an update.
    let at_update = client.try_update_did_document(&bob, &bob_did, &Some(one_vm(&env, symbol_short!("k9"), b"alice-key")), &None);
    assert!(at_update.is_err());
}

#[test]
fn test_authorized_updates_still_work() {
    let env = Env::default();
    let (client, admin) = register_and_init(&env);
    let alice = Address::generate(&env);
    let bob = Address::generate(&env);

    let did = client.create_stellar_did(&admin, &alice, &one_vm(&env, symbol_short!("k1"), b"alice-key"), &Vec::new(&env));

    // Owner re-submits its own key alongside a new one.
    let mut vms = one_vm(&env, symbol_short!("k1"), b"alice-key");
    vms.push_back(vm(&env, symbol_short!("k2"), b"alice-key-2"));
    client.update_did_document(&alice, &did, &Some(vms), &None);
    assert_eq!(client.resolve_did(&did).verification_methods.len(), 2);

    // Owner rotates away from the old key: it is released and reusable.
    client.update_did_document(&alice, &did, &Some(one_vm(&env, symbol_short!("k3"), b"alice-key-3")), &None);
    assert_eq!(client.get_did_for_key(&Bytes::from_slice(&env, b"alice-key")), None);
    let bob_did = client.create_stellar_did(&admin, &bob, &one_vm(&env, symbol_short!("k1"), b"alice-key"), &Vec::new(&env));
    assert_eq!(client.get_did_for_key(&Bytes::from_slice(&env, b"alice-key")), Some(bob_did));

    // Owner can still add fresh verification methods.
    client.add_verification_method(&alice, &did, &vm(&env, symbol_short!("k4"), b"alice-key-4"));
    assert_eq!(client.resolve_did(&did).verification_methods.len(), 2);
}
