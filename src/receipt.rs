//! Structural checks for stored inference receipts. Verification of the
//! signature over the original text remains the responsibility of the client.
use crate::usage_v2::{is_graphic_len, signature_text_is_valid};
use crate::SignatureKind;

/// The receipt endpoint accepts a pair of classical signatures or a selected signer.
/// This batch is separate from the v2 usage envelope.
pub const MAX_RECEIPTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidReceipt {
    Algorithm,
    Malformed,
}

/// Validate borrowed fields without copying or normalizing the signed bytes.
pub fn validate(
    kind: Option<SignatureKind>,
    id: &str,
    algorithm: &str,
    address: &str,
    signature: &str,
    text: &str,
) -> Result<(), InvalidReceipt> {
    if !is_graphic_len(id, 255) || !is_graphic_len(address, 255) {
        return Err(InvalidReceipt::Malformed);
    }

    let valid = match algorithm {
        "ecdsa" | "ed25519" => {
            is_graphic_len(signature, 1024) && signature_text_is_valid(kind, text)
        }
        "ml-dsa-65" | "ml-dsa-87" => {
            valid_pq_receipt(kind, id, algorithm, address, signature, text)
        }
        _ => return Err(InvalidReceipt::Algorithm),
    };

    valid.then_some(()).ok_or(InvalidReceipt::Malformed)
}

fn lower_hex(value: &str, bytes: usize) -> bool {
    value.len() == 2 * bytes
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Only these two profiles use the compact, signed v1 receipt. Preserve the
// original bytes for verification by the client.
fn valid_pq_receipt(
    kind: Option<SignatureKind>,
    id: &str,
    algorithm: &str,
    address: &str,
    signature: &str,
    text: &str,
) -> bool {
    let signature_bytes = match algorithm {
        "ml-dsa-65" => 3309,
        "ml-dsa-87" => 4627,
        _ => return false,
    };
    if text.len() > 1024 || !lower_hex(address, 64) || !lower_hex(signature, signature_bytes) {
        return false;
    }

    if !text.starts_with('[') || text.bytes().any(|b| b.is_ascii_whitespace()) {
        return false;
    }

    if kind == Some(SignatureKind::Gateway) {
        let Ok([domain, algo, signer, receipt_id, request, response]) =
            serde_json::from_str::<[&str; 6]>(text)
        else {
            return false;
        };

        return domain == "nearai-gateway-receipt-v1"
            && algo == algorithm
            && signer == address
            && receipt_id == id
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
            && lower_hex(request, 32)
            && lower_hex(response, 32);
    }
    if kind != Some(SignatureKind::ProviderTee) {
        return false;
    }

    // Serde decodes a struct from a JSON array in declaration order.
    #[derive(serde::Deserialize)]
    struct Receipt<'a> {
        domain: &'a str,
        algorithm: &'a str,
        signer: &'a str,
        bundle: &'a str,
        nonce: &'a str,
        path: &'a str,
        model: &'a str,
        stream: bool,
        status: &'a str,
        request: &'a str,
        response: &'a str,
    }

    let Ok(receipt) = serde_json::from_str::<Receipt<'_>>(text) else {
        return false;
    };
    let valid_path = match receipt.path {
        "/v1/chat/completions" => true,
        "/v1/embeddings" | "/v1/rerank" | "/v1/score" | "/v1/images/generations" => !receipt.stream,
        _ => false,
    };

    receipt.domain == "nearai-e2ee-receipt-v1"
        && receipt.algorithm == algorithm
        && receipt.signer == address
        && lower_hex(receipt.bundle, 64)
        && lower_hex(receipt.nonce, 16)
        && valid_path
        && !receipt.model.is_empty()
        && receipt.model.len() <= 256
        && receipt
            .model
            .chars()
            .all(|c| c.is_ascii_graphic() || c.is_alphanumeric())
        && receipt.status == "success"
        && lower_hex(receipt.request, 64)
        && lower_hex(receipt.response, 64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classical_limits_and_provenance() {
        let hash = "1".repeat(64);
        let text = format!("model:{hash}:{hash}");
        let check = |algo: &str, kind, sig: &str| validate(kind, "id", algo, "address", sig, &text);

        for algo in ["ecdsa", "ed25519"] {
            assert!(check(algo, None, &"a".repeat(1024)).is_ok());
            assert!(check(algo, Some(SignatureKind::ProviderTee), "s").is_ok());
            assert!(check(algo, None, &"a".repeat(1025)).is_err());
            assert!(check(algo, Some(SignatureKind::Gateway), "s").is_err());
        }
        assert_eq!(check("unknown", None, "s"), Err(InvalidReceipt::Algorithm));
    }

    #[test]
    fn profiles_bind_kind_identity_and_route() {
        let address = "a".repeat(128);
        let digest = "b".repeat(128);
        let hash = "c".repeat(64);
        let gateway = Some(SignatureKind::Gateway);
        let provider = Some(SignatureKind::ProviderTee);

        for (algo, bytes) in [("ml-dsa-65", 3309), ("ml-dsa-87", 4627)] {
            let signature = "ab".repeat(bytes);
            let check =
                |kind, sig: &str, text: &str| validate(kind, "id.1", algo, &address, sig, text);
            let gateway_text = serde_json::to_string(&(
                "nearai-gateway-receipt-v1",
                algo,
                &address,
                "id.1",
                &hash,
                &hash,
            ))
            .unwrap();

            assert!(check(gateway, &signature, &gateway_text).is_ok());
            assert!(check(provider, &signature, &gateway_text).is_err());
            assert!(check(gateway, &signature, &gateway_text.replace("id.1", "id.2")).is_err());

            for (path, stream, allowed) in [
                ("/v1/chat/completions", true, true),
                ("/v1/embeddings", false, true),
                ("/v1/score", true, false),
                ("/v1/completions", false, false),
            ] {
                let text = serde_json::to_string(&(
                    "nearai-e2ee-receipt-v1",
                    algo,
                    &address,
                    &digest,
                    "0".repeat(32),
                    path,
                    "model-α",
                    stream,
                    "success",
                    &digest,
                    &digest,
                ))
                .unwrap();

                assert_eq!(check(provider, &signature, &text).is_ok(), allowed);
                assert!(check(None, &signature, &text).is_err());
                assert!(check(provider, &signature[2..], &text).is_err());
                assert!(check(provider, &signature.to_uppercase(), &text).is_err());
                assert!(check(provider, &signature, &text.replace(&address, &digest)).is_err());
            }
        }
    }
}
