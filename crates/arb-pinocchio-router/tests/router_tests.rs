use arb_pinocchio_router::dex::{
    encode_swap_ix_data, expected_program_id, METEORA_DLMM_PROGRAM_ID, ORCA_WHIRLPOOL_PROGRAM_ID,
    PUMPSWAP_PROGRAM_ID, RAYDIUM_CLMM_PROGRAM_ID, RAYDIUM_CPMM_PROGRAM_ID, RAYDIUM_V4_PROGRAM_ID,
    TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID, VARIANT_METEORA_DLMM_SWAP2,
    VARIANT_ORCA_WHIRLPOOL_V2, VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2, VARIANT_PUMPSWAP_SELL_V2,
    VARIANT_RAYDIUM_CLMM_V1, VARIANT_RAYDIUM_CLMM_V2, VARIANT_RAYDIUM_CPMM, VARIANT_RAYDIUM_V4,
};
use arb_pinocchio_router::router::{execute, execute_with_invoker, HopInvoker};
use arb_pinocchio_router::wire::{
    parse_route, LegView, ERR_INVALID_INPUT, ERR_KAMINO_REPAY_SHORTFALL,
    ERR_SLIPPAGE_BELOW_MIN_DELTA, ERR_SWAP_CPI_BASE, ERR_ZERO_OUTPUT_BASE, FLAG_KAMINO_MODE,
    MAX_HOP_ACCOUNTS, WIRE_VERSION,
};
use pinocchio::account::{RuntimeAccount, NOT_BORROWED};
use pinocchio::error::ProgramError;
use pinocchio::{AccountView, Address, ProgramResult};
use std::cell::RefCell;

struct MockAccount {
    buf: Vec<u64>,
}

impl MockAccount {
    fn new(
        address: Address,
        owner: Address,
        is_signer: bool,
        is_writable: bool,
        executable: bool,
        data: &[u8],
    ) -> Self {
        let hdr_bytes = core::mem::size_of::<RuntimeAccount>();
        let total_bytes = hdr_bytes + data.len();
        let total_u64 = total_bytes.div_ceil(8);
        let mut buf = vec![0u64; total_u64];
        let ptr = buf.as_mut_ptr() as *mut RuntimeAccount;
        unsafe {
            (*ptr).borrow_state = NOT_BORROWED;
            (*ptr).is_signer = u8::from(is_signer);
            (*ptr).is_writable = u8::from(is_writable);
            (*ptr).executable = u8::from(executable);
            (*ptr).padding = [0; 4];
            (*ptr).address = address;
            (*ptr).owner = owner;
            (*ptr).lamports = 1_000_000;
            (*ptr).data_len = data.len() as u64;
            let data_ptr = (ptr as *mut u8).add(hdr_bytes);
            core::ptr::copy_nonoverlapping(data.as_ptr(), data_ptr, data.len());
        }
        Self { buf }
    }

    fn new_token_account(
        address: Address,
        token_program: Address,
        mint: Address,
        owner: Address,
        amount: u64,
        data_len: usize,
        is_writable: bool,
    ) -> Self {
        let mut data = vec![0u8; data_len.max(165)];
        data[0..32].copy_from_slice(mint.as_ref());
        data[32..64].copy_from_slice(owner.as_ref());
        data[64..72].copy_from_slice(&amount.to_le_bytes());
        data[108] = 1; // AccountState::Initialized
        if data.len() > 165 {
            data[165] = 2; // Token-2022 AccountType::Account
        }
        Self::new(address, token_program, false, is_writable, false, &data)
    }

    fn view(&mut self) -> AccountView {
        let ptr = self.buf.as_mut_ptr() as *mut RuntimeAccount;
        unsafe { AccountView::new_unchecked(ptr) }
    }

    fn token_amount(&self) -> u64 {
        let ptr = self.buf.as_ptr() as *const RuntimeAccount;
        unsafe {
            let data_ptr = (ptr as *const u8).add(core::mem::size_of::<RuntimeAccount>());
            let slice = core::slice::from_raw_parts(data_ptr, 165);
            u64::from_le_bytes(slice[64..72].try_into().unwrap())
        }
    }
}

fn addr(seed: u8) -> Address {
    let mut b = [0u8; 32];
    b[0] = seed;
    b[31] = seed.wrapping_mul(17).wrapping_add(3);
    Address::new_from_array(b)
}

struct LegWireSpec {
    dex_variant: u8,
    a_to_b: u8,
    prog_idx: u8,
    in_ata_idx: u8,
    out_ata_idx: u8,
    writable_mask: u32,
    signer_mask: u32,
    acct_indices: Vec<u8>,
}

fn encode_wire(
    version: u8,
    flags: u8,
    n_legs: u8,
    source_ata_idx: u8,
    amount_in: u64,
    min_gross_delta: u64,
    repay_total: u64,
    legs: &[LegWireSpec],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(version);
    out.push(flags);
    out.push(n_legs);
    out.push(source_ata_idx);
    out.extend_from_slice(&amount_in.to_le_bytes());
    out.extend_from_slice(&min_gross_delta.to_le_bytes());
    out.extend_from_slice(&repay_total.to_le_bytes());
    for l in legs {
        out.push(l.dex_variant);
        out.push(l.a_to_b);
        out.push(l.prog_idx);
        out.push(l.in_ata_idx);
        out.push(l.out_ata_idx);
        out.extend_from_slice(&l.writable_mask.to_le_bytes());
        out.extend_from_slice(&l.signer_mask.to_le_bytes());
        out.push(l.acct_indices.len() as u8);
        out.extend_from_slice(&l.acct_indices);
    }
    out
}

#[derive(Clone)]
enum MockLegAction {
    Success { out_delta: u64 },
    FailCpi,
    LeaveBeforeUnchanged,
    DecreaseOut { by: u64 },
}

struct MockHopInvoker {
    actions: Vec<MockLegAction>,
    observed_inputs: RefCell<Vec<(u32, u64, Vec<u8>)>>,
}

impl MockHopInvoker {
    fn new(actions: Vec<MockLegAction>) -> Self {
        Self {
            actions,
            observed_inputs: RefCell::new(Vec::new()),
        }
    }
}

impl HopInvoker for MockHopInvoker {
    fn invoke_hop(
        &self,
        leg_idx: u32,
        accounts: &[AccountView],
        leg: &LegView,
        ix_data: &[u8],
    ) -> ProgramResult {
        // Parse cur_in at offset 1..9 for RaydiumV4, else 8..16 for Anchor variants.
        let cur_in = if leg.dex_variant == VARIANT_RAYDIUM_V4 {
            u64::from_le_bytes(ix_data[1..9].try_into().unwrap())
        } else {
            u64::from_le_bytes(ix_data[8..16].try_into().unwrap())
        };
        self.observed_inputs
            .borrow_mut()
            .push((leg_idx, cur_in, ix_data.to_vec()));

        match &self.actions[leg_idx as usize] {
            MockLegAction::FailCpi => Err(ProgramError::InvalidInstructionData),
            MockLegAction::LeaveBeforeUnchanged => Ok(()),
            MockLegAction::DecreaseOut { by } => {
                let mut out_acc = accounts[leg.out_ata_idx as usize];
                let mut data = out_acc.try_borrow_mut()?;
                let cur = u64::from_le_bytes(data[64..72].try_into().unwrap());
                data[64..72].copy_from_slice(&cur.saturating_sub(*by).to_le_bytes());
                Ok(())
            }
            MockLegAction::Success { out_delta } => {
                // Debit `in_ata` by `cur_in`, credit `out_ata` by `out_delta`.
                {
                    let mut in_acc = accounts[leg.in_ata_idx as usize];
                    let mut in_data = in_acc.try_borrow_mut()?;
                    let cur = u64::from_le_bytes(in_data[64..72].try_into().unwrap());
                    if cur < cur_in {
                        return Err(ProgramError::InsufficientFunds);
                    }
                    in_data[64..72].copy_from_slice(&(cur - cur_in).to_le_bytes());
                }
                {
                    let mut out_acc = accounts[leg.out_ata_idx as usize];
                    let mut out_data = out_acc.try_borrow_mut()?;
                    let cur = u64::from_le_bytes(out_data[64..72].try_into().unwrap());
                    out_data[64..72].copy_from_slice(&(cur + out_delta).to_le_bytes());
                }
                Ok(())
            }
        }
    }
}

#[test]
fn payload_encoders_match_all_8_dex_variants_bit_for_bit() {
    let cur_in = 123_456_789u64;
    let mut buf = [0u8; 48];

    // 0: RaydiumV4 (17B)
    let v4 = encode_swap_ix_data(VARIANT_RAYDIUM_V4, 0, cur_in, &mut buf).unwrap();
    assert_eq!(v4.len(), 17);
    assert_eq!(v4[0], 0x10);
    assert_eq!(&v4[1..9], &cur_in.to_le_bytes());
    assert_eq!(&v4[9..17], &0u64.to_le_bytes());

    // 1: RaydiumCpmm (24B)
    let cpmm = encode_swap_ix_data(VARIANT_RAYDIUM_CPMM, 1, cur_in, &mut buf).unwrap();
    assert_eq!(cpmm.len(), 24);
    assert_eq!(&cpmm[..8], &[0x8f, 0xbe, 0x5a, 0xda, 0xc4, 0x1e, 0x33, 0xde]);
    assert_eq!(&cpmm[8..16], &cur_in.to_le_bytes());
    assert_eq!(&cpmm[16..24], &0u64.to_le_bytes());

    // 2: RaydiumClmmV1 (41B)
    let clmm1 = encode_swap_ix_data(VARIANT_RAYDIUM_CLMM_V1, 0, cur_in, &mut buf).unwrap();
    assert_eq!(clmm1.len(), 41);
    assert_eq!(&clmm1[..8], &[0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8]);
    assert_eq!(&clmm1[8..16], &cur_in.to_le_bytes());
    assert_eq!(&clmm1[16..24], &0u64.to_le_bytes());
    assert_eq!(&clmm1[24..40], &0u128.to_le_bytes());
    assert_eq!(clmm1[40], 1);

    // 3: RaydiumClmmV2 (41B)
    let clmm2 = encode_swap_ix_data(VARIANT_RAYDIUM_CLMM_V2, 1, cur_in, &mut buf).unwrap();
    assert_eq!(clmm2.len(), 41);
    assert_eq!(&clmm2[..8], &[0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62]);
    assert_eq!(&clmm2[8..16], &cur_in.to_le_bytes());
    assert_eq!(&clmm2[16..24], &0u64.to_le_bytes());
    assert_eq!(&clmm2[24..40], &0u128.to_le_bytes());
    assert_eq!(clmm2[40], 1);

    // 4: OrcaWhirlpoolV2 (43B, both directions)
    let orca_a2b = encode_swap_ix_data(VARIANT_ORCA_WHIRLPOOL_V2, 1, cur_in, &mut buf).unwrap();
    assert_eq!(orca_a2b.len(), 43);
    assert_eq!(&orca_a2b[..8], &[0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62]);
    assert_eq!(&orca_a2b[8..16], &cur_in.to_le_bytes());
    assert_eq!(&orca_a2b[16..24], &0u64.to_le_bytes());
    assert_eq!(&orca_a2b[24..40], &4_295_048_016u128.to_le_bytes());
    assert_eq!(orca_a2b[40], 1);
    assert_eq!(orca_a2b[41], 1);
    assert_eq!(orca_a2b[42], 0);

    let orca_b2a = encode_swap_ix_data(VARIANT_ORCA_WHIRLPOOL_V2, 0, cur_in, &mut buf).unwrap();
    assert_eq!(orca_b2a.len(), 43);
    assert_eq!(
        &orca_b2a[24..40],
        &79_226_673_515_401_279_992_447_579_055u128.to_le_bytes()
    );
    assert_eq!(orca_b2a[40], 1);
    assert_eq!(orca_b2a[41], 0);
    assert_eq!(orca_b2a[42], 0);

    // 5: MeteoraDlmmSwap2 (28B)
    let dlmm = encode_swap_ix_data(VARIANT_METEORA_DLMM_SWAP2, 0, cur_in, &mut buf).unwrap();
    assert_eq!(dlmm.len(), 28);
    assert_eq!(&dlmm[..8], &[0x41, 0x4b, 0x3f, 0x4c, 0xeb, 0x5b, 0x5b, 0x88]);
    assert_eq!(&dlmm[8..16], &cur_in.to_le_bytes());
    assert_eq!(&dlmm[16..24], &0u64.to_le_bytes());
    assert_eq!(&dlmm[24..28], &0u32.to_le_bytes());

    // 6: PumpSwapBuyExactQuoteInV2 (24B, min_out=1!)
    let ps_buy =
        encode_swap_ix_data(VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2, 0, cur_in, &mut buf).unwrap();
    assert_eq!(ps_buy.len(), 24);
    assert_eq!(&ps_buy[..8], &[194, 171, 28, 70, 104, 77, 91, 47]);
    assert_eq!(&ps_buy[8..16], &cur_in.to_le_bytes());
    assert_eq!(&ps_buy[16..24], &1u64.to_le_bytes());

    // 7: PumpSwapSellV2 (24B, min_out=1!)
    let ps_sell = encode_swap_ix_data(VARIANT_PUMPSWAP_SELL_V2, 1, cur_in, &mut buf).unwrap();
    assert_eq!(ps_sell.len(), 24);
    assert_eq!(&ps_sell[..8], &[93, 246, 130, 60, 231, 233, 64, 178]);
    assert_eq!(&ps_sell[8..16], &cur_in.to_le_bytes());
    assert_eq!(&ps_sell[16..24], &1u64.to_le_bytes());

    // Invalid inputs
    assert_eq!(
        encode_swap_ix_data(8, 0, cur_in, &mut buf),
        Err(ProgramError::Custom(ERR_INVALID_INPUT))
    );
    assert_eq!(
        encode_swap_ix_data(0, 2, cur_in, &mut buf),
        Err(ProgramError::Custom(ERR_INVALID_INPUT))
    );
    assert_eq!(
        encode_swap_ix_data(0, 0, 0, &mut buf),
        Err(ProgramError::Custom(ERR_INVALID_INPUT))
    );

    assert_eq!(expected_program_id(VARIANT_RAYDIUM_V4), Some(&RAYDIUM_V4_PROGRAM_ID));
    assert_eq!(expected_program_id(VARIANT_RAYDIUM_CPMM), Some(&RAYDIUM_CPMM_PROGRAM_ID));
    assert_eq!(expected_program_id(VARIANT_RAYDIUM_CLMM_V1), Some(&RAYDIUM_CLMM_PROGRAM_ID));
    assert_eq!(expected_program_id(VARIANT_RAYDIUM_CLMM_V2), Some(&RAYDIUM_CLMM_PROGRAM_ID));
    assert_eq!(expected_program_id(VARIANT_ORCA_WHIRLPOOL_V2), Some(&ORCA_WHIRLPOOL_PROGRAM_ID));
    assert_eq!(expected_program_id(VARIANT_METEORA_DLMM_SWAP2), Some(&METEORA_DLMM_PROGRAM_ID));
    assert_eq!(
        expected_program_id(VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2),
        Some(&PUMPSWAP_PROGRAM_ID)
    );
    assert_eq!(expected_program_id(VARIANT_PUMPSWAP_SELL_V2), Some(&PUMPSWAP_PROGRAM_ID));
    assert_eq!(expected_program_id(8), None);
}

struct TwoHopFixture {
    mocks: Vec<MockAccount>,
    wire: Vec<u8>,
}

impl TwoHopFixture {
    fn new(
        start_balance: u64,
        amount_in: u64,
        min_gross_delta: u64,
        repay_total: u64,
        kamino_mode: bool,
        inter_token_2022: bool,
    ) -> Self {
        let payer_pk = addr(1);
        let mint_wsol = addr(2);
        let mint_meme = addr(3);
        let source_ata_pk = addr(4);
        let inter_ata_pk = addr(5);
        let pool_0_pk = addr(6);
        let pool_1_pk = addr(7);

        let inter_prog = if inter_token_2022 {
            TOKEN_2022_PROGRAM_ID
        } else {
            TOKEN_PROGRAM_ID
        };
        let inter_len = if inter_token_2022 { 172 } else { 165 };

        // Accounts layout:
        // 0: payer (signer, writable)
        // 1: source_ata (writable)
        // 2: inter_ata (writable)
        // 3: RAYDIUM_CPMM_PROGRAM_ID (executable)
        // 4: PUMPSWAP_PROGRAM_ID (executable)
        // 5: pool_0 (writable)
        // 6: pool_1 (writable)
        let mocks = vec![
            MockAccount::new(payer_pk, addr(99), true, true, false, &[]),
            MockAccount::new_token_account(
                source_ata_pk,
                TOKEN_PROGRAM_ID,
                mint_wsol,
                payer_pk,
                start_balance,
                165,
                true,
            ),
            MockAccount::new_token_account(
                inter_ata_pk,
                inter_prog,
                mint_meme,
                payer_pk,
                500, // pre-existing dust to test `after - before`!
                inter_len,
                true,
            ),
            MockAccount::new(RAYDIUM_CPMM_PROGRAM_ID, addr(98), false, false, true, &[]),
            MockAccount::new(PUMPSWAP_PROGRAM_ID, addr(98), false, false, true, &[]),
            MockAccount::new(pool_0_pk, RAYDIUM_CPMM_PROGRAM_ID, false, true, false, &[]),
            MockAccount::new(pool_1_pk, PUMPSWAP_PROGRAM_ID, false, true, false, &[]),
        ];

        // Leg 0: [payer(s,ro=0), source_ata(w), inter_ata(w), pool_0(w)] => w_mask = 0b1110, s_mask = 0b0001
        // Leg 1: [pool_1(w), payer(s,w), inter_ata(w), source_ata(w), prog1(ro)] => w_mask = 0b01111, s_mask = 0b00010
        let wire = encode_wire(
            WIRE_VERSION,
            if kamino_mode { FLAG_KAMINO_MODE } else { 0 },
            2,
            1,
            amount_in,
            min_gross_delta,
            repay_total,
            &[
                LegWireSpec {
                    dex_variant: VARIANT_RAYDIUM_CPMM,
                    a_to_b: 1,
                    prog_idx: 3,
                    in_ata_idx: 1,
                    out_ata_idx: 2,
                    writable_mask: 0b1110,
                    signer_mask: 0b0001,
                    acct_indices: vec![0, 1, 2, 5],
                },
                LegWireSpec {
                    dex_variant: VARIANT_PUMPSWAP_SELL_V2,
                    a_to_b: 1,
                    prog_idx: 4,
                    in_ata_idx: 2,
                    out_ata_idx: 1,
                    writable_mask: 0b01111,
                    signer_mask: 0b00010,
                    acct_indices: vec![6, 0, 2, 1, 4],
                },
            ],
        );

        Self { mocks, wire }
    }

    fn views(&mut self) -> Vec<AccountView> {
        self.mocks.iter_mut().map(|m| m.view()).collect()
    }
}

#[test]
fn dynamic_chaining_handles_positive_and_negative_drift_and_preexisting_balance() {
    let router_id = addr(200);

    // 1. Pre-existing balance B0 = 250_000, flash_borrow = 1_000_000, kamino_fee = 10, min_gross_delta = 50_000.
    //    Suppose leg 0 has POSITIVE drift (+150_000 vs naive quote) -> outputs 7_777_777 tokens.
    //    Leg 1 MUST receive cur_in = 7_777_777 (`after - before`), NOT some hardcoded number!
    let mut fix = TwoHopFixture::new(
        1_250_000, // B0 + borrow
        1_000_000,
        50_000,
        1_000_010,
        true,
        true, // Token-2022 intermediate ATA!
    );
    let views = fix.views();
    let invoker = MockHopInvoker::new(vec![
        MockLegAction::Success { out_delta: 7_777_777 },
        MockLegAction::Success { out_delta: 1_055_000 },
    ]);
    execute_with_invoker(&router_id, &views, &fix.wire, &invoker).expect("positive drift succeeds");
    let obs = invoker.observed_inputs.borrow();
    assert_eq!(obs[0].1, 1_000_000);
    assert_eq!(obs[1].1, 7_777_777); // dynamic chaining with Token-2022 dust=500 ignored!
    assert_eq!(fix.mocks[1].token_amount(), 250_000 + 1_055_000);
    assert_eq!(fix.mocks[2].token_amount(), 500); // intermediate ATA untouched net of swap!

    // 2. Negative drift on leg 0 (outputs less than expected, e.g. 5_000_000) but leg 1 still yields
    //    1_050_000 (exact min_gross_delta = 50_000) -> succeeds!
    let mut fix_neg_ok = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
    let views = fix_neg_ok.views();
    let invoker = MockHopInvoker::new(vec![
        MockLegAction::Success { out_delta: 5_000_000 },
        MockLegAction::Success { out_delta: 1_050_000 },
    ]);
    execute_with_invoker(&router_id, &views, &fix_neg_ok.wire, &invoker)
        .expect("negative drift clearing min_gross_delta succeeds");
    assert_eq!(invoker.observed_inputs.borrow()[1].1, 5_000_000);
}

#[test]
fn error_codes_0x100_0x200_0x300_0x301_enforced_accurately() {
    let router_id = addr(200);

    // 0x100 + 0: leg 0 CPI failure
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let invoker = MockHopInvoker::new(vec![
            MockLegAction::FailCpi,
            MockLegAction::Success { out_delta: 1_060_000 },
        ]);
        // Wait: MockHopInvoker returned InvalidInstructionData directly; real PinocchioCpiInvoker maps to 0x100+i.
        // Test real error mapping via raw invoke_hop or checking MockHopInvoker returns Err -> wait:
        // let's check both! Here MockHopInvoker simulates Err -> verify execute_with_invoker propagates it,
        // and test real PinocchioCpiInvoker 0x100+i separately below!
        assert!(execute_with_invoker(&router_id, &views, &fix.wire, &invoker).is_err());
    }

    // Check PinocchioCpiInvoker real 0x100+i mapping when writable account is borrowed before CPI!
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        // Borrow pool_0 (index 5, writable in leg 0) so pinocchio::cpi::invoke_with_bounds returns AccountBorrowFailed!
        let _held_borrow = views[5].try_borrow().unwrap();
        let err = execute(&router_id, &views, &fix.wire).unwrap_err();
        assert_eq!(err, ProgramError::Custom(ERR_SWAP_CPI_BASE)); // 0x100 + 0
    }
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let _held_borrow = views[6].try_borrow().unwrap(); // pool_1 in leg 1
        // On host without actual CPI balance mutation, leg 0 produces delta=0 -> 0x200 first.
        // Let's test 0x101 via an invoker that passes leg 0 and uses real invoke_hop_cpi on leg 1!
        struct Leg0MockLeg1Real;
        impl HopInvoker for Leg0MockLeg1Real {
            fn invoke_hop(
                &self,
                leg_idx: u32,
                accounts: &[AccountView],
                leg: &LegView,
                ix_data: &[u8],
            ) -> ProgramResult {
                if leg_idx == 0 {
                    MockHopInvoker::new(vec![MockLegAction::Success { out_delta: 500_000 }])
                        .invoke_hop(0, accounts, leg, ix_data)
                } else {
                    arb_pinocchio_router::router::invoke_hop_cpi(leg_idx, accounts, leg, ix_data)
                }
            }
        }
        let err = execute_with_invoker(&router_id, &views, &fix.wire, &Leg0MockLeg1Real).unwrap_err();
        assert_eq!(err, ProgramError::Custom(ERR_SWAP_CPI_BASE + 1)); // 0x101
    }

    // 0x200 + 0 and 0x200 + 1: zero output or balance decrease
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let invoker = MockHopInvoker::new(vec![MockLegAction::LeaveBeforeUnchanged]);
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &invoker),
            Err(ProgramError::Custom(ERR_ZERO_OUTPUT_BASE))
        );
    }
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let invoker = MockHopInvoker::new(vec![
            MockLegAction::Success { out_delta: 400_000 },
            MockLegAction::DecreaseOut { by: 10 },
        ]);
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &invoker),
            Err(ProgramError::Custom(ERR_ZERO_OUTPUT_BASE + 1))
        );
    }

    // 0x301: Kamino repay shortfall (end < repay_total)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let invoker = MockHopInvoker::new(vec![
            MockLegAction::Success { out_delta: 400_000 },
            MockLegAction::Success { out_delta: 1_000_009 }, // < 1_000_010
        ]);
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &invoker),
            Err(ProgramError::Custom(ERR_KAMINO_REPAY_SHORTFALL))
        );
    }

    // 0x300: Repay covered (end >= repay_total), but gross_delta < min_gross_delta!
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let invoker = MockHopInvoker::new(vec![
            MockLegAction::Success { out_delta: 400_000 },
            MockLegAction::Success { out_delta: 1_049_999 }, // delta=49_999 < 50_000
        ]);
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &invoker),
            Err(ProgramError::Custom(ERR_SLIPPAGE_BELOW_MIN_DELTA))
        );
    }

    // 0x300 with pre-existing balance B0 = 500_000: end = 1_549_999 >= repay_total (1_000_010),
    // but end - start = 1_549_999 - 1_500_000 = 49_999 < 50_000 -> MUST reject 0x300!
    {
        let mut fix = TwoHopFixture::new(1_500_000, 1_000_000, 50_000, 1_000_010, true, false);
        let views = fix.views();
        let invoker = MockHopInvoker::new(vec![
            MockLegAction::Success { out_delta: 400_000 },
            MockLegAction::Success { out_delta: 1_049_999 },
        ]);
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &invoker),
            Err(ProgramError::Custom(ERR_SLIPPAGE_BELOW_MIN_DELTA))
        );
    }
}

#[test]
fn three_hop_own_wsol_and_32_account_max_hop_bounds_work() {
    let router_id = addr(200);
    let payer_pk = addr(1);
    let mint_wsol = addr(2);
    let mint_a = addr(3);
    let mint_b = addr(4);
    let source_ata_pk = addr(5);
    let inter_a_pk = addr(6);
    let inter_b_pk = addr(7);

    // Build 38 accounts so one hop can pass full MAX_HOP_ACCOUNTS (32).
    let mut mocks = vec![
        MockAccount::new(payer_pk, addr(99), true, true, false, &[]),
        MockAccount::new_token_account(
            source_ata_pk,
            TOKEN_PROGRAM_ID,
            mint_wsol,
            payer_pk,
            2_000_000,
            165,
            true,
        ),
        MockAccount::new_token_account(
            inter_a_pk,
            TOKEN_PROGRAM_ID,
            mint_a,
            payer_pk,
            0,
            165,
            true,
        ),
        MockAccount::new_token_account(
            inter_b_pk,
            TOKEN_2022_PROGRAM_ID,
            mint_b,
            payer_pk,
            0,
            170,
            true,
        ),
        MockAccount::new(RAYDIUM_V4_PROGRAM_ID, addr(98), false, false, true, &[]),
        MockAccount::new(ORCA_WHIRLPOOL_PROGRAM_ID, addr(98), false, false, true, &[]),
        MockAccount::new(METEORA_DLMM_PROGRAM_ID, addr(98), false, false, true, &[]),
    ];
    for i in 7..39u8 {
        mocks.push(MockAccount::new(addr(i + 20), addr(97), false, false, false, &[]));
    }
    let dlmm_32_indices: Vec<u8> = (7..39u8).collect();
    assert_eq!(dlmm_32_indices.len(), MAX_HOP_ACCOUNTS);

    let wire = encode_wire(
        WIRE_VERSION,
        0, // Own-WSOL mode
        3,
        1,
        1_000_000,
        20_000,
        0,
        &[
            LegWireSpec {
                dex_variant: VARIANT_RAYDIUM_V4,
                a_to_b: 0,
                prog_idx: 4,
                in_ata_idx: 1,
                out_ata_idx: 2,
                writable_mask: 0b110,
                signer_mask: 0b001,
                acct_indices: vec![0, 1, 2],
            },
            LegWireSpec {
                dex_variant: VARIANT_ORCA_WHIRLPOOL_V2,
                a_to_b: 0,
                prog_idx: 5,
                in_ata_idx: 2,
                out_ata_idx: 3,
                writable_mask: 0b110,
                signer_mask: 0b001,
                acct_indices: vec![0, 2, 3],
            },
            LegWireSpec {
                dex_variant: VARIANT_METEORA_DLMM_SWAP2,
                a_to_b: 1,
                prog_idx: 6,
                in_ata_idx: 3,
                out_ata_idx: 1,
                writable_mask: 0,
                signer_mask: 0,
                acct_indices: dlmm_32_indices,
            },
        ],
    );

    let views: Vec<AccountView> = mocks.iter_mut().map(|m| m.view()).collect();
    let invoker = MockHopInvoker::new(vec![
        MockLegAction::Success { out_delta: 420_000 },
        MockLegAction::Success { out_delta: 888_888 },
        MockLegAction::Success { out_delta: 1_025_000 },
    ]);
    execute_with_invoker(&router_id, &views, &wire, &invoker).expect("3-hop own-wsol passes");
    let obs = invoker.observed_inputs.borrow();
    assert_eq!(obs[0].1, 1_000_000);
    assert_eq!(obs[1].1, 420_000);
    assert_eq!(obs[2].1, 888_888);
    assert_eq!(mocks[1].token_amount(), 2_025_000);

    // Also run `execute` (real PinocchioCpiInvoker) to verify 32-account stack bounds work on host!
    let err = execute(&router_id, &views, &wire).unwrap_err();
    assert_eq!(err, ProgramError::Custom(ERR_ZERO_OUTPUT_BASE));
}

#[test]
fn rejects_malformed_wire_whitelist_aliasing_owner_and_privilege_escalation() {
    let router_id = addr(200);
    let base = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);

    // 1. Every truncation + trailing byte
    for cut in 0..base.wire.len() {
        assert_eq!(
            parse_route(&base.wire[..cut], base.mocks.len()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT)),
            "cut {cut} must fail"
        );
    }
    let mut with_tail = base.wire.clone();
    with_tail.push(0);
    assert_eq!(
        parse_route(&with_tail, base.mocks.len()),
        Err(ProgramError::Custom(ERR_INVALID_INPUT))
    );

    // 2. Header validation failures
    for mutate in [
        Box::new(|b: &mut Vec<u8>| b[0] = 2) as Box<dyn Fn(&mut Vec<u8>)>, // bad version
        Box::new(|b: &mut Vec<u8>| b[1] = 0x02),                           // unknown flag bit
        Box::new(|b: &mut Vec<u8>| b[2] = 1),                              // n_legs = 1
        Box::new(|b: &mut Vec<u8>| b[2] = 4),                              // n_legs = 4
        Box::new(|b: &mut Vec<u8>| b[3] = 99),                             // source_ata_idx OOB
        Box::new(|b: &mut Vec<u8>| b[4..12].copy_from_slice(&0u64.to_le_bytes())), // amount_in = 0
        Box::new(|b: &mut Vec<u8>| b[20..28].copy_from_slice(&999_999u64.to_le_bytes())), // repay < amount_in
        Box::new(|b: &mut Vec<u8>| b[1] = 0),                              // non-kamino with repay != 0
        Box::new(|b: &mut Vec<u8>| b[28] = 8),                             // dex_variant = 8
        Box::new(|b: &mut Vec<u8>| b[29] = 2),                             // a_to_b = 2
        Box::new(|b: &mut Vec<u8>| b[28 + 13] = 0),                        // acct_count = 0
        Box::new(|b: &mut Vec<u8>| b[28 + 13] = 33),                       // acct_count = 33
        Box::new(|b: &mut Vec<u8>| {
            // high bit in writable_mask beyond acct_count=4
            b[28 + 5..28 + 9].copy_from_slice(&(1u32 << 4).to_le_bytes());
        }),
    ] {
        let mut bad = base.wire.clone();
        mutate(&mut bad);
        assert_eq!(
            parse_route(&bad, base.mocks.len()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 3. Program outside whitelist (prog_idx points to payer/fake program instead of CPMM)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        fix.wire[28 + 2] = 0; // prog_idx = 0 (payer_pk != RAYDIUM_CPMM_PROGRAM_ID)
        let views = fix.views();
        assert_eq!(
            execute(&router_id, &views, &fix.wire),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 4. Unowned / fake token account (owner != TOKEN_PROGRAM_ID)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        fix.mocks[2] = MockAccount::new_token_account(
            addr(5),
            addr(77), // fake token program
            addr(3),
            addr(1),
            0,
            165,
            true,
        );
        let views = fix.views();
        assert_eq!(
            execute(&router_id, &views, &fix.wire),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 5. Token account owned by attacker (not source_owner / signer)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        fix.mocks[2] = MockAccount::new_token_account(
            addr(5),
            TOKEN_PROGRAM_ID,
            addr(3),
            addr(88), // attacker owner!
            0,
            165,
            true,
        );
        let views = fix.views();
        assert_eq!(
            execute(&router_id, &views, &fix.wire),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 6. Same address aliased at two different indices (source_ata == inter_ata by pubkey!)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        fix.mocks[2] = MockAccount::new_token_account(
            addr(4), // SAME address as source_ata!
            TOKEN_PROGRAM_ID,
            addr(3),
            addr(1),
            0,
            165,
            true,
        );
        let views = fix.views();
        assert_eq!(
            execute(&router_id, &views, &fix.wire),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 7. Privilege escalation: signer_mask demands signer on non-signer account
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        // Set bit 1 in leg 0 signer_mask (acct_indices[1] = 1 = source_ata, not signer)
        fix.wire[28 + 9..28 + 13].copy_from_slice(&0b0010u32.to_le_bytes());
        let views = fix.views();
        assert_eq!(
            execute(&router_id, &views, &fix.wire),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 8. Wrong signer aliasing: an unrelated account signs while `source_owner` is NOT a signer
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        fix.mocks[0] = MockAccount::new(addr(1), addr(99), false, false, false, &[]);
        fix.mocks[3] = MockAccount::new(RAYDIUM_V4_PROGRAM_ID, addr(98), true, false, true, &[]);
        let views = fix.views();
        assert_eq!(
            execute_with_invoker(
                &router_id,
                &views,
                &fix.wire,
                &MockHopInvoker::new(vec![
                    MockLegAction::Success { out_delta: 400_000 },
                    MockLegAction::Success { out_delta: 1_060_000 },
                ]),
            ),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }
}

#[test]
fn fuzz_wire_parser_and_router_never_panic_on_5000_mutated_payloads() {
    let router_id = addr(200);
    let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
    let base_wire = fix.wire.clone();
    let views = fix.views();
    let invoker = MockHopInvoker::new(vec![
        MockLegAction::Success { out_delta: 100 },
        MockLegAction::Success { out_delta: 1_060_000 },
        MockLegAction::Success { out_delta: 1_060_000 },
    ]);

    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u64 = || -> u64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for iter in 0..5_000 {
        let mut buf = if iter % 3 == 0 {
            let len = (next_u64() as usize) % 160;
            (0..len).map(|_| (next_u64() & 0xFF) as u8).collect::<Vec<u8>>()
        } else {
            let mut m = base_wire.clone();
            let mutations = 1 + (next_u64() as usize % 4);
            for _ in 0..mutations {
                let pos = (next_u64() as usize) % m.len();
                m[pos] = (next_u64() & 0xFF) as u8;
            }
            if next_u64() % 5 == 0 {
                let trunc = (next_u64() as usize) % m.len();
                m.truncate(trunc);
            }
            m
        };
        let _ = parse_route(&buf, views.len());
        let _ = execute_with_invoker(&router_id, &views, &buf, &invoker);
        buf.clear();
    }
}

#[test]
fn rejects_kamino_repay_shortfall_even_with_preexisting_source_ata_balance() {
    let router_id = addr(200);
    let amount_in = 10_000_000u64;
    let repay_total = 10_000_100u64; // includes 100 Kamino flash fee
    let preexisting = 50_000u64; // prior USDC profit remaining in borrow_ata
    let mut fix = TwoHopFixture::new(
        preexisting + amount_in,
        amount_in,
        0, // min_gross_delta == 0
        repay_total,
        true,
        false,
    );
    let views = fix.views();
    // Swaps return exactly 10_000_000 (< repay_total 10_000_100).
    // Gross balance is 10_050_000 >= repay_total, so a naive `end_balance < repay_total`
    // check passes, masking the Kamino repay shortfall on repeat USDC cycles.
    let invoker = MockHopInvoker::new(vec![
        MockLegAction::Success { out_delta: 20_000 },
        MockLegAction::Success { out_delta: 10_000_000 },
    ]);
    assert_eq!(
        execute_with_invoker(&router_id, &views, &fix.wire, &invoker),
        Err(ProgramError::Custom(ERR_KAMINO_REPAY_SHORTFALL))
    );
}

#[test]
fn rejects_uninitialized_frozen_multisig_mint_cosplay_and_non_executable_program() {
    let router_id = addr(200);
    let ok_invoker = || {
        MockHopInvoker::new(vec![
            MockLegAction::Success { out_delta: 400_000 },
            MockLegAction::Success { out_delta: 1_060_000 },
        ])
    };

    // 1. Uninitialized token account (data[108] == 0)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let mut raw = vec![0u8; 165];
        raw[0..32].copy_from_slice(addr(3).as_ref());
        raw[32..64].copy_from_slice(addr(1).as_ref());
        raw[108] = 0; // Uninitialized
        fix.mocks[2] = MockAccount::new(addr(5), TOKEN_PROGRAM_ID, false, true, false, &raw);
        let views = fix.views();
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &ok_invoker()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 2. Frozen token account (data[108] == 2)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        let mut raw = vec![0u8; 165];
        raw[0..32].copy_from_slice(addr(2).as_ref());
        raw[32..64].copy_from_slice(addr(1).as_ref());
        raw[64..72].copy_from_slice(&1_000_000u64.to_le_bytes());
        raw[108] = 2; // Frozen
        fix.mocks[1] = MockAccount::new(addr(4), TOKEN_PROGRAM_ID, false, true, false, &raw);
        let views = fix.views();
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &ok_invoker()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 3. SPL Multisig (355 bytes)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, true);
        let mut raw = vec![0u8; 355];
        raw[0..32].copy_from_slice(addr(3).as_ref());
        raw[32..64].copy_from_slice(addr(1).as_ref());
        raw[108] = 1;
        raw[165] = 2;
        fix.mocks[2] = MockAccount::new(addr(5), TOKEN_2022_PROGRAM_ID, false, true, false, &raw);
        let views = fix.views();
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &ok_invoker()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 4. Extended Token-2022 Mint cosplay (data.len() > 165 with data[165] == 1)
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, true);
        let mut raw = vec![0u8; 172];
        raw[0..32].copy_from_slice(addr(3).as_ref());
        raw[32..64].copy_from_slice(addr(1).as_ref());
        raw[108] = 1;
        raw[165] = 1; // AccountType::Mint instead of Account(2)!
        fix.mocks[2] = MockAccount::new(addr(5), TOKEN_2022_PROGRAM_ID, false, true, false, &raw);
        let views = fix.views();
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &ok_invoker()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }

    // 5. Non-executable program account matching expected DEX pubkey
    {
        let mut fix = TwoHopFixture::new(1_000_000, 1_000_000, 50_000, 1_000_010, true, false);
        fix.mocks[3] = MockAccount::new(RAYDIUM_CPMM_PROGRAM_ID, addr(98), false, false, false, &[]);
        let views = fix.views();
        assert_eq!(
            execute_with_invoker(&router_id, &views, &fix.wire, &ok_invoker()),
            Err(ProgramError::Custom(ERR_INVALID_INPUT))
        );
    }
}
