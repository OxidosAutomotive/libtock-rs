//! HMAC-based Extract-and-Expand Key Derivation Function (HKDF), as specified
//! in [IETF RFC 5869].
//! # Algorithm
//!
//! HKDF is specified in [IETF RFC 5869], section 2.
//!
//! ## Step 1: Extract (section 2.2)
//!
//! HKDF-Extract(salt, IKM) -> PRK
//!    Options:
//!       - Hash = a hash function; HashLen denotes the length of the hash function output in octets
//!
//!    Inputs:
//!       - salt = optional salt value (a non-secret random value); if not provided, it is set to a string of HashLen zeros.
//!       - IKM = input keying material
//!    Output:
//!       - PRK = a pseudorandom key (of HashLen octets)
//!
//!    The output PRK is calculated as follows:
//!    PRK = HMAC-Hash(salt, IKM)
//!
//! ## Step 2: Expand (section 2.3)
//!
//! HKDF-Expand(PRK, info, L) -> OKM
//!
//!    Options:
//!       - Hash = a hash function; HashLen denotes the length of the hash function output in octets
//!
//!    Inputs:
//!       - PRK = a pseudorandom key of at least HashLen octets (usually, the output from the extract step)
//!       - info = optional context and application specific information (can be a zero-length string)
//!       - L = length of output keying material in octets (<= 255*HashLen)
//!
//!    Output:
//!      - OKM = output keying material (of L octets)
//!
//!      The output OKM is calculated as follows:
//!
//!      N = ceil(L/HashLen)
//!      T = T(1) | T(2) | T(3) | ... | T(N)
//!      OKM = first L octets of T
//!
//!      where:
//!          - T(0) = empty string (zero length)
//!          - T(1) = HMAC-Hash(PRK, T(0) | info | 0x01)
//!          - T(2) = HMAC-Hash(PRK, T(1) | info | 0x02)
//!          - T(3) = HMAC-Hash(PRK, T(2) | info | 0x03)
//!           ...
//!
//!          (where the constant concatenated to the end of each T(n) is a
//!           single octet.)
//!
//!
//! [IETF RFC 5869]: https://www.rfc-editor.org/info/rfc5869/

use core::marker::PhantomData;
use core::sync::atomic::{compiler_fence, Ordering};

use libtock_platform::{ErrorCode, Syscalls};

use crate::{hash::Hash, hmac::Hmac, DigestAlgorithm};

/// Largest digest length among the supported algorithms (SHA-512).
const MAX_DIGEST_LEN: usize = 64;

/// Maximum length of the `info` input (upper-bounded).
pub const MAX_INFO_LEN: usize = 64;

pub struct Hkdf<S: Syscalls>(PhantomData<S>);

impl<S: Syscalls> Hkdf<S> {
    /// Check if the HMAC kernel driver, which HKDF is built upon, exists.
    pub fn exists() -> Result<(), ErrorCode> {
        Hmac::<S>::exists()
    }

    /// HKDF-Extract
    pub fn extract<A: DigestAlgorithm>(
        ikm: &[u8],
        salt: Option<&[u8]>,
    ) -> Result<A::Output, ErrorCode> {
        let zero_salt = A::ZEROED;
        let salt = match salt {
            Some(salt) if !salt.is_empty() => salt,
            _ => zero_salt.as_ref(),
        };
        hmac::<S, A>(salt, ikm)
    }

    /// HKDF-Expand
    pub fn expand<A: DigestAlgorithm>(
        prk: &[u8],
        info: Option<&[u8]>,
        okm: &mut [u8],
    ) -> Result<(), ErrorCode> {
        let info = info.unwrap_or(&[]);

        if A::DIGEST_LEN > MAX_DIGEST_LEN {
            return Err(ErrorCode::NoSupport);
        }
        if prk.len() < A::DIGEST_LEN {
            return Err(ErrorCode::Invalid);
        }
        if okm.len() > 255 * A::DIGEST_LEN || info.len() > MAX_INFO_LEN {
            return Err(ErrorCode::Size);
        }

        // Holds `T(i - 1) | info | i`. `T(i)` can be secret, so the scratch
        // buffers are wiped on every return path.
        let mut block = [0u8; MAX_DIGEST_LEN + MAX_INFO_LEN + 1];
        let mut t = A::ZEROED;

        let result = (|| {
            // T(0) is the empty string
            let mut t_len = 0;
            for (i, chunk) in okm.chunks_mut(A::DIGEST_LEN).enumerate() {
                // `i + 1 <= 255` because of the restriction set above
                let counter = (i + 1) as u8;
                let info_end = t_len + info.len();

                block[..t_len].copy_from_slice(&t.as_ref()[..t_len]);
                block[t_len..info_end].copy_from_slice(info);
                block[info_end] = counter;

                t = hmac::<S, A>(prk, &block[..=info_end])?;
                t_len = A::DIGEST_LEN;

                chunk.copy_from_slice(&t.as_ref()[..chunk.len()]);
            }
            Ok(())
        })();

        wipe(&mut block);
        wipe(t.as_mut());
        result
    }

    /// Computes HKDF and returns `LEN` bytes of output
    /// keying material.
    pub fn compute_sync<A: DigestAlgorithm, const LEN: usize>(
        ikm: &[u8],
        salt: Option<&[u8]>,
        info: Option<&[u8]>,
    ) -> Result<[u8; LEN], ErrorCode> {
        let mut prk = Self::extract::<A>(ikm, salt)?;
        let mut okm = [0u8; LEN];

        let result = Self::expand::<A>(prk.as_ref(), info, &mut okm);
        wipe(prk.as_mut());

        match result {
            Ok(()) => Ok(okm),
            Err(e) => {
                wipe(&mut okm);
                Err(e)
            }
        }
    }
}

/// Computes `HMAC-Hash(key, input)` with keys of any size
fn hmac<S: Syscalls, A: DigestAlgorithm>(key: &[u8], input: &[u8]) -> Result<A::Output, ErrorCode> {
    if key.len() > A::BLOCK_LEN {
        let mut hashed_key = Hash::<S>::compute_sync::<A>(key)?;
        let result = Hmac::<S>::compute_sync::<A>(input, hashed_key.as_ref());
        wipe(hashed_key.as_mut());
        result
    } else {
        Hmac::<S>::compute_sync::<A>(input, key)
    }
}

fn wipe(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}
