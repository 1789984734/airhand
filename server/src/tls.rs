//! 证书加载 / 自动生成。
//!
//! 首次启动时如果证书和私钥都不存在，生成一张自签名证书写到中转数据目录（Docker 镜像里是 `/data`），
//! 并在日志中打印其 SHA-256 指纹。只有一份文件时拒绝启动，不覆盖已有身份。
//! 把指纹填入客户端 `desktop/host/src/config.rs`（或构建时的 `AIRHAND_SERVER_FP` 环境变量，
//! 桌面版和 Android 都是；已经装好的客户端是 `config.toml` 里的 `server_fp`，Android 在应用的设置里改），
//! 以及网页控制台的 `AIRHAND_SERVER_FP` 环境变量，即可启用证书固定，防止中间人攻击。

use std::path::Path;

use airhand_paths::write_new;
use anyhow::{Context, Result, ensure};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use tracing::info;

pub struct LoadedCert {
    pub chain: Vec<CertificateDer<'static>>,
    pub key: PrivateKeyDer<'static>,
    pub fingerprint: String,
}

pub fn load_or_generate(cert_path: &Path, key_path: &Path, names: &[String]) -> Result<LoadedCert> {
    let cert_exists = crate::present(cert_path)?;
    ensure!(
        cert_exists == crate::present(key_path)?,
        "incomplete relay TLS pair: restore both {} and {}; refusing to replace either file",
        cert_path.display(),
        key_path.display()
    );
    if !cert_exists {
        info!(
            "no certificate found, generating a self-signed one: {}",
            cert_path.display()
        );
        let ck = rcgen::generate_simple_self_signed(names.to_vec())
            .context("can't generate the certificate")?;
        write_new(cert_path, ck.cert.pem().as_bytes())
            .with_context(|| format!("can't create the certificate: {}", cert_path.display()))?;
        write_new(key_path, ck.signing_key.serialize_pem().as_bytes())
            .with_context(|| format!("can't create the private key: {}", key_path.display()))?;
    }

    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_path)
        .with_context(|| format!("can't read the certificate: {}", cert_path.display()))?
        .collect::<Result<_, _>>()
        .context("can't parse the certificate")?;
    anyhow::ensure!(
        !chain.is_empty(),
        "the certificate file is empty: {}",
        cert_path.display()
    );
    let key = PrivateKeyDer::from_pem_file(key_path)
        .with_context(|| format!("can't read the private key: {}", key_path.display()))?;

    let fingerprint = fingerprint(&chain[0]);
    Ok(LoadedCert {
        chain,
        key,
        fingerprint,
    })
}

pub fn fingerprint(cert: &CertificateDer<'_>) -> String {
    let digest = Sha256::digest(cert.as_ref());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_existing_pair_and_never_replaces_a_lone_key() {
        let dir = tempfile::tempdir().unwrap();
        let cert = dir.path().join("tls/cert.pem");
        let key = dir.path().join("private/key.pem");
        let names = ["localhost".to_string()];
        let first = load_or_generate(&cert, &key, &names).unwrap();
        let again = load_or_generate(&cert, &key, &names).unwrap();
        assert_eq!(first.fingerprint, again.fingerprint);
        let original = std::fs::read(&key).unwrap();
        let missing = dir.path().join("missing.pem");
        assert!(load_or_generate(&missing, &key, &names).is_err());
        assert!(!missing.exists());
        assert_eq!(std::fs::read(&key).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(key.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
}
