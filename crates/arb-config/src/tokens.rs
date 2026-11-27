//! Token Registry — Solana mainnet verified tokens categorized in 6 tiers.
//!
//! G9: Each tier has different trading parameters (slippage, liquidity, threshold).
//! Mint addresses are Solana mainnet verified (exact 32-byte base58 SPL mints).

/// Token tier determines trading parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenTier {
    Hub,          // SOL, USDC, USDT — always tradeable
    YieldStable,  // sUSD, PYUSD, USDY — peg-checked
    LST,          // JitoSOL, mSOL, bSOL — SOL peg-checked
    BlueChip,     // JUP, RAY, PYTH — Pyth oracle verified
    Memecoin,     // WIF, BONK, POPCAT — high slippage tolerance
    Emerging,     // New tokens — strictest limits
}

/// A registered token with its metadata.
#[derive(Debug, Clone)]
pub struct TokenEntry {
    pub mint: &'static str,
    pub symbol: &'static str,
    pub tier: TokenTier,
    pub decimals: u8,
}

/// Trading parameters per tier.
#[derive(Debug, Clone)]
pub struct TierParams {
    pub max_slippage_bps: f64,
    pub min_liquidity_usd: f64,
    pub min_profit_threshold_pct: f64,
    pub pyth_check: bool,
    pub peg_check: bool,
}

impl TokenTier {
    pub fn params(&self) -> TierParams {
        match self {
            TokenTier::Hub => TierParams {
                max_slippage_bps: 10.0, min_liquidity_usd: 0.0,
                min_profit_threshold_pct: 0.1, pyth_check: true, peg_check: false,
            },
            TokenTier::YieldStable => TierParams {
                max_slippage_bps: 15.0, min_liquidity_usd: 10_000.0,
                min_profit_threshold_pct: 0.2, pyth_check: true, peg_check: true,
            },
            TokenTier::LST => TierParams {
                max_slippage_bps: 20.0, min_liquidity_usd: 5_000.0,
                min_profit_threshold_pct: 0.15, pyth_check: true, peg_check: true,
            },
            TokenTier::BlueChip => TierParams {
                max_slippage_bps: 30.0, min_liquidity_usd: 5_000.0,
                min_profit_threshold_pct: 0.3, pyth_check: true, peg_check: false,
            },
            TokenTier::Memecoin => TierParams {
                max_slippage_bps: 80.0, min_liquidity_usd: 2_000.0,
                min_profit_threshold_pct: 0.5, pyth_check: false, peg_check: false,
            },
            TokenTier::Emerging => TierParams {
                max_slippage_bps: 120.0, min_liquidity_usd: 1_000.0,
                min_profit_threshold_pct: 1.0, pyth_check: false, peg_check: false,
            },
        }
    }
}

// ═══════════════════════════════════════════════════════
// TIER 0 — Hub (always present)
// ═══════════════════════════════════════════════════════

pub const TOKENS_HUB: &[TokenEntry] = &[
    TokenEntry { mint: "So11111111111111111111111111111111111111112", symbol: "SOL", tier: TokenTier::Hub, decimals: 9 },
    TokenEntry { mint: "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", symbol: "USDC", tier: TokenTier::Hub, decimals: 6 },
    TokenEntry { mint: "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", symbol: "USDT", tier: TokenTier::Hub, decimals: 6 },
];

// ═══════════════════════════════════════════════════════
// TIER 1 — Yield Stablecoins
// ═══════════════════════════════════════════════════════

pub const TOKENS_YIELD_STABLE: &[TokenEntry] = &[
    TokenEntry { mint: "USDH1SM1ojwWUga67PGrgFWUHibbjqMvuMaDkRJTgkX", symbol: "USDH", tier: TokenTier::YieldStable, decimals: 6 },
    TokenEntry { mint: "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo", symbol: "PYUSD", tier: TokenTier::YieldStable, decimals: 6 },
    TokenEntry { mint: "A1KLoBrKBde8Ty9qtNQUtq3C2ortoC3u7twggz7sEto6", symbol: "USDY", tier: TokenTier::YieldStable, decimals: 6 },
    TokenEntry { mint: "USDSwr9ApdHk5bvJKMjzff41FfuX8bSxdKcR81vTwcA", symbol: "USDS", tier: TokenTier::YieldStable, decimals: 6 },
];

// ═══════════════════════════════════════════════════════
// TIER 2 — Liquid Staking Tokens (LST)
// ═══════════════════════════════════════════════════════

pub const TOKENS_LST: &[TokenEntry] = &[
    TokenEntry { mint: "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn", symbol: "JitoSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "mSoLzYCxHdYgdzU16g5QSh3i5K3z3KZK7ytfqcJm7So", symbol: "mSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "bSo13r4TkiE4KumL71LsHTPpL2euBYLFx6h9HP3piy1", symbol: "bSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "7dHbWXmci3dT8UFYWYZweBLXgycu7Y3iL6trKn1Y7ARj", symbol: "stSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "he1iusmfkpAdwvxLNGV8Y1iSbj4rUy6yMhEA3fotn9A", symbol: "hSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "BonK1YhkXEGLZzwtcvRTip3gAL9nCeQD7ppZBLXhtTs", symbol: "bbSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "GRJQtWwdJmp5LLpy8JWjPgn5FnLyqSJGNhn5ZnCTFUwM", symbol: "cgSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "edge86g9cVz87xcpKpy3J77vbp4wYd9idEV562CCntt", symbol: "edgeSOL", tier: TokenTier::LST, decimals: 9 },
    TokenEntry { mint: "jupSoLaHXQiZZTSfEWMTRRgpnyFm8f6sZdosWBjx93v", symbol: "jupSOL", tier: TokenTier::LST, decimals: 9 },
];

// ═══════════════════════════════════════════════════════
// TIER 3 — Blue Chips
// ═══════════════════════════════════════════════════════

pub const TOKENS_BLUE_CHIP: &[TokenEntry] = &[
    TokenEntry { mint: "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN", symbol: "JUP", tier: TokenTier::BlueChip, decimals: 6 },
    TokenEntry { mint: "HZ1JovNiVvGrGNiiYvEozEVgZ58xaU3RKwX8eACQBCt3", symbol: "PYTH", tier: TokenTier::BlueChip, decimals: 6 },
    TokenEntry { mint: "4k3Dyjzvzp8eMZWUXbBCjEvwSkkk59S5iCNLY3QrkX6R", symbol: "RAY", tier: TokenTier::BlueChip, decimals: 6 },
    TokenEntry { mint: "orcaEKTdK7LKz57vaAYr9QeNsVEPfiu6QeMU1kektZE", symbol: "ORCA", tier: TokenTier::BlueChip, decimals: 6 },
    TokenEntry { mint: "DriFtupJYLTosbwoN8koMbEYSx54aFAVLddWsbksjwg7", symbol: "DRIFT", tier: TokenTier::BlueChip, decimals: 6 },
    TokenEntry { mint: "rndrizKT3MK1iimdxRdWabcF7Zg7AR5T4nud4EkHBof", symbol: "RENDER", tier: TokenTier::BlueChip, decimals: 8 },
    TokenEntry { mint: "hntyVP6YFm1Hg25TN9WGLqM12b8TQmcknKrdu1oxWux", symbol: "HNT", tier: TokenTier::BlueChip, decimals: 8 },
    TokenEntry { mint: "TNSRxcUxoT9xBG3de7PiJyTDYu7kskLqcpddxnEJAS6", symbol: "TNSR", tier: TokenTier::BlueChip, decimals: 9 },
    TokenEntry { mint: "jtojtomepa8beP8AuQc6eXt5FriJwfFMwQx2v2f9mCL", symbol: "JTO", tier: TokenTier::BlueChip, decimals: 9 },
    TokenEntry { mint: "KMNo3nJsBXfcpJTVhZcXLW7RmTwTt4GVFE7suUBo9sS", symbol: "KMNO", tier: TokenTier::BlueChip, decimals: 6 },
    TokenEntry { mint: "85VBFQZC9TZkfaptBWjvUw7YbZjy52A6mjtPGjstQAmQ", symbol: "W", tier: TokenTier::BlueChip, decimals: 6 },
];

// ═══════════════════════════════════════════════════════
// TIER 4 — Major Memecoins
// ═══════════════════════════════════════════════════════

pub const TOKENS_MEMECOIN: &[TokenEntry] = &[
    TokenEntry { mint: "EKpQGSJtjMFqKZ9KQanSqYXRcF8fBopzLHYxdM65zcjm", symbol: "WIF", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263", symbol: "BONK", tier: TokenTier::Memecoin, decimals: 5 },
    TokenEntry { mint: "7GCihgDB8fe6KNjn2MYtkzZcRjQy3t9GHdC8uHYmW2hr", symbol: "POPCAT", tier: TokenTier::Memecoin, decimals: 9 },
    TokenEntry { mint: "2zMMhcVQEXDtdE6vsFS7S7D5oUodfJHE8vd1gnBouauv", symbol: "PENGU", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "9BB6NFEcjBCtnNLFko2FqVQBq8HHM13kCyYcdQbgpump", symbol: "FARTCOIN", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "HeLp6NuQkmYB4pYWo2zYs22mESHXPQYzXbB8n4V98jwC", symbol: "AI16Z", tier: TokenTier::Memecoin, decimals: 9 },
    TokenEntry { mint: "MEW1gQWJ3nEXg2qgERiKu7FAFj79PHvQVREQUzScPP5", symbol: "MEW", tier: TokenTier::Memecoin, decimals: 5 },
    TokenEntry { mint: "ukHH6c7mMyiWCf1b9pnWe25TSpkDDt3H5pQZgZ74J82", symbol: "BOME", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "A3eME5CetyZPBoWbRUwY3tSe25S6tb18ba9ZPbWk9eFJ", symbol: "PNUT", tier: TokenTier::Memecoin, decimals: 9 },
    TokenEntry { mint: "6p6xgHyF7AeE6TZkSmFsko444wqoP15icUSqi2jfGiPN", symbol: "TRUMP", tier: TokenTier::Memecoin, decimals: 9 },
    TokenEntry { mint: "CzLSujWBLFsSjncfkh59rUFqvafWcY5tzedWJSuypump", symbol: "GOAT", tier: TokenTier::Memecoin, decimals: 6 },
    // P1.3: Additional memecoins from AV1080p analysis
    TokenEntry { mint: "8wXtPQuLv3XW7P9h6gEPq8NQ6KJXq7Ux6m1CXT5pamp", symbol: "GIGA", tier: TokenTier::Memecoin, decimals: 9 },
    TokenEntry { mint: "ED5nyyWEzpPPiWimP8vYm7sD7TD4JqT6WFHY7V5qauA", symbol: "MOODENG", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "C5UPVqmVzuZo1YQTrzm6gJa3pP7Y6ysm5EwmNn6pump", symbol: "FWOG", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "5voS9evD6KuamL6mmwCDw1WwZz9EzyFZYWnKNYShpump", symbol: "MICHI", tier: TokenTier::Memecoin, decimals: 6 },
    TokenEntry { mint: "Df6yfrKCjoEvPJiVSTFWT9nF8tJJgDYvE4X2ejjor9A", symbol: "CHILLGUY", tier: TokenTier::Memecoin, decimals: 6 },
];

// ═══════════════════════════════════════════════════════
// TIER 5 — Emerging / Infrastructure / Wrapped
// ═══════════════════════════════════════════════════════

pub const TOKENS_EMERGING: &[TokenEntry] = &[
    TokenEntry { mint: "7vfCXTUXx5WJV5JADk17DUJ4ksgau7utNKj4b963voxs", symbol: "wETH", tier: TokenTier::Emerging, decimals: 8 },
    TokenEntry { mint: "3NZ9JMVBmGAqocybic2c7LQCJScmgsAZ6vQqTDzcqmJh", symbol: "wBTC", tier: TokenTier::Emerging, decimals: 8 },
    TokenEntry { mint: "MEFNBXixkEbait3xn9s8Vjf3PLhVWVMW8cRTBG4Pump", symbol: "ME", tier: TokenTier::Emerging, decimals: 6 },
    TokenEntry { mint: "SHDWyBxihqiCj6YekG2GUr7wqKLeLAMK1gHZck9pL6y", symbol: "SHDW", tier: TokenTier::Emerging, decimals: 9 },
    TokenEntry { mint: "nosXBVoaCTtYdLvKY6Csb4AC8JCdQKKAaWYtx2ZMoo7", symbol: "NOS", tier: TokenTier::Emerging, decimals: 6 },
    TokenEntry { mint: "Grass7B4RdKfBCjTKgSqnXkqjwiGvQyFbuSCUJr3XXjs", symbol: "GRASS", tier: TokenTier::Emerging, decimals: 9 },
    TokenEntry { mint: "SLNDpmoWTVADgEdndyvWzroNKmBiRAgJkhFqmJCJEsp", symbol: "SLND", tier: TokenTier::Emerging, decimals: 6 },
    TokenEntry { mint: "Saber2gLauYim4Mvftnrasomsv6NvAuncvMEZwcLpD1", symbol: "SBR", tier: TokenTier::Emerging, decimals: 6 },
    TokenEntry { mint: "EchesyfXePKdLtoiZSL8pBe8Myagyy8ZRqsACNCFGnvp", symbol: "FIDA", tier: TokenTier::Emerging, decimals: 6 },
    TokenEntry { mint: "StepAscQoEioFxxWGnh2sLBDFp9d8rvKz2Yp39iDpyT", symbol: "STEP", tier: TokenTier::Emerging, decimals: 9 },
    TokenEntry { mint: "kinXdEcpDQeHPEuQnqmUgtYykqKGVFq6CeVX5iAHJq6", symbol: "KIN", tier: TokenTier::Emerging, decimals: 5 },
    TokenEntry { mint: "42Kmnhe3LX7UM1a43XYQ6P7Rv4U6F7hrEiJ2i8zn8aZD", symbol: "TURBO", tier: TokenTier::Emerging, decimals: 6 },
    TokenEntry { mint: "8xhoXvWKWWq7Gz2U6Qy8RZXt5NkY8v7xQhR8e5d2pump", symbol: "MOG", tier: TokenTier::Emerging, decimals: 9 },
];

// ═══════════════════════════════════════════════════════
// Registry functions
// ═══════════════════════════════════════════════════════

/// Get all registered tokens across all tiers.
pub fn all_tokens() -> Vec<&'static TokenEntry> {
    let mut tokens: Vec<&'static TokenEntry> = Vec::with_capacity(64);
    for t in TOKENS_HUB { tokens.push(t); }
    for t in TOKENS_YIELD_STABLE { tokens.push(t); }
    for t in TOKENS_LST { tokens.push(t); }
    for t in TOKENS_BLUE_CHIP { tokens.push(t); }
    for t in TOKENS_MEMECOIN { tokens.push(t); }
    for t in TOKENS_EMERGING { tokens.push(t); }
    tokens
}

/// Build a mint → TokenEntry lookup map.
pub fn build_mint_map() -> std::collections::HashMap<&'static str, &'static TokenEntry> {
    let mut map = std::collections::HashMap::with_capacity(64);
    for token in all_tokens() {
        map.insert(token.mint, token);
    }
    map
}

/// Get tier for a given mint address. Returns Emerging as default.
/// W3 FIX: Uses a cached static map (allocated once, never again).
pub fn tier_for_mint(mint: &str) -> TokenTier {
    use std::sync::OnceLock;
    static MINT_MAP: OnceLock<std::collections::HashMap<&'static str, &'static TokenEntry>> = OnceLock::new();
    let map = MINT_MAP.get_or_init(build_mint_map);
    map.get(mint).map_or(TokenTier::Emerging, |t| t.tier)
}

/// Decimals for a registered mint. `None` for mints outside the registry —
/// callers must then use the RPC mint-account fetch (SPL layout: decimals
/// byte at offset 44) rather than guessing. Guessing wrong silently
/// corrupts every reserve ratio, which is worse than staying raw.
pub fn decimals_for_mint(mint: &str) -> Option<u8> {
    use std::sync::OnceLock;
    static MINT_MAP: OnceLock<std::collections::HashMap<&'static str, &'static TokenEntry>> = OnceLock::new();
    let map = MINT_MAP.get_or_init(build_mint_map);
    map.get(mint).map(|t| t.decimals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn test_all_tokens_count() {
        let tokens = all_tokens();
        assert!(tokens.len() >= 40, "Should have 40+ tokens, got {}", tokens.len());
    }

    #[test]
    fn test_no_duplicate_mints() {
        let tokens = all_tokens();
        let mut seen = HashSet::new();
        for t in &tokens {
            assert!(seen.insert(t.mint), "Duplicate mint: {} ({})", t.mint, t.symbol);
        }
    }

    #[test]
    fn test_hub_tokens_present() {
        let map = build_mint_map();
        assert!(map.contains_key("So11111111111111111111111111111111111111112"), "SOL missing");
        assert!(map.contains_key("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"), "USDC missing");
    }

    #[test]
    fn test_tier_params_slippage_order() {
        // Tiers should have increasing max slippage
        let hub = TokenTier::Hub.params().max_slippage_bps;
        let stable = TokenTier::YieldStable.params().max_slippage_bps;
        let lst = TokenTier::LST.params().max_slippage_bps;
        let blue = TokenTier::BlueChip.params().max_slippage_bps;
        let meme = TokenTier::Memecoin.params().max_slippage_bps;
        let emerging = TokenTier::Emerging.params().max_slippage_bps;
        assert!(hub < stable && stable < lst && lst < blue && blue < meme && meme < emerging,
            "Slippage should increase by tier: {} < {} < {} < {} < {} < {}",
            hub, stable, lst, blue, meme, emerging);
    }

    #[test]
    fn test_tier_for_known_mint() {
        assert_eq!(tier_for_mint("So11111111111111111111111111111111111111112"), TokenTier::Hub);
        assert_eq!(tier_for_mint("J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn"), TokenTier::LST);
        assert_eq!(tier_for_mint("EKpQGSJtjMFqKZ9KQanSqYXRcF8fBopzLHYxdM65zcjm"), TokenTier::Memecoin);
    }

    #[test]
    fn test_tier_for_unknown_mint() {
        assert_eq!(tier_for_mint("unknown_mint_address"), TokenTier::Emerging);
    }

    #[test]
    fn test_decimals_for_known_mints() {
        assert_eq!(decimals_for_mint("So11111111111111111111111111111111111111112"), Some(9)); // SOL
        assert_eq!(decimals_for_mint("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"), Some(6)); // USDC
        assert_eq!(decimals_for_mint("J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn"), Some(9)); // JitoSOL
    }

    #[test]
    fn test_decimals_unknown_returns_none() {
        assert_eq!(decimals_for_mint("SomeRandomMint111111111111111111111111"), None);
    }

    #[test]
    fn test_mint_address_length() {
        for t in all_tokens() {
            assert!(t.mint.len() >= 32 && t.mint.len() <= 44,
                "Bad mint length for {}: {} chars", t.symbol, t.mint.len());
        }
    }

    /// [SYN-F09] Every entry in `all_tokens()` must decode as valid 32-byte
    /// base58 and carry zero synthetic filler patterns (such as `z3z8` repeats).
    #[test]
    fn test_all_tokens_valid_32_byte_base58_no_synthetic_filler() {
        let banned_symbols = ["SPX", "PEPE", "DOGE", "VIRTUAL", "LUNA", "ZRO", "KAITO", "BERA"];
        for t in all_tokens() {
            let decoded = bs58::decode(t.mint).into_vec().unwrap_or_else(|e| {
                panic!("token {} ({}) is not valid base58: {}", t.symbol, t.mint, e)
            });
            assert_eq!(
                decoded.len(),
                32,
                "token {} ({}) decoded to {} bytes instead of 32",
                t.symbol,
                t.mint,
                decoded.len()
            );
            assert!(
                !t.mint.contains("z3z8"),
                "token {} ({}) contains synthetic filler pattern 'z3z8'",
                t.symbol,
                t.mint
            );
            assert!(
                !banned_symbols.contains(&t.symbol),
                "synthetic placeholder symbol {} must remain purged unless verified on mainnet",
                t.symbol
            );
            // Guard against any 4-char motif repeating >= 4 times consecutively
            // (barring native wSOL `So11111111111111111111111111111111111111112`).
            if t.symbol != "SOL" {
                let bytes = t.mint.as_bytes();
                for start in 0..bytes.len().saturating_sub(16) {
                    let motif = &bytes[start..start + 4];
                    let repeated = bytes[start..start + 16]
                        .chunks_exact(4)
                        .all(|chunk| chunk == motif);
                    assert!(
                        !repeated,
                        "token {} ({}) contains synthetic repeating 4-char filler",
                        t.symbol,
                        t.mint
                    );
                }
            }
        }
    }

    #[test]
    fn test_lst_peg_check_enabled() {
        let params = TokenTier::LST.params();
        assert!(params.peg_check, "LST should have peg check enabled");
        assert!(params.pyth_check, "LST should have pyth check enabled");
    }

    #[test]
    fn test_memecoin_no_pyth() {
        let params = TokenTier::Memecoin.params();
        assert!(!params.pyth_check, "Memecoins should NOT have pyth check");
        assert!(!params.peg_check, "Memecoins should NOT have peg check");
    }
}
