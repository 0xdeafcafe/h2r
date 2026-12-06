//! OpenAI Images API. Only the HTTPS transport sees the bearer header.
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::{GenError, GenRequest, Generated, ImageSource};
use crate::voice::key::Secret;

fn security() -> Command {
    let mut c = Command::new("/usr/bin/security");
    c.args(["find-generic-password", "-s", "openai"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    c
}

pub(super) fn key_present() -> bool {
    cfg!(target_os = "macos")
        && security()
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

fn key() -> Result<Secret, GenError> {
    let missing =
        || GenError::Unauthenticated("OpenAI key unavailable in Keychain (service openai)".into());
    let output = security().arg("-w").output().map_err(|_| missing())?;
    let value = std::str::from_utf8(&output.stdout)
        .map_err(|_| missing())?
        .trim();
    if !output.status.success() || value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(missing());
    }
    Ok(Secret::new(value))
}

struct Request {
    url: &'static str,
    content_type: String,
    body: Vec<u8>,
}

trait Transport: Send + Sync {
    fn post(&self, request: Request, key: &Secret) -> Result<Vec<u8>, GenError>;
}

struct Https;
impl Transport for Https {
    fn post(&self, request: Request, key: &Secret) -> Result<Vec<u8>, GenError> {
        let client = ureq::AgentBuilder::new().redirects(0).build();
        let response = client
            .post(request.url)
            .timeout(Duration::from_secs(600))
            .set("Content-Type", &request.content_type)
            .set("Authorization", &format!("Bearer {}", key.expose()))
            .send_bytes(&request.body);
        // Ignore remote error text and transport diagnostics. Neither is trusted to omit credentials.
        let response = match response {
            Ok(r) if r.status() == 200 => r,
            Ok(r) => return Err(status_error(r.status())),
            Err(ureq::Error::Status(status, _)) => return Err(status_error(status)),
            Err(ureq::Error::Transport(_)) => {
                return Err(GenError::Failed("OpenAI Images connection failed".into()));
            }
        };
        let mut bytes = Vec::new();
        const LIMIT: u64 = 96 * 1024 * 1024;
        response
            .into_reader()
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| GenError::Failed("OpenAI Images response interrupted".into()))?;
        if bytes.len() as u64 > LIMIT {
            return Err(GenError::Failed("OpenAI Images response too large".into()));
        }
        Ok(bytes)
    }
}

fn status_error(code: u16) -> GenError {
    let message = format!("OpenAI Images returned HTTP {code}");
    match code {
        401 | 403 => GenError::Unauthenticated(message),
        429 => GenError::Quota(message),
        _ => GenError::Failed(message),
    }
}

pub struct OpenAi {
    model: String,
    quality: String,
    transport: Box<dyn Transport>,
}

impl Default for OpenAi {
    fn default() -> Self {
        Self {
            model: std::env::var("H2_IMAGEGEN_MODEL").unwrap_or_else(|_| "gpt-image-1".into()),
            quality: std::env::var("H2_IMAGEGEN_QUALITY").unwrap_or_else(|_| "auto".into()),
            transport: Box::new(Https),
        }
    }
}

impl OpenAi {
    /// A source for exactly this model and quality (a priced one: the
    /// caller quotes before it sends).
    pub fn with(model: &str, quality: &str) -> Self {
        Self { model: model.to_owned(), quality: quality.to_owned(), transport: Box::new(Https) }
    }
}

/// The model an OpenAI run uses unless `H2_IMAGEGEN_MODEL` says another.
pub fn default_model() -> String {
    std::env::var("H2_IMAGEGEN_MODEL").unwrap_or_else(|_| "gpt-image-1".into())
}

fn image_size(size: Option<(u32, u32)>) -> &'static str {
    match size {
        Some((w, h)) if w > h => "1536x1024",
        Some((w, h)) if h > w => "1024x1536",
        Some(_) => "1024x1024",
        None => "auto",
    }
}

struct Multipart {
    boundary: String,
    bytes: Vec<u8>,
}

impl Multipart {
    fn add(&mut self, headers: &str, bytes: &[u8]) {
        self.bytes.extend_from_slice(
            format!(
                "--{}\r\nContent-Disposition: form-data; {headers}\r\n\r\n",
                self.boundary
            )
            .as_bytes(),
        );
        self.bytes.extend_from_slice(bytes);
        self.bytes.extend_from_slice(b"\r\n");
    }

    fn png(&mut self, field: &str, path: &Path) -> Result<(), GenError> {
        let bytes = fs::read(path)
            .map_err(|e| GenError::Failed(format!("Cannot read {}: {e}", path.display())))?;
        self.add(
            &format!("name=\"{field}\"; filename=\"image.png\"\r\nContent-Type: image/png"),
            &bytes,
        );
        Ok(())
    }
}

impl OpenAi {
    fn request(&self, req: &GenRequest) -> Result<Request, GenError> {
        let size = image_size(req.size);
        if req.edit.is_none() && req.references.is_empty() {
            let json =
                json!({"model":self.model,"quality":self.quality,"size":size,"prompt":req.prompt});
            return Ok(Request {
                url: "https://api.openai.com/v1/images/generations",
                content_type: "application/json".into(),
                body: json.to_string().into_bytes(),
            });
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut form = Multipart {
            boundary: format!("h2studio-{nonce:x}"),
            bytes: Vec::new(),
        };
        for (field, value) in [
            ("model", self.model.as_str()),
            ("quality", self.quality.as_str()),
            ("prompt", req.prompt.as_str()),
            ("size", size),
        ] {
            form.add(&format!("name=\"{field}\""), value.as_bytes());
        }
        if let Some(edit) = &req.edit {
            form.png("image[]", &edit.image)?;
            form.png("mask", &edit.mask)?;
        }
        for reference in &req.references {
            form.png("image[]", reference)?;
        }
        form.bytes
            .extend_from_slice(format!("--{}--\r\n", form.boundary).as_bytes());
        Ok(Request {
            url: "https://api.openai.com/v1/images/edits",
            content_type: format!("multipart/form-data; boundary={}", form.boundary),
            body: form.bytes,
        })
    }

    fn generate_with(&self, req: &GenRequest, key: &Secret) -> Result<Generated, GenError> {
        let bytes = self.transport.post(self.request(req)?, key)?;
        let data: Value = serde_json::from_slice(&bytes)
            .map_err(|_| GenError::Failed("Invalid OpenAI Images response".into()))?;
        let image = &data["data"][0];
        let bytes = STANDARD
            .decode(
                image["b64_json"]
                    .as_str()
                    .ok_or_else(|| GenError::NoImage("OpenAI returned no image".into()))?,
            )
            .map_err(|_| GenError::NoImage("Invalid encoded image".into()))?;
        let png = req.work_dir.join("openai.png");
        fs::write(&png, bytes).map_err(|e| GenError::Failed(format!("{}: {e}", png.display())))?;
        Ok(Generated {
            png,
            generator: format!("openai {}", self.model),
            revised_prompt: image["revised_prompt"].as_str().map(|s| key.scrub(s)),
        })
    }
}

impl ImageSource for OpenAi {
    fn name(&self) -> &'static str {
        "openai"
    }
    fn generate(&self, req: &GenRequest) -> Result<Generated, GenError> {
        self.generate_with(req, &key()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imagegen::EditFiles;
    use std::path::PathBuf;

    struct Inspect(fn(Request, &Secret) -> Vec<u8>);
    impl Transport for Inspect {
        fn post(&self, request: Request, key: &Secret) -> Result<Vec<u8>, GenError> {
            Ok((self.0)(request, key))
        }
    }

    fn request(name: &str) -> GenRequest {
        GenRequest {
            edit: None,
            prompt: "repair the stone".into(),
            references: Vec::new(),
            size: Some((256, 128)),
            work_dir: std::env::temp_dir()
                .join(format!("studio-openai-{name}-{}", std::process::id())),
        }
    }

    fn source(inspect: fn(Request, &Secret) -> Vec<u8>) -> OpenAi {
        OpenAi {
            model: "gpt-image-1".into(),
            quality: "high".into(),
            transport: Box::new(Inspect(inspect)),
        }
    }

    #[test]
    fn generation_sends_model_quality_and_supported_size() {
        let req = request("generate");
        fs::create_dir_all(&req.work_dir).unwrap();
        let api = source(|request, _| {
            assert!(request.url.ends_with("/generations"));
            assert_eq!(request.content_type, "application/json");
            assert_eq!(
                serde_json::from_slice::<Value>(&request.body).unwrap(),
                json!({"model":"gpt-image-1","quality":"high","size":"1536x1024","prompt":"repair the stone"})
            );
            br#"{"data":[{"b64_json":"UE5H"}]}"#.to_vec()
        });
        let result = api.generate_with(&req, &Secret::new("test-key")).unwrap();
        assert_eq!(fs::read(result.png).unwrap(), b"PNG");
        fs::remove_dir_all(req.work_dir).unwrap();
    }

    #[test]
    fn edit_sends_base_then_references_and_alpha_mask() {
        let mut req = request("edit");
        fs::create_dir_all(&req.work_dir).unwrap();
        let file = |name: &str| -> PathBuf {
            let path = req.work_dir.join(name);
            fs::write(&path, name.as_bytes()).unwrap();
            path
        };
        req.edit = Some(EditFiles {
            image: file("base-data"),
            mask: file("mask-data"),
        });
        req.references = vec![file("reference-data")];
        let api = source(|request, _| {
            assert!(request.url.ends_with("/edits"));
            assert!(
                request
                    .content_type
                    .starts_with("multipart/form-data; boundary=")
            );
            let body = String::from_utf8(request.body).unwrap();
            assert!(body.contains(
                "name=\"mask\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\nmask-data"
            ));
            assert_eq!(body.matches("name=\"image[]\"").count(), 2);
            assert!(body.find("base-data").unwrap() < body.find("reference-data").unwrap());
            assert!(body.contains("name=\"size\"\r\n\r\n1536x1024"));
            assert!(body.contains("name=\"model\"\r\n\r\ngpt-image-1"));
            br#"{"data":[{"b64_json":"UE5H"}]}"#.to_vec()
        });
        api.generate_with(&req, &Secret::new("test-key")).unwrap();
        fs::remove_dir_all(req.work_dir).unwrap();
    }

    #[test]
    fn credentials_and_echoed_responses_stay_out_of_errors() {
        let key = Secret::new("mock-secret-token");
        let api = source(|_, key| key.expose().as_bytes().to_vec());
        let error = api.generate_with(&request("error"), &key).unwrap_err();
        assert!(!format!("{error:?} {error} {key:?} {key}").contains(key.expose()));
    }
}
