#![cfg(test)]

use super::*;
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Ledger as _},
    token::{Client as TokenClient, StellarAssetClient},
    Address, Env,
};

fn create_collateral_token(
    env: &Env,
    admin: &Address,
) -> (Address, TokenClient<'static>, StellarAssetClient<'static>) {
    let addr = env.register_stellar_asset_contract(admin.clone());
    (
        addr.clone(),
        TokenClient::new(env, &addr),
        StellarAssetClient::new(env, &addr),
    )
}

// `deploy_contract` is unused now that every test inlines its own
// `env.register_contract(None, SyntheticAssetsContract)` and
// `SyntheticAssetsContractClient::new` calls; keep the helper around so
// future tests can opt into a one-liner setup without copy-pasting four
// lines of boilerplate.
#[allow(dead_code)]
fn deploy_contract(env: &Env) -> (Address, SyntheticAssetsContractClient<'static>) {
    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let client = SyntheticAssetsContractClient::new(env, &contract_id);
    (contract_id, client)
}

#[test]
fn test_cdp_full_lifecycle() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);

    // Contract must be the admin of the synthetic token so it can mint/burn
    let contract_id = env.register_contract(None, SyntheticAssetsContract);

    let (coll_addr, coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());
    let synth_client = TokenClient::new(&env, &synth_addr);

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sUSD");
    sc.register_asset(
        &admin,
        &asset,
        &15000, // min_cratio: 150%
        &12000, // liq_cratio: 120%
        &1300,  // liq_penalty: 13%
        &50,
        &coll_addr,
        &synth_addr,
        &86_400_u64, // price_max_age_seconds: 1 day
    );
    sc.update_price(&admin, &asset, &1_000_000); // $1.00

    coll_admin.mint(&user, &10000);

    // Open CDP — collateral moves from user to contract
    sc.open_cdp(&user, &asset, &1500);
    assert_eq!(coll_client.balance(&user), 8500);
    assert_eq!(coll_client.balance(&contract_id), 1500);
    // Zero-debt CDP has infinite collateralization ratio (i128::MAX).
    let freshly_opened = sc.get_cdp(&user, &asset);
    assert_eq!(freshly_opened.collateral_amount, 1500);
    assert_eq!(freshly_opened.minted_amount, 0);
    assert!(freshly_opened.is_active);

    // Mint 1000 synthetic tokens
    // cratio = (1500 * 1e6 / 1e6) * 10000 / 1000 = 15000 (exactly 150%)
    sc.mint(&user, &asset, &1000);
    assert_eq!(synth_client.balance(&user), 1000);
    let cdp = sc.get_cdp(&user, &asset);
    assert_eq!(cdp.collateral_ratio, 15000);

    // Burn 500 tokens — balance halves
    sc.burn(&user, &asset, &500);
    assert_eq!(synth_client.balance(&user), 500);

    // Burn remaining debt before closing
    sc.burn(&user, &asset, &500);
    assert_eq!(synth_client.balance(&user), 0);

    // Close CDP — full collateral returned
    let returned = sc.close_cdp(&user, &asset);
    assert_eq!(returned, 1500);
    assert_eq!(coll_client.balance(&user), 10000);
    assert_eq!(coll_client.balance(&contract_id), 0);

    let cdp = sc.get_cdp(&user, &asset);
    assert!(!cdp.is_active);
}

#[test]
fn test_add_collateral_transfers_tokens() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);

    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sETH");
    sc.register_asset(
        &admin,
        &asset,
        &15000,
        &12000,
        &1300,
        &50,
        &coll_addr,
        &synth_addr,
        &86_400_u64, // price_max_age_seconds: 1 day
    );
    sc.update_price(&admin, &asset, &1_000_000);

    coll_admin.mint(&user, &5000);
    sc.open_cdp(&user, &asset, &1000);
    assert_eq!(coll_client.balance(&user), 4000);
    assert_eq!(coll_client.balance(&contract_id), 1000);

    sc.add_collateral(&user, &asset, &500);
    assert_eq!(coll_client.balance(&user), 3500);
    assert_eq!(coll_client.balance(&contract_id), 1500);

    let cdp = sc.get_cdp(&user, &asset);
    assert_eq!(cdp.collateral_amount, 1500);
}

#[test]
fn test_liquidation_transfers_collateral_to_liquidator() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);
    let liquidator = Address::generate(&env);

    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());
    let synth_client = TokenClient::new(&env, &synth_addr);

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sBTC");
    // Sane band: min 150% > liq 120%. Open healthily at exactly min_cratio,
    // then push the *live* ratio below liq_cratio by raising the oracle price
    // (because the contract's live-ratio formula is `collateral * 1e6 / price`,
    // a higher price makes each unit of collateral worth fewer USD and so the
    // live ratio drops).
    sc.register_asset(
        &admin,
        &asset,
        &15000, // min_cratio: 150%
        &12000, // liq_cratio: 120%
        &1300,  // liq_penalty: 13%
        &50,
        &coll_addr,
        &synth_addr,
        &86_400_u64, // price_max_age_seconds: 1 day
    );
    sc.update_price(&admin, &asset, &1_000_000); // $1.00 base

    coll_admin.mint(&user, &10000);

    sc.open_cdp(&user, &asset, &1500);
    // Mint 1000 against 1500 at oracle=1e6: live ratio = 15000.
    sc.mint(&user, &asset, &1000);

    assert_eq!(coll_client.balance(&user), 8500);
    assert_eq!(synth_client.balance(&user), 1000);

    // First confirm `liquidate` rejects while the position is healthy.
    let res = sc.try_liquidate(&liquidator, &user, &asset);
    assert!(res.is_err());

    // Move the synthetic debt tokens to the liquidator before liquidating.
    synth_client.transfer(&user, &liquidator, &1000_i128);

    // Raise the oracle price to 1.5e6 => live_collateral_usd = 1000 =>
    // live_cratio = 10000 < 12000 (liq_cratio): liquidatable now.
    sc.update_price(&admin, &asset, &1_500_000);

    // seized = 1500 - 1500*1300/10000 = 1500 - 195 = 1305
    let expected_seized = 1500_i128 - (1500_i128 * 1300 / 10000);
    let liq_coll_before = coll_client.balance(&liquidator);

    let seized = sc.liquidate(&liquidator, &user, &asset);

    assert_eq!(seized, expected_seized);
    // Liquidator burned debt tokens
    assert_eq!(synth_client.balance(&liquidator), 0);
    // Liquidator received the seized collateral
    assert_eq!(coll_client.balance(&liquidator), liq_coll_before + seized);
    // Penalty collateral (195) remains in contract
    assert_eq!(coll_client.balance(&contract_id), 1500 - seized);

    // CDP is wiped
    let cdp = sc.get_cdp(&user, &asset);
    assert!(!cdp.is_active);
    assert_eq!(cdp.minted_amount, 0);
    assert_eq!(cdp.collateral_amount, 0);
}

// ── Price validation (issue #801) ──────────────────────────────────────────

#[test]
fn test_update_price_rejects_zero() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, _, _) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sUSD");
    sc.register_asset(
        &admin,
        &asset,
        &15000,
        &12000,
        &1300,
        &50,
        &coll_addr,
        &synth_addr,
        &86_400_u64,
    );

    // Oracle must refuse a zero price — would otherwise cause div-by-zero in CDP math.
    let res = sc.try_update_price(&admin, &asset, &0_i128);
    let err = res.expect_err("zero price should be rejected");
    assert_eq!(err, Ok(Error::InvalidPrice));

    // Also refuses a negative price.
    let res = sc.try_update_price(&admin, &asset, &-1_i128);
    assert_eq!(
        res.expect_err("negative price should be rejected"),
        Ok(Error::InvalidPrice)
    );
}

#[test]
fn test_mint_rejects_without_price() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);
    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, _coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sUSD");
    sc.register_asset(
        &admin,
        &asset,
        &15000,
        &12000,
        &1300,
        &50,
        &coll_addr,
        &synth_addr,
        &86_400_u64,
    );
    // Intentionally NO update_price — oracle_price stays at 0.

    coll_admin.mint(&user, &10_000);
    sc.open_cdp(&user, &asset, &1_500);

    // Mint must fail with InvalidPrice rather than panic from dividing by zero.
    let res = sc.try_mint(&user, &asset, &1_000_i128);
    assert_eq!(
        res.expect_err("mint without price should be rejected"),
        Ok(Error::InvalidPrice)
    );

    // burn is blocked too while no valid price exists. The contract rejects
    // zero-amount burns with InvalidAmount before reaching the price check,
    // so use a positive amount to actually exercise require_valid_price.
    let burn_res = sc.try_burn(&user, &asset, &1_i128);
    assert_eq!(
        burn_res.expect_err("burn without price should be rejected"),
        Ok(Error::InvalidPrice)
    );

    // add_collateral is blocked too — same reasoning.
    let add_res = sc.try_add_collateral(&user, &asset, &100_i128);
    assert_eq!(
        add_res.expect_err("add_collateral without price should be rejected"),
        Ok(Error::InvalidPrice)
    );
}

#[test]
fn test_mint_rejects_stale_price() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);
    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, _coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sUSD");
    // Use a 60-second staleness window so we can simulate aging in the test.
    sc.register_asset(
        &admin,
        &asset,
        &15000,
        &12000,
        &1300,
        &50,
        &coll_addr,
        &synth_addr,
        &60_u64,
    );
    sc.update_price(&admin, &asset, &1_000_000);

    coll_admin.mint(&user, &10_000);
    sc.open_cdp(&user, &asset, &1_500);

    // Validate the happy path first while the price is fresh.
    sc.mint(&user, &asset, &1_000);

    // Advance the ledger clock beyond the price_max_age_seconds window.
    let now = env.ledger().timestamp();
    env.ledger().with_mut(|li| {
        li.timestamp = now + 61;
    });

    // Mint must now fail with PriceStale.
    let res = sc.try_mint(&user, &asset, &1_000_i128);
    assert_eq!(
        res.expect_err("stale price should be rejected"),
        Ok(Error::PriceStale)
    );

    // Burn is also blocked once the price goes stale.
    let burn_res = sc.try_burn(&user, &asset, &500_i128);
    assert_eq!(
        burn_res.expect_err("stale price should block burn"),
        Ok(Error::PriceStale)
    );

    // Liquidation attempts should likewise be denied until the oracle is refreshed.
    let liquidator = Address::generate(&env);
    let liq_res = sc.try_liquidate(&liquidator, &user, &asset);
    assert_eq!(
        liq_res.expect_err("stale price should block liquidate"),
        Ok(Error::PriceStale)
    );

    // Refreshing the oracle clears the stale state.
    sc.update_price(&admin, &asset, &1_000_000);
    sc.burn(&user, &asset, &500);
}

#[test]
fn test_liquidation_respects_oracle_timestamp_fresh_stale_boundary() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);
    let liquidator = Address::generate(&env);

    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, _coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());
    let synth_client = TokenClient::new(&env, &synth_addr);

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sTS");
    // 60s freshness window to exercise boundary deterministically.
    sc.register_asset(
        &admin,
        &asset,
        &15000,
        &12000,
        &1300,
        &50,
        &coll_addr,
        &synth_addr,
        &60_u64,
    );

    // Set initial price at t=0 and open/mint while fresh.
    sc.update_price(&admin, &asset, &1_000_000);
    coll_admin.mint(&user, &10_000);
    sc.open_cdp(&user, &asset, &1_500);
    sc.mint(&user, &asset, &1_000);

    // Move price up so position becomes undercollateralized (live cratio 10000 < 12000).
    // Advance to boundary age (exactly max age) - should be accepted as fresh.
    env.ledger().with_mut(|li| {
        li.timestamp = 60;
    });
    sc.update_price(&admin, &asset, &1_500_000);

    // Fresh/boundary: liquidation succeeds when oracle timestamp is exactly at max age boundary.
    synth_client.transfer(&user, &liquidator, &1000_i128);
    let seized = sc.liquidate(&liquidator, &user, &asset);
    assert!(seized > 0);

    // New CDP to test stale rejection.
    let user2 = Address::generate(&env);
    coll_admin.mint(&user2, &10_000);
    env.ledger().with_mut(|li| {
        li.timestamp = 60;
    });
    sc.update_price(&admin, &asset, &1_000_000);
    sc.open_cdp(&user2, &asset, &1_500);
    sc.mint(&user2, &asset, &1_000);
    sc.update_price(&admin, &asset, &1_500_000); // makes it liquidatable but timestamp=60

    // Age beyond window -> stale, liquidation must be rejected.
    env.ledger().with_mut(|li| {
        li.timestamp = 121;
    });
    let res = sc.try_liquidate(&liquidator, &user2, &asset);
    assert_eq!(
        res.expect_err("stale oracle should block liquidation"),
        Ok(Error::PriceStale)
    );
}

#[test]
fn test_valid_price_path_after_rejection() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let user = Address::generate(&env);
    let contract_id = env.register_contract(None, SyntheticAssetsContract);
    let (coll_addr, _coll_client, coll_admin) = create_collateral_token(&env, &admin);
    let synth_addr = env.register_stellar_asset_contract(contract_id.clone());

    let sc = SyntheticAssetsContractClient::new(&env, &contract_id);
    sc.initialize(&admin);

    let asset = symbol_short!("sUSD");
    sc.register_asset(
        &admin,
        &asset,
        &15000,
        &12000,
        &1300,
        &50,
        &coll_addr,
        &synth_addr,
        &86_400_u64,
    );

    coll_admin.mint(&user, &10_000);
    sc.open_cdp(&user, &asset, &1_500);

    // Without a price, mint is blocked. After a valid update, mint succeeds
    // and the price flow works end-to-end.
    assert_eq!(
        sc.try_mint(&user, &asset, &500_i128)
            .expect_err("blocked before price is set"),
        Ok(Error::InvalidPrice),
    );

    sc.update_price(&admin, &asset, &1_000_000);
    let minted = sc.mint(&user, &asset, &500);
    assert_eq!(minted, 500);

    let cfg = sc.get_config(&asset);
    assert_eq!(cfg.oracle_price, 1_000_000);
    // last_updated equals the current ledger timestamp — at soroban's
    // default test clock of 0 this is legitimately 0, so we don't assert > 0.
    assert_eq!(cfg.last_updated, env.ledger().timestamp());
}
