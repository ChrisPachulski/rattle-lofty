use std::time::Duration;

/// SplitMix64.
pub struct Random {
    state: u64,
}

impl Random {
    pub fn new(seed: u64) -> Random {
        Random { state: seed }
    }

    pub fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Depends on every value added and on their order.
pub struct Checksum {
    state: u64,
}

impl Checksum {
    pub fn new() -> Checksum {
        Checksum {
            state: 0xcbf2_9ce4_8422_2325,
        }
    }

    pub fn add(&mut self, value: u64) {
        self.state = (self.state.rotate_left(23) ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    pub fn add_bytes(&mut self, bytes: &[u8]) {
        self.add(bytes.len() as u64);
        for byte in bytes {
            self.state = (self.state ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

pub fn report(name: &str, iterations: usize, spent: Duration, checksum: Checksum) {
    println!(
        "{} {} {} {:016x}",
        name,
        iterations,
        spent.as_nanos(),
        checksum.state
    );
}
