#![allow(clippy::unwrap_used)]

use std::io::Cursor;

use base64::{Engine as _, prelude::BASE64_STANDARD};
use bookmark_update::{Error, Release, Updater};
use minisign::KeyPair;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

const INSTALLER: &[u8] = b"MZ pretend installer";

struct Setup {
    server: MockServer,
    updater: Updater,
    keys: KeyPair,
}

async fn setup(current: &str) -> Setup {
    let server = MockServer::start().await;
    let keys = KeyPair::generate_unencrypted_keypair().unwrap();
    let key = BASE64_STANDARD.encode(keys.pk.to_box().unwrap().to_string());
    let updater = Updater::new(format!("{}/latest.json", server.uri()), &key, current).unwrap();
    Mock::given(path("/setup.exe"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(INSTALLER))
        .mount(&server)
        .await;
    Setup { server, updater, keys }
}

impl Setup {
    fn release(&self, version: &str, signed: &[u8], file: &str) -> Release {
        let comment = format!("timestamp:1\tfile:{file}");
        let signature =
            minisign::sign(None, &self.keys.sk, Cursor::new(signed), Some(&comment), None).unwrap();
        Release {
            version: version.parse().unwrap(),
            notes: "Better pages".into(),
            url: format!("{}/setup.exe", self.server.uri()),
            signature: BASE64_STANDARD.encode(signature.to_string()),
        }
    }

    async fn publish(&self, release: &Release) {
        Mock::given(path("/latest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(release))
            .mount(&self.server)
            .await;
    }
}

#[tokio::test]
async fn a_newer_release_is_downloaded_and_verified() {
    let setup = setup("0.9.0").await;
    setup.publish(&setup.release("0.10.0", INSTALLER, "BookMark_0.10.0_x64-setup.exe")).await;
    let release = setup.updater.check().await.unwrap().unwrap();
    assert_eq!(release.notes, "Better pages");
    let mut steps = Vec::new();
    let installer = setup.updater.download(&release, |p| steps.push(p)).await.unwrap();
    assert_eq!(std::fs::read(installer.path()).unwrap(), INSTALLER);
    assert_eq!(steps.last(), Some(&1.0));
    std::fs::remove_dir_all(installer.path().parent().unwrap()).unwrap();
}

#[tokio::test]
async fn the_same_or_an_older_release_is_not_offered() {
    let setup = setup("0.10.0").await;
    setup.publish(&setup.release("0.10.0", INSTALLER, "BookMark_0.10.0_x64-setup.exe")).await;
    assert_eq!(setup.updater.check().await.unwrap(), None);
}

#[tokio::test]
async fn a_modified_installer_is_refused() {
    let setup = setup("0.1.0").await;
    let release = setup.release("0.2.0", b"something else", "BookMark_0.2.0_x64-setup.exe");
    let result = setup.updater.download(&release, |_| ()).await;
    assert!(matches!(result, Err(Error::Signature)));
}

#[tokio::test]
async fn an_installer_signed_with_another_key_is_refused() {
    let setup = setup("0.1.0").await;
    let other = self::setup("0.1.0").await;
    let mut release = other.release("0.2.0", INSTALLER, "BookMark_0.2.0_x64-setup.exe");
    release.url = format!("{}/setup.exe", setup.server.uri());
    let result = setup.updater.download(&release, |_| ()).await;
    assert!(matches!(result, Err(Error::Signature)));
}

#[tokio::test]
async fn an_old_installer_cannot_pass_for_a_new_version() {
    let setup = setup("0.2.0").await;
    let release = setup.release("0.3.0", INSTALLER, "BookMark_0.1.0_x64-setup.exe");
    let result = setup.updater.download(&release, |_| ()).await;
    assert!(matches!(result, Err(Error::Signature)));
}

#[tokio::test]
async fn a_missing_or_broken_manifest_is_an_error() {
    let setup = setup("0.1.0").await;
    assert!(matches!(setup.updater.check().await, Err(Error::Network(_))));
    Mock::given(path("/latest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&setup.server)
        .await;
    assert!(matches!(setup.updater.check().await, Err(Error::Manifest(_))));
}
