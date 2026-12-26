//! The keys of the mailboxes. Each person has one, 32 random bytes, and the
//! database keeps it only wrapped, for that person: by AWS KMS, or by a key
//! in a file. Without the wrapped key every copy of a mailbox is noise.

use async_trait::async_trait;
use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use aws_sdk_kms::error::{DisplayErrorContext, SdkError};
use aws_sdk_kms::primitives::Blob;
use aws_sdk_kms::types::DataKeySpec;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use envelope_cloud::{Error, Result};
use uuid::Uuid;

use crate::secret;
use crate::store::Aws;

/// Makes and unwraps mailbox keys.
#[async_trait]
pub trait Keys: Send + Sync {
    /// A new key, wrapped for this person.
    async fn make(&self, user: Uuid) -> Result<String>;

    /// The key in what [`Keys::make`] gave for this person.
    async fn open(&self, user: Uuid, wrapped: &str) -> Result<[u8; 32]>;
}

/// `kms:<key arn>` or `file:<path>`.
pub async fn from_config(keys: &str, aws: &Aws) -> Result<Box<dyn Keys>> {
    if let Some(arn) = keys.strip_prefix("kms:") {
        return Ok(Box::new(Kms::new(arn, aws).await));
    }
    if let Some(path) = keys.strip_prefix("file:") {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Internal(format!("the key file {path}: {e}")))?;
        return Ok(Box::new(File::new(&text)?));
    }
    Err(Error::internal(
        "keys: kms:<key arn> or file:<path> is expected",
    ))
}

fn broken(what: &str) -> Error {
    Error::Internal(format!("a mailbox key: {what}"))
}

/// The bytes after `prefix`, which says what wrapped them.
fn unpack(prefix: &str, wrapped: &str) -> Result<Vec<u8>> {
    let text = wrapped.strip_prefix(prefix).ok_or_else(|| {
        broken("it was wrapped by something else than this server is set up with")
    })?;
    STANDARD.decode(text).map_err(|e| broken(&e.to_string()))
}

const KMS: &str = "kms:";

/// Keys made and unwrapped by AWS KMS, bound to the person's id: KMS refuses
/// to unwrap one for somebody else, and its log says whose it was.
struct Kms {
    client: aws_sdk_kms::Client,
    key: String,
}

impl Kms {
    async fn new(arn: &str, aws: &Aws) -> Kms {
        let mut config = aws_sdk_kms::config::Builder::from(aws.config().await);
        // arn:aws:kms:<region>:<account>:key/<id>
        if let Some(region) = arn.split(':').nth(3).filter(|r| !r.is_empty()) {
            config = config.region(aws_sdk_kms::config::Region::new(region.to_owned()));
        }
        Kms {
            client: aws_sdk_kms::Client::from_conf(config.build()),
            key: arn.to_owned(),
        }
    }
}

/// What KMS refuses is a broken setup; what does not arrive may do so later.
fn kms_failed<E, R>(e: SdkError<E, R>) -> Error
where
    E: std::error::Error + Send + Sync + 'static,
    R: std::fmt::Debug + Send + Sync + 'static,
{
    let refused = matches!(e, SdkError::ServiceError(_));
    let why = format!("KMS: {}", DisplayErrorContext(e));
    if refused && !why.contains("Throttling") {
        Error::Internal(why)
    } else {
        Error::Unavailable(why)
    }
}

#[async_trait]
impl Keys for Kms {
    async fn make(&self, user: Uuid) -> Result<String> {
        let made = self
            .client
            .generate_data_key()
            .key_id(&self.key)
            .key_spec(DataKeySpec::Aes256)
            .encryption_context("user", user.to_string())
            .send()
            .await
            .map_err(kms_failed)?;
        let wrapped = made
            .ciphertext_blob()
            .ok_or_else(|| broken("KMS made none"))?;
        Ok(format!("{KMS}{}", STANDARD.encode(wrapped)))
    }

    async fn open(&self, user: Uuid, wrapped: &str) -> Result<[u8; 32]> {
        let opened = self
            .client
            .decrypt()
            .key_id(&self.key)
            .ciphertext_blob(Blob::new(unpack(KMS, wrapped)?))
            .encryption_context("user", user.to_string())
            .send()
            .await
            .map_err(kms_failed)?;
        opened
            .plaintext()
            .and_then(|key| key.as_ref().try_into().ok())
            .ok_or_else(|| broken("KMS gave something else than 32 bytes"))
    }
}

const FILE: &str = "file:";

/// Keys wrapped with AES-256-GCM by the key in a file (a server of one's
/// own); the person's id is authenticated with them.
struct File {
    key: RandomizedNonceKey,
}

impl File {
    fn new(text: &str) -> Result<File> {
        let bytes = STANDARD
            .decode(text.trim())
            .ok()
            .filter(|bytes| bytes.len() == 32)
            .ok_or_else(|| Error::internal("the key file must hold 32 bytes in base64"))?;
        let key = RandomizedNonceKey::new(&AES_256_GCM, &bytes).map_err(Error::internal)?;
        Ok(File { key })
    }

    fn wrap(&self, user: Uuid, key: [u8; 32]) -> Result<String> {
        let mut sealed = key.to_vec();
        let nonce = self
            .key
            .seal_in_place_append_tag(Aad::from(user.as_bytes()), &mut sealed)
            .map_err(Error::internal)?;
        let mut wrapped = nonce.as_ref().to_vec();
        wrapped.append(&mut sealed);
        Ok(format!("{FILE}{}", STANDARD.encode(wrapped)))
    }
}

#[async_trait]
impl Keys for File {
    async fn make(&self, user: Uuid) -> Result<String> {
        self.wrap(user, secret::random())
    }

    async fn open(&self, user: Uuid, wrapped: &str) -> Result<[u8; 32]> {
        let mut bytes = unpack(FILE, wrapped)?;
        let (nonce, sealed) = bytes
            .split_at_mut_checked(12)
            .ok_or_else(|| broken("it is cut short"))?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(Error::internal)?;
        let key = self
            .key
            .open_in_place(nonce, Aad::from(user.as_bytes()), sealed)
            .map_err(|_| broken("it is not this person's, or not of this server's key"))?;
        (&*key)
            .try_into()
            .map_err(|_| broken("it is not 32 bytes long"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use wiremock::matchers::{header, method};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    #[tokio::test]
    async fn a_wrapped_key_opens_for_its_person_and_this_server_only() {
        let file = File::new(&STANDARD.encode([7; 32])).unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let wrapped = file.make(a).await.unwrap();
        let key = file.open(a, &wrapped).await.unwrap();
        assert_eq!(file.open(a, &wrapped).await.unwrap(), key);
        assert!(!wrapped.contains(&STANDARD.encode(key)));
        // Each is a new one.
        let other = file.make(a).await.unwrap();
        assert_ne!(file.open(a, &other).await.unwrap(), key);

        assert!(file.open(b, &wrapped).await.is_err());
        let another = File::new(&STANDARD.encode([8; 32])).unwrap();
        assert!(another.open(a, &wrapped).await.is_err());
        for broken in ["", "file:", "file:AAAA", "kms:AAAA", "file:not base64"] {
            assert!(file.open(a, broken).await.is_err(), "{broken}");
        }
        let mut changed = STANDARD.decode(&wrapped[5..]).unwrap();
        changed[20] ^= 1;
        let changed = format!("file:{}", STANDARD.encode(changed));
        assert!(file.open(a, &changed).await.is_err());
    }

    #[test]
    fn a_key_file_must_hold_a_key() {
        for text in ["", "secret", &STANDARD.encode([1; 16])] {
            assert!(File::new(text).is_err());
        }
        assert!(File::new(&format!("{}\n", STANDARD.encode([1; 32]))).is_ok());
    }

    /// A stand-in for KMS that wraps by writing down for whom.
    async fn kms_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(header("x-amz-target", "TrentService.GenerateDataKey"))
            .respond_with(|request: &Request| {
                let asked: Value = serde_json::from_slice(&request.body).unwrap();
                assert_eq!(asked["KeySpec"], "AES_256");
                let user = asked["EncryptionContext"]["user"].as_str().unwrap();
                ResponseTemplate::new(200).set_body_json(json!({
                    "CiphertextBlob": STANDARD.encode(user),
                    "Plaintext": STANDARD.encode([9; 32]),
                    "KeyId": asked["KeyId"],
                }))
            })
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(header("x-amz-target", "TrentService.Decrypt"))
            .respond_with(|request: &Request| {
                let asked: Value = serde_json::from_slice(&request.body).unwrap();
                let user = asked["EncryptionContext"]["user"].as_str().unwrap();
                if asked["CiphertextBlob"] != STANDARD.encode(user) {
                    return ResponseTemplate::new(400)
                        .set_body_json(json!({ "__type": "InvalidCiphertextException" }));
                }
                ResponseTemplate::new(200).set_body_json(json!({
                    "Plaintext": STANDARD.encode([9; 32]),
                    "KeyId": asked["KeyId"],
                }))
            })
            .mount(&server)
            .await;
        server
    }

    fn kms(endpoint: &str) -> Kms {
        use aws_sdk_kms::config::{BehaviorVersion, Credentials, Region};
        let config = aws_sdk_kms::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new("eu-central-1"))
            .credentials_provider(Credentials::new("test", "test", None, None, "tests"))
            .endpoint_url(endpoint)
            .retry_config(aws_sdk_kms::config::retry::RetryConfig::disabled())
            .build();
        Kms {
            client: aws_sdk_kms::Client::from_conf(config),
            key: "arn:aws:kms:eu-central-1:111122223333:key/test".into(),
        }
    }

    #[tokio::test]
    async fn kms_is_told_whose_key_it_is() {
        let server = kms_server().await;
        let kms = kms(&server.uri());
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let wrapped = kms.make(a).await.unwrap();
        assert_eq!(kms.open(a, &wrapped).await.unwrap(), [9; 32]);
        // Refused by KMS: broken, not a moment's trouble.
        let refused = kms.open(b, &wrapped).await.unwrap_err();
        assert!(matches!(refused, Error::Internal(_)), "{refused:?}");
        assert!(kms.open(a, "file:AAAA").await.is_err());

        drop(server);
        let gone = self::kms("http://127.0.0.1:1").open(a, &wrapped).await;
        assert!(matches!(gone, Err(Error::Unavailable(_))), "{gone:?}");
    }
}
