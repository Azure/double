//! RS256 signing and public JSON Web Keys.

use aws_lc_rs::{
    encoding::{AsDer, Pkcs8V1Der},
    rsa::{KeyPair, KeySize},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{digest, rand::SystemRandom, signature};
use serde_json::{Value, json};

pub(crate) struct SigningKey {
    pair: signature::RsaKeyPair,
    jwk: Value,
    kid: String,
}

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SigningKey")
            .field("kid", &self.kid)
            .finish_non_exhaustive()
    }
}

impl SigningKey {
    pub(crate) fn generate() -> Result<Self, String> {
        let private = KeyPair::generate(KeySize::Rsa2048)
            .map_err(|error| format!("RSA key generation failed: {error}"))?;
        let der = AsDer::<Pkcs8V1Der<'_>>::as_der(&private).map_err(|error| error.to_string())?;
        let pair =
            signature::RsaKeyPair::from_pkcs8(der.as_ref()).map_err(|error| error.to_string())?;
        let mut public = pair.public().as_ref();
        let mut sequence = Self::der_value(&mut public, 0x30)?;
        let modulus = Self::der_value(&mut sequence, 0x02)?;
        let exponent = Self::der_value(&mut sequence, 0x02)?;
        let n = URL_SAFE_NO_PAD.encode(modulus.strip_prefix(&[0]).unwrap_or(modulus));
        let e = URL_SAFE_NO_PAD.encode(exponent.strip_prefix(&[0]).unwrap_or(exponent));
        let kid = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, n.as_bytes()));
        Ok(Self {
            pair,
            jwk: json!({"kty":"RSA","use":"sig","kid":kid,"n":n,"e":e}),
            kid,
        })
    }

    // Reads RFC 8017's RSAPublicKey emitted by ring, not an imported certificate or private key.
    pub(crate) fn der_value<'a>(input: &mut &'a [u8], tag: u8) -> Result<&'a [u8], String> {
        let invalid = || "The generated RSA public key has invalid DER.".to_owned();
        let (&actual, rest) = input.split_first().ok_or_else(invalid)?;
        if actual != tag {
            return Err(invalid());
        }
        let (&first, rest) = rest.split_first().ok_or_else(invalid)?;
        let (length, rest) = if first < 0x80 {
            (usize::from(first), rest)
        } else {
            let count = usize::from(first & 0x7f);
            if count == 0 || count > 4 {
                return Err(invalid());
            }
            let bytes = rest.get(..count).ok_or_else(invalid)?;
            let length = bytes
                .iter()
                .fold(0_usize, |total, byte| (total << 8) | usize::from(*byte));
            (length, &rest[count..])
        };
        let value = rest.get(..length).ok_or_else(invalid)?;
        *input = &rest[length..];
        Ok(value)
    }

    pub(crate) fn jwk(&self) -> &Value {
        &self.jwk
    }

    pub(crate) fn sign(&self, claims: &Value) -> Result<String, String> {
        let header = json!({"alg":"RS256","typ":"JWT","kid":self.kid});
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut signature = vec![0; self.pair.public().modulus_len()];
        #[expect(
            clippy::disallowed_methods,
            reason = "Ring uses operating system randomness to blind the RSA signing operation."
        )]
        let random = SystemRandom::new();
        self.pair
            .sign(
                &signature::RSA_PKCS1_SHA256,
                &random,
                input.as_bytes(),
                &mut signature,
            )
            .map_err(|error| error.to_string())?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}
