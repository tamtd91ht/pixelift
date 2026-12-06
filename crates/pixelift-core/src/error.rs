use thiserror::Error;

/// Errors the engine reports. Messages are written for the person using the app.
#[derive(Debug, Error)]
pub enum Error {
    #[error("Không đọc được tệp: {0}")]
    Io(#[from] std::io::Error),
    #[error("Không giải mã được ảnh: {0}")]
    Decode(String),
    #[error("Không ghi được ảnh: {0}")]
    Encode(String),
    #[error("Ảnh không hợp lệ: {0}")]
    InvalidImage(String),
    #[error("Công thức không hợp lệ: {0}")]
    Recipe(String),
    #[error("Yêu cầu không hợp lệ: {0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<image::ImageError> for Error {
    fn from(e: image::ImageError) -> Self {
        Error::Decode(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Recipe(e.to_string())
    }
}
