#![no_std]
#![no_main]

use core::fmt::Write;
use libtock::console::Console;
use libtock::crypto::{Hkdf, Sha256};
use libtock::runtime::{set_main, stack_size};

stack_size! {0x800}
set_main! {main}

// RFC 5869, Appendix A.1 (Test Case 1)
const IKM: [u8; 22] = [0x0b; 22];
const SALT: [u8; 13] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
];
const INFO: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
const EXPECTED_OKM: [u8; 42] = [
    0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36, 0x2f, 0x2a,
    0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56, 0xec, 0xc4, 0xc5, 0xbf,
    0x34, 0x00, 0x72, 0x08, 0xd5, 0xb8, 0x87, 0x18, 0x58, 0x65,
];

fn main() {
    let mut console_writer = Console::writer();

    if let Err(e) = Hkdf::exists() {
        let _ = writeln!(console_writer, "HMAC DRIVER ERROR: {e:?}");
        return;
    }

    let _ = writeln!(console_writer, "---------------Hkdf Test---------------");
    match Hkdf::compute_sync::<Sha256, 42>(&IKM, Some(&SALT), Some(&INFO)) {
        Ok(okm) => {
            let mut passed = true;
            for (idx, (&got, &expected)) in okm.iter().zip(EXPECTED_OKM.iter()).enumerate() {
                let _ = writeln!(
                    console_writer,
                    "Index {idx}: got 0x{got:02x}, expected: 0x{expected:02x}"
                );
                passed &= got == expected;
            }
            if passed {
                let _ = writeln!(console_writer, "Verification successful!");
            } else {
                let _ = writeln!(console_writer, "Verification failed!");
            }
        }
        Err(e) => {
            let _ = writeln!(console_writer, "Error while computing HKDF {e:?}");
        }
    }
}
