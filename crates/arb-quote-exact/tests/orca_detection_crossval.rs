//! Cross-validation: detection-layer Orca tick-array parser (issue #4)
//! against the bit-exact reference parser on REAL mainnet bytes.
//!
//! `arb_dex_parsers::tick_array::parse_orca_tick_array` (f64 detection
//! snapshot path) and `arb_quote_exact::whirlpool::parse_tick_array`
//! (bit-exact quote path, already validated at 0-lamport error on real
//! swaps) must produce identical `liquidity_net` for every initialized
//! tick, keyed by the DERIVED tick index `start + i*tick_spacing` — the
//! FixedTick layout stores no per-tick index, so matching by sequential
//! position would silently misalign sparse arrays.
//!
//! Declines are checked too: when the detection parser returns None the
//! account's discriminator must NOT be the fixed tick-array one —
//! otherwise the parser is refusing a real fixed array (a gap, not a
//! decline-by-design).

use std::collections::BTreeMap;
use std::path::Path;

use arb_dex_parsers::tick_array::parse_orca_tick_array;
use arb_quote_exact::whirlpool;
use base64::Engine;
use serde_json::Value;

const WHIRL: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
/// Fixed tick-array discriminator (sha256("account:TickArray")[0..8]).
const FIXED_TA_DISC: [u8; 8] = [0x45, 0x61, 0xbd, 0xbe, 0x6e, 0x07, 0x42, 0xbb];

fn fixture_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("mainnet")
}

fn load_fixture(p: &Path) -> (Value, BTreeMap<String, (String, Vec<u8>)>) {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    let accts = v["accounts"]
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(k, a)| {
            if a.is_null() {
                return None;
            }
            let d = base64::engine::general_purpose::STANDARD
                .decode(a["data_b64"].as_str().unwrap())
                .unwrap();
            Some((k.clone(), (a["owner"].as_str().unwrap().to_string(), d)))
        })
        .collect();
    (v, accts)
}

#[test]
fn detection_parser_matches_exact_parser_on_mainnet_bytes() {
    let mut fixtures = 0u32;
    let mut arrays_checked = 0u32;
    let mut ticks_checked = 0u64;
    let mut mismatches: Vec<String> = Vec::new();
    let mut declined_fixed = 0u32;
    let mut declined_other = 0u32;

    for e in std::fs::read_dir(fixture_dir()).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if !name.starts_with("orca_whirlpool_") {
            continue;
        }
        fixtures += 1;
        let (v, accts) = load_fixture(&p);
        let pool = &accts[v["pool"].as_str().unwrap()].1;
        let tick_spacing =
            i32::from(u16::from_le_bytes([pool[whirlpool::off::TICK_SPACING], pool[whirlpool::off::TICK_SPACING + 1]]));

        for (key, (owner, data)) in &accts {
            if owner != WHIRL || data.len() == whirlpool::WHIRLPOOL_LEN || data.len() <= 1000 {
                continue;
            }
            // Same candidate set the mainnet harness feeds the quoter.
            let det = parse_orca_tick_array(data, Some(tick_spacing));
            match det {
                None => {
                    if data[..8] == FIXED_TA_DISC {
                        declined_fixed += 1;
                        mismatches.push(format!("{name}:{key}: detection refused a fixed tick array"));
                    } else {
                        declined_other += 1;
                    }
                }
                Some(det_ticks) => {
                    let exact = whirlpool::parse_tick_array(data)
                        .unwrap_or_else(|_| panic!("{name}:{key}: exact parser failed"));
                    let det_map: BTreeMap<i32, i128> = det_ticks.into_iter().collect();
                    let mut n_init = 0usize;
                    for (i, t) in exact.ticks.iter().enumerate() {
                        if !t.initialized {
                            continue;
                        }
                        n_init += 1;
                        let tick = exact.start_tick_index + (i as i32) * tick_spacing;
                        ticks_checked += 1;
                        match det_map.get(&tick) {
                            None => mismatches.push(format!(
                                "{name}:{key}: tick {tick} initialized in exact, missing in detection"
                            )),
                            Some(&liq) if liq != t.liquidity_net => mismatches.push(format!(
                                "{name}:{key}: tick {tick} liquidity_net {liq} (detection) != {} (exact)",
                                t.liquidity_net
                            )),
                            _ => {}
                        }
                    }
                    if det_map.len() != n_init {
                        mismatches.push(format!(
                            "{name}:{key}: detection returned {} ticks, exact has {n_init} initialized",
                            det_map.len()
                        ));
                    }
                    arrays_checked += 1;
                }
            }
        }
    }

    println!(
        "[crossval] fixtures={fixtures} arrays={arrays_checked} ticks={ticks_checked} \
         declined_other={declined_other} declined_fixed={declined_fixed} mismatches={}",
        mismatches.len()
    );
    assert!(fixtures > 0, "no orca fixtures found");
    assert!(arrays_checked > 0, "no tick arrays cross-validated");
    assert!(
        mismatches.is_empty(),
        "detection vs exact parser diverged:\n{}",
        mismatches.join("\n")
    );
}
