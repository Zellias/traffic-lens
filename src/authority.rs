use std::{fs, path::Path};

use anyhow::{Context, Result};
use hudsucker::rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct StoredAuthority {
    cert: String,
    key: String,
}

pub fn load(dir: &Path) -> Result<(Issuer<'static, KeyPair>, Vec<u8>)> {
    fs::create_dir_all(dir)?;
    let path = dir.join("authority.json");
    let stored: StoredAuthority = match fs::read(&path) {
        Ok(contents) => serde_json::from_slice(&contents)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut params = CertificateParams::default();
            params
                .distinguished_name
                .push(DnType::CommonName, "Traffic Lens Debug CA");
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            let key = KeyPair::generate()?;
            let cert = params.self_signed(&key)?;
            let stored = StoredAuthority {
                cert: cert.pem(),
                key: key.serialize_pem(),
            };
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(file.as_file_mut(), &stored)?;
            match file.persist_noclobber(&path) {
                Ok(_) => stored,
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    serde_json::from_slice(&fs::read(&path)?)?
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(error) => return Err(error.into()),
    };

    let key = KeyPair::from_pem(&stored.key)?;
    let issuer = Issuer::from_ca_cert_pem(&stored.cert, key)?;
    let cert = stored
        .cert
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<String>();
    use base64::Engine;
    let der = base64::engine::general_purpose::STANDARD
        .decode(cert)
        .context("read CA certificate")?;
    fs::write(dir.join("traffic-lens-ca.cer"), &der)?;
    fs::write(dir.join("traffic-lens-ca.pem"), stored.cert)?;
    Ok((issuer, der))
}
