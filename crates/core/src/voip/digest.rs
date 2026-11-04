//! Autenticação digest do SIP (RFC 2617 / RFC 8760): MD5, SHA-256 e as variantes "-sess".

use md5::Md5;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// "MD5", "SHA-256", "MD5-sess"…
    pub algorithm: String,
    pub qop: Option<String>,
    pub stale: bool,
}

/// Lê `WWW-Authenticate` / `Proxy-Authenticate`.
pub fn parse(header: &str) -> Option<Challenge> {
    let h = header.trim();
    let rest = h.get(..7).filter(|p| p.eq_ignore_ascii_case("digest ")).map(|_| &h[7..])?;
    let mut fields: Vec<(String, String)> = Vec::new();
    let (mut key, mut val, mut in_key, mut quoted) = (String::new(), String::new(), true, false);
    for c in rest.chars().chain(std::iter::once(',')) {
        match c {
            '=' if in_key => in_key = false,
            '"' if !in_key => quoted = !quoted,
            ',' if !quoted => {
                if !key.trim().is_empty() {
                    fields.push((key.trim().to_lowercase(), val.trim().to_string()));
                }
                key.clear();
                val.clear();
                in_key = true;
            }
            _ if in_key => key.push(c),
            _ => val.push(c),
        }
    }
    let get = |k: &str| fields.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    Some(Challenge {
        realm: get("realm").unwrap_or_default(),
        nonce: get("nonce")?,
        opaque: get("opaque"),
        algorithm: get("algorithm").unwrap_or_else(|| "MD5".into()),
        qop: get("qop"),
        stale: get("stale").is_some_and(|s| s.eq_ignore_ascii_case("true")),
    })
}

fn hash(alg: &str, s: &str) -> String {
    let bytes: Vec<u8> = if alg.to_uppercase().starts_with("SHA-256") {
        Sha256::digest(s.as_bytes()).to_vec()
    } else {
        Md5::digest(s.as_bytes()).to_vec()
    };
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Valor do cabeçalho `Authorization` / `Proxy-Authorization`.
pub fn answer(
    ch: &Challenge,
    method: &str,
    uri: &str,
    user: &str,
    pass: &str,
    nc: u32,
    cnonce: &str,
) -> String {
    let alg = &ch.algorithm;
    let mut ha1 = hash(alg, &format!("{user}:{}:{pass}", ch.realm));
    if alg.to_lowercase().ends_with("-sess") {
        ha1 = hash(alg, &format!("{ha1}:{}:{cnonce}", ch.nonce));
    }
    let ha2 = hash(alg, &format!("{method}:{uri}"));
    let qop_auth =
        ch.qop.as_deref().is_some_and(|q| q.split(',').any(|x| x.trim().eq_ignore_ascii_case("auth")));
    let nc = format!("{nc:08x}");
    let response = if qop_auth {
        hash(alg, &format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", ch.nonce))
    } else {
        hash(alg, &format!("{ha1}:{}:{ha2}", ch.nonce))
    };
    let mut s = format!(
        "Digest username=\"{user}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", response=\"{response}\", algorithm={alg}",
        ch.realm, ch.nonce
    );
    if let Some(o) = &ch.opaque {
        s.push_str(&format!(", opaque=\"{o}\""));
    }
    if qop_auth {
        s.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\""));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc2617_vector() {
        let ch = parse(r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#).unwrap();
        assert_eq!(ch.realm, "testrealm@host.com");
        assert_eq!(ch.qop.as_deref(), Some("auth,auth-int"));
        let a = answer(&ch, "GET", "/dir/index.html", "Mufasa", "Circle Of Life", 1, "0a4f113b");
        assert!(a.contains("response=\"6629fae49393a05397450978507c4ef1\""), "{a}");
        assert!(a.contains("nc=00000001"));
    }

    #[test]
    fn without_qop_and_sha256() {
        let ch = parse("Digest realm=\"asterisk\",nonce=\"abc\",algorithm=SHA-256,stale=TRUE").unwrap();
        assert!(ch.stale);
        let a = answer(&ch, "REGISTER", "sip:pabx", "100", "x", 1, "c");
        assert!(a.contains("algorithm=SHA-256") && !a.contains("qop"));
        // resposta tem 64 dígitos hex
        let r = a.split("response=\"").nth(1).unwrap().split('"').next().unwrap();
        assert_eq!(r.len(), 64);
        assert!(parse("Basic realm=x").is_none());
    }
}
