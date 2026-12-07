//! The part of Pixelift that talks to models.
//!
//! [`claude`] defines what Claude is asked and must answer; [`claude_code`] carries the request
//! through the Claude Code CLI with the user's `claude setup-token` token. [`providers`] sends a photo to a
//! hosted image model for edits that need invented pixels. Nothing here touches the user's files:
//! callers pass already downscaled, metadata-free image bytes, and get bytes back.
//!
//! Request building and response parsing are pure functions with tests. The network functions
//! around them could not be exercised against the live services when this was written.

pub mod claude;
pub mod claude_code;
pub mod providers;

use std::time::Duration;

use thiserror::Error;

/// Errors from the model services. Messages are written for the person using the app.
#[derive(Debug, Error)]
pub enum Error {
    #[error("Chưa có khoá API cho {0}. Mở Cài đặt để nhập khoá.")]
    NoKey(String),
    #[error("{0} từ chối khoá API (sai hoặc đã hết hạn). Kiểm tra lại trong Cài đặt.")]
    BadKey(String),
    #[error("{0} đang giới hạn tần suất hoặc hết hạn mức. Thử lại sau ít phút. {1}")]
    RateLimited(String, String),
    #[error("Không kết nối được tới {0}: {1}")]
    Network(String, String),
    #[error("{0} báo lỗi ({1}): {2}")]
    Api(String, u16, String),
    #[error("{0} đã từ chối yêu cầu này vì chính sách an toàn. {1}")]
    Refused(String, String),
    #[error("{0} trả về dữ liệu không đọc được: {1}")]
    BadResponse(String, String),
    #[error("{0} xử lý quá lâu và đã bị dừng. Thử lại hoặc chọn model nhanh hơn.")]
    Timeout(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// An image prepared for sending: encoded bytes, no metadata.
#[derive(Clone, Debug)]
pub struct ImageBytes {
    /// "image/jpeg" or "image/png".
    pub mime: &'static str,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl ImageBytes {
    pub(crate) fn base64(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&self.bytes)
    }
    pub(crate) fn data_uri(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.base64())
    }
}

pub(crate) fn http(timeout_secs: u64) -> std::result::Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(20))
        .user_agent(concat!("pixelift/", env!("CARGO_PKG_VERSION")))
        .build()
}

pub(crate) fn net_err(service: &str, e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout(service.into())
    } else {
        // The URL can carry a signed query string; never show it.
        Error::Network(service.into(), e.without_url().to_string())
    }
}

/// Map a non-success HTTP status to an error, pulling a message out of the usual JSON shapes.
pub(crate) fn status_err(service: &str, status: u16, body: &str) -> Error {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    let msg = v["error"]["message"]
        .as_str()
        .or_else(|| v["error"].as_str())
        .or_else(|| v["message"].as_str())
        .or_else(|| v["detail"][0]["msg"].as_str())
        .or_else(|| v["detail"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| body.chars().take(300).collect());
    let code = v["error"]["code"].as_str().unwrap_or("");
    if code == "moderation_blocked" || code == "content_policy_violation" {
        return Error::Refused(service.into(), msg);
    }
    match status {
        401 | 403 => Error::BadKey(service.into()),
        402 | 429 => Error::RateLimited(service.into(), msg),
        _ => Error::Api(service.into(), status, msg),
    }
}
