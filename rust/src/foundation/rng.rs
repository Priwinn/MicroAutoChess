/// Owned, copyable RNG (xorshift64*) — same algorithm as the C# engine's
/// `DeterministicRandom`, so streams match when call order matches.
#[derive(Clone, Debug)]
pub struct DeterministicRandom {
    state: u64,
}

impl DeterministicRandom {
    pub fn new(seed: i32) -> Self {
        let mut s = ((seed as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_add(0x2545_F491_4F6C_DD1D);
        if s == 0 {
            s = 0x9E37_79B9_7F4A_7C15;
        }
        let mut r = Self { state: s };
        r.next_ulog();
        r
    }

    pub fn state(&self) -> u64 {
        self.state
    }

    pub fn set_state(&mut self, s: u64) {
        self.state = if s == 0 { 0x9E37_79B9_7F4A_7C15 } else { s };
    }

    pub fn clone(&self) -> Self {
        Self { state: self.state }
    }

    pub fn next_ulog(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn next(&mut self) -> i32 {
        self.next_int(i32::MAX)
    }

    pub fn next_int(&mut self, max_exclusive: i32) -> i32 {
        assert!(max_exclusive > 0, "max_exclusive must be positive");
        (self.next_ulog() % max_exclusive as u64) as i32
    }

    pub fn next_double(&mut self) -> f64 {
        ((self.next_ulog() >> 11) as f64) * (1.0 / 9007199254740992.0)
    }

    pub fn next_seed(&mut self) -> i32 {
        (self.next_ulog() >> 32) as i32
    }
}

impl Default for DeterministicRandom {
    fn default() -> Self {
        Self::new(0)
    }
}
