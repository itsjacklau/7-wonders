//! Python's `random.Random`. A saved game is its seed and its moves, so the same seed must deal the same cards.

use sha2::{Digest, Sha512};

const N: usize = 624;
const M: usize = 397;

#[derive(Clone)]
pub struct Rng {
    state: [u32; N],
    at: usize,
}

impl Rng {
    /// `random.Random(seed)` with an integer.
    pub fn new(seed: impl Into<u128>) -> Self {
        let seed: u128 = seed.into();
        let words = (128 - seed.leading_zeros()).div_ceil(32).max(1);
        Self::from_key(&(0..words).map(|k| (seed >> (32 * k)) as u32).collect::<Vec<_>>())
    }

    /// Random numbers that nobody can work out, for one request. A session or a password never comes from here.
    pub fn secret() -> Self {
        let mut seed = [0; 16];
        getrandom::fill(&mut seed).expect("random numbers from the system");
        Self::new(u128::from_le_bytes(seed))
    }

    /// `random.Random(seed)` with a text: its bytes and their SHA-512, as one large number.
    pub fn from_text(seed: &str) -> Self {
        let mut bytes = seed.as_bytes().to_vec();
        bytes.extend(Sha512::digest(seed.as_bytes()));
        bytes.reverse();
        let mut key: Vec<u32> = bytes
            .chunks(4)
            .map(|c| c.iter().rev().fold(0, |word, &b| word << 8 | u32::from(b)))
            .collect();
        while key.len() > 1 && key.last() == Some(&0) {
            key.pop();
        }
        Self::from_key(&key)
    }

    /// `random.Random(seed)` with a number from `random()`, which Python seeds with its hash.
    pub fn from_fraction(seed: f64) -> Self {
        Self::new(hash_fraction(seed))
    }

    fn from_key(key: &[u32]) -> Self {
        let mut s = [0u32; N];
        s[0] = 19_650_218;
        for i in 1..N {
            s[i] = 1_812_433_253u32
                .wrapping_mul(s[i - 1] ^ s[i - 1] >> 30)
                .wrapping_add(i as u32);
        }
        let (mut i, mut j) = (1, 0);
        for _ in 0..N.max(key.len()) {
            s[i] = (s[i] ^ (s[i - 1] ^ s[i - 1] >> 30).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                s[0] = s[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 1..N {
            s[i] = (s[i] ^ (s[i - 1] ^ s[i - 1] >> 30).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                s[0] = s[N - 1];
                i = 1;
            }
        }
        s[0] = 0x8000_0000;
        Self { state: s, at: N }
    }

    fn next(&mut self) -> u32 {
        if self.at == N {
            for k in 0..N {
                let y = self.state[k] & 0x8000_0000 | self.state[(k + 1) % N] & 0x7fff_ffff;
                let odd = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                self.state[k] = self.state[(k + M) % N] ^ y >> 1 ^ odd;
            }
            self.at = 0;
        }
        let mut y = self.state[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= y << 7 & 0x9d2c_5680;
        y ^= y << 15 & 0xefc6_0000;
        y ^ y >> 18
    }

    /// `getrandbits`, for up to 64 bits.
    pub fn bits(&mut self, count: u32) -> u64 {
        assert!((1..=64).contains(&count));
        if count <= 32 {
            return u64::from(self.next() >> (32 - count));
        }
        let low = u64::from(self.next());
        low | u64::from(self.next() >> (64 - count)) << 32
    }

    /// `random()`: at least 0 and less than 1.
    pub fn fraction(&mut self) -> f64 {
        let (a, b) = (self.next() >> 5, self.next() >> 6);
        (f64::from(a) * 67_108_864.0 + f64::from(b)) / 9_007_199_254_740_992.0
    }

    /// `randrange(n)`.
    pub fn below(&mut self, n: usize) -> usize {
        assert!(n > 0, "nothing to choose from");
        let count = usize::BITS - n.leading_zeros();
        loop {
            let found = self.bits(count) as usize;
            if found < n {
                return found;
            }
        }
    }

    pub fn choice<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }

    pub fn sample<T: Clone>(&mut self, from: &[T], count: usize) -> Vec<T> {
        let n = from.len();
        assert!(count <= n, "a sample larger than what it is from");
        // Python keeps a list of what is left, or for a small sample of many, a set of what is taken.
        let mut limit = 21;
        if count > 5 {
            let mut power = 1;
            while power < count * 3 {
                power *= 4;
            }
            limit += power;
        }
        if n <= limit {
            let mut left = from.to_vec();
            return (0..count)
                .map(|i| {
                    let j = self.below(n - i);
                    let found = left[j].clone();
                    left[j] = left[n - i - 1].clone();
                    found
                })
                .collect();
        }
        let mut taken = Vec::with_capacity(count);
        while taken.len() < count {
            let j = self.below(n);
            if !taken.contains(&j) {
                taken.push(j);
            }
        }
        taken.into_iter().map(|j| from[j].clone()).collect()
    }
}

/// Python's hash of a number from 0 to 1: its value modulo the prime 2^61 - 1.
fn hash_fraction(value: f64) -> u64 {
    const BITS: i64 = 61;
    const PRIME: u64 = (1 << BITS) - 1;
    if value == 0.0 {
        return 0;
    }
    let raw = value.to_bits();
    let exponent = (raw >> 52 & 0x7ff) as i64;
    assert!(value > 0.0 && value < 1.0 && exponent > 0);
    let whole = raw & ((1 << 52) - 1) | 1 << 52; // value = whole * 2^(exponent - 1075)
    let turn = (exponent - 1075).rem_euclid(BITS) as u32;
    let product = u128::from(whole) << turn;
    (product % u128::from(PRIME)) as u64
}
