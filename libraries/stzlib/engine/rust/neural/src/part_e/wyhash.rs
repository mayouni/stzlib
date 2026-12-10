//! Zig 0.15.2's `std.hash.Wyhash` (lib/std/hash/wyhash.zig), the hash part E keys two things by: the last logits
//! (neural_gen_logits_hash, seed 0x10917) and a vocabulary's identity (vocabSignature, seed 0x5eed_d1ce). Ported
//! line for line, the one-shot `hash` and the streaming `init` / `update` / `finish`, so a value written by either
//! library is the same number; checked against the Zig file's own test vectors.

const SECRET: [u64; 4] = [0xa076_1d64_78bd_642f, 0xe703_7ed1_a0b4_28db, 0x8ebc_6af0_9c88_c6e3, 0x5899_65cc_7537_4cc3];

fn read(n: usize, data: &[u8]) -> u64 {
    let mut b = [0u8; 8];
    b[..n].copy_from_slice(&data[..n]);
    u64::from_le_bytes(b)
}

fn mum(a: &mut u64, b: &mut u64) {
    let x = u128::from(*a).wrapping_mul(u128::from(*b));
    *a = u64::try_from(x & u128::from(u64::MAX)).expect("the low 64 bits");
    *b = u64::try_from(x >> 64).expect("the high 64 bits");
}

fn mix(a: u64, b: u64) -> u64 {
    let (mut a, mut b) = (a, b);
    mum(&mut a, &mut b);
    a ^ b
}

fn len_u64(n: usize) -> u64 {
    u64::try_from(n).expect("a length fits a u64")
}

/// The streaming hasher.
#[derive(Clone)]
pub struct Wyhash {
    a: u64,
    b: u64,
    state: [u64; 3],
    total_len: usize,
    buf: [u8; 48],
    buf_len: usize,
}

impl Wyhash {
    pub fn new(seed: u64) -> Wyhash {
        let s0 = seed ^ mix(seed ^ SECRET[0], SECRET[1]);
        Wyhash { a: 0, b: 0, state: [s0, s0, s0], total_len: 0, buf: [0; 48], buf_len: 0 }
    }

    pub fn update(&mut self, input: &[u8]) {
        self.total_len += input.len();
        if input.len() <= 48 - self.buf_len {
            self.buf[self.buf_len..self.buf_len + input.len()].copy_from_slice(input);
            self.buf_len += input.len();
            return;
        }
        let mut i = 0;
        if self.buf_len > 0 {
            i = 48 - self.buf_len;
            self.buf[self.buf_len..].copy_from_slice(&input[..i]);
            let block = self.buf;
            self.round(&block);
            self.buf_len = 0;
        }
        while i + 48 < input.len() {
            let mut block = [0u8; 48];
            block.copy_from_slice(&input[i..i + 48]);
            self.round(&block);
            i += 48;
        }
        let remaining = &input[i..];
        if remaining.len() < 16 && i >= 48 {
            let rem = 16 - remaining.len();
            self.buf[48 - rem..].copy_from_slice(&input[i - rem..i]);
        }
        self.buf[..remaining.len()].copy_from_slice(remaining);
        self.buf_len = remaining.len();
    }

    /// Zig's `final`: the hash of everything updated so far (the hasher itself is unchanged).
    pub fn finish(&self) -> u64 {
        let mut n = Wyhash { a: self.a, b: self.b, state: self.state, total_len: self.total_len, buf: [0; 48], buf_len: 0 };
        if self.total_len <= 16 {
            n.small_key(&self.buf[..self.buf_len]);
        } else {
            let mut scratch = [0u8; 16];
            n.final0();
            if self.buf_len < 16 {
                let rem = 16 - self.buf_len;
                scratch[..rem].copy_from_slice(&self.buf[48 - rem..]);
                scratch[rem..rem + self.buf_len].copy_from_slice(&self.buf[..self.buf_len]);
                n.final1(&scratch, rem);
            } else {
                n.final1(&self.buf[..self.buf_len], 0);
            }
        }
        n.final2()
    }

    fn small_key(&mut self, input: &[u8]) {
        let len = input.len();
        if len >= 4 {
            let end = len - 4;
            let quarter = (len >> 3) << 2;
            self.a = (read(4, input) << 32) | read(4, &input[quarter..]);
            self.b = (read(4, &input[end..]) << 32) | read(4, &input[end - quarter..]);
        } else if len > 0 {
            self.a = (u64::from(input[0]) << 16) | (u64::from(input[len >> 1]) << 8) | u64::from(input[len - 1]);
            self.b = 0;
        } else {
            self.a = 0;
            self.b = 0;
        }
    }

    fn round(&mut self, input: &[u8; 48]) {
        for i in 0..3 {
            let a = read(8, &input[8 * (2 * i)..]);
            let b = read(8, &input[8 * (2 * i + 1)..]);
            self.state[i] = mix(a ^ SECRET[i + 1], b ^ self.state[i]);
        }
    }

    fn final0(&mut self) {
        self.state[0] ^= self.state[1] ^ self.state[2];
    }

    fn final1(&mut self, input_lb: &[u8], start: usize) {
        let input = &input_lb[start..];
        let mut i = 0;
        while i + 16 < input.len() {
            self.state[0] = mix(read(8, &input[i..]) ^ SECRET[1], read(8, &input[i + 8..]) ^ self.state[0]);
            i += 16;
        }
        let n = input_lb.len();
        self.a = read(8, &input_lb[n - 16..]);
        self.b = read(8, &input_lb[n - 8..]);
    }

    fn final2(&mut self) -> u64 {
        self.a ^= SECRET[1];
        self.b ^= self.state[0];
        let (mut a, mut b) = (self.a, self.b);
        mum(&mut a, &mut b);
        mix(a ^ SECRET[0] ^ len_u64(self.total_len), b ^ SECRET[1])
    }

    /// Zig's one-shot `Wyhash.hash(seed, input)`.
    pub fn hash(seed: u64, input: &[u8]) -> u64 {
        let mut s = Wyhash::new(seed);
        if input.len() <= 16 {
            s.small_key(input);
        } else {
            let mut i = 0;
            if input.len() >= 48 {
                while i + 48 < input.len() {
                    let mut block = [0u8; 48];
                    block.copy_from_slice(&input[i..i + 48]);
                    s.round(&block);
                    i += 48;
                }
                s.final0();
            }
            s.final1(input, i);
        }
        s.total_len = input.len();
        s.final2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zig_files_test_vectors() {
        let v: [(u64, u64, &[u8]); 7] = [
            (0, 0x0409_638e_e2bd_e459, b""),
            (1, 0xa841_2d09_1b5f_e0a9, b"a"),
            (2, 0x32dd_92e4_b291_5153, b"abc"),
            (3, 0x8619_1240_89a3_a16b, b"message digest"),
            (4, 0x7a43_afb6_1d7f_5f40, b"abcdefghijklmnopqrstuvwxyz"),
            (5, 0xff42_329b_90e5_0d58, b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"),
            (6, 0xc39c_ab13_b115_aad3, b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"),
        ];
        for (seed, want, input) in v {
            assert_eq!(Wyhash::hash(seed, input), want);
        }
    }

    /// "iterative maintains last sixteen", and streaming in pieces of every size from 1 to 70.
    #[test]
    fn streaming_equals_one_shot() {
        let mut input = vec![b'Z'; 48];
        input.extend_from_slice(b"01234567890abcdefg");
        for cut in 0..17 {
            let p = &input[..input.len() - cut];
            let mut w = Wyhash::new(0);
            w.update(p);
            assert_eq!(w.finish(), Wyhash::hash(0, p));
        }
        let long: Vec<u8> = (0..300u32).map(|i| u8::try_from(i * 7 % 251).unwrap()).collect();
        for step in 1..70 {
            for total in [0, 1, 15, 16, 17, 47, 48, 49, 95, 96, 97, 200, 300] {
                let p = &long[..total];
                let mut w = Wyhash::new(0x10917);
                for c in p.chunks(step) {
                    w.update(c);
                }
                assert_eq!(w.finish(), Wyhash::hash(0x10917, p), "step {step} total {total}");
            }
        }
    }
}
