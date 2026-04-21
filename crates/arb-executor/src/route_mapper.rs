//! Route Mapper — Convert cycle node indices to mint addresses.
//!
//! G6b: Vec<u32> (node indices) → Vec<String> (mint addresses)
//! Critical integration point identified in DEX-Router notes (G8/S8).

use thiserror::Error;

#[derive(Error, Debug)]
pub enum RouteError {
    #[error("Node index {0} out of bounds (max {1})")]
    IndexOutOfBounds(u32, usize),
    #[error("Empty route")]
    EmptyRoute,
    #[error("Route must be a cycle (start != end)")]
    NotACycle,
}

/// Maps node indices to mint addresses using a mint registry.
pub struct RouteMapper {
    mints: Vec<String>,
}

impl RouteMapper {
    pub fn new(mints: Vec<String>) -> Self {
        Self { mints }
    }

    /// Convert a cycle path (node indices) to mint addresses.
    /// Validates: non-empty, indices in bounds, start == end (cycle).
    pub fn map_route(&self, path: &[u32]) -> Result<Vec<String>, RouteError> {
        if path.is_empty() {
            return Err(RouteError::EmptyRoute);
        }
        if path.len() < 3 {
            return Err(RouteError::NotACycle);
        }
        if path[0] != path[path.len() - 1] {
            return Err(RouteError::NotACycle);
        }

        let mut route = Vec::with_capacity(path.len());
        for &idx in path {
            let i = idx as usize;
            if i >= self.mints.len() {
                return Err(RouteError::IndexOutOfBounds(idx, self.mints.len()));
            }
            route.push(self.mints[i].clone());
        }
        Ok(route)
    }

    /// Get swap pairs from route: [(input_mint, output_mint), ...]
    /// For a cycle [A, B, C, A], returns [(A,B), (B,C), (C,A)]
    pub fn swap_pairs(&self, path: &[u32]) -> Result<Vec<(String, String)>, RouteError> {
        let mints = self.map_route(path)?;
        let pairs: Vec<_> = mints
            .windows(2)
            .map(|w| (w[0].clone(), w[1].clone()))
            .collect();
        Ok(pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_mapper() -> RouteMapper {
        RouteMapper::new(vec![
            "SOL_MINT".into(),
            "WIF_MINT".into(),
            "BONK_MINT".into(),
            "JUP_MINT".into(),
        ])
    }

    #[test]
    fn test_map_route_valid() {
        let m = make_mapper();
        let route = m.map_route(&[0, 1, 2, 0]).unwrap();
        assert_eq!(route, vec!["SOL_MINT", "WIF_MINT", "BONK_MINT", "SOL_MINT"]);
    }

    #[test]
    fn test_map_route_out_of_bounds() {
        let m = make_mapper();
        let err = m.map_route(&[0, 99, 2, 0]).unwrap_err();
        assert!(matches!(err, RouteError::IndexOutOfBounds(99, 4)));
    }

    #[test]
    fn test_map_route_empty() {
        let m = make_mapper();
        assert!(matches!(m.map_route(&[]), Err(RouteError::EmptyRoute)));
    }

    #[test]
    fn test_map_route_not_cycle() {
        let m = make_mapper();
        assert!(matches!(m.map_route(&[0, 1, 2]), Err(RouteError::NotACycle)));
    }

    #[test]
    fn test_swap_pairs() {
        let m = make_mapper();
        let pairs = m.swap_pairs(&[0, 1, 2, 0]).unwrap();
        assert_eq!(pairs.len(), 3);
        assert_eq!(pairs[0], ("SOL_MINT".into(), "WIF_MINT".into()));
        assert_eq!(pairs[1], ("WIF_MINT".into(), "BONK_MINT".into()));
        assert_eq!(pairs[2], ("BONK_MINT".into(), "SOL_MINT".into()));
    }
}
