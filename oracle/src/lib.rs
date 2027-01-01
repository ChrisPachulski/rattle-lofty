//! What the differential tests share: a seeded generator, and damage done to files.

/// SplitMix64. Every test names its seed and prints it.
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

    /// A number from `low` to `high`, both included.
    pub fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.below(high - low + 1)
    }

    pub fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

/// The file with a few bytes changed, or cut short, or with a piece removed or repeated.
pub fn mutate(random: &mut Random, bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    if out.is_empty() {
        return out;
    }
    let len = out.len() as u64;
    match random.below(8) {
        0 => out.truncate(random.below(len) as usize),
        1 => {
            let from = random.below(len) as usize;
            let to = (from + random.range(1, 16) as usize).min(out.len());
            out.drain(from..to);
        }
        2 => {
            let from = random.below(len) as usize;
            let to = (from + random.range(1, 16) as usize).min(out.len());
            let piece = out[from..to].to_vec();
            out.splice(from..from, piece);
        }
        _ => {
            // Half the time near the start, where headers are.
            let reach = if random.chance(2) { len } else { len.min(200) };
            for _ in 0..random.range(1, 4) {
                let at = random.below(reach) as usize;
                out[at] = match random.below(4) {
                    0 => 0,
                    1 => 0xff,
                    2 => out[at] ^ (1 << random.below(8)),
                    _ => random.next() as u8,
                };
            }
        }
    }
    out
}
