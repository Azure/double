//! Values that must be unpredictable, such as codes and tokens. The seeded `Randomness` makes
//! identifiers that a caller can see and continue, so a secret never comes from it.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};

/// 32 bytes from the operating system's random source, as unpadded URL-safe base64.
///
/// # Errors
///
/// Returns a message when the operating system's random source fails.
pub fn opaque() -> Result<String, String> {
    Ok(URL_SAFE_NO_PAD.encode(bytes::<32>()?))
}

/// `N` bytes from the operating system's random source, for a key its caller encodes.
///
/// # Errors
///
/// Returns a message when the operating system's random source fails.
#[expect(
    clippy::disallowed_methods,
    reason = "keys and secrets come from the operating system's random source, never a seeded one"
)]
pub fn bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}
