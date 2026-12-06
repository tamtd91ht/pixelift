//! API keys live in the operating system's credential store (Windows Credential Manager).
//! They are read only on this side, only when a request is about to be sent, and are never
//! logged or passed to the webview.

const SERVICE: &str = "Pixelift";

fn entry(id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, id).map_err(|e| format!("Không mở được kho khoá của hệ điều hành: {e}"))
}

pub fn get(id: &str) -> Option<String> {
    entry(id).ok()?.get_password().ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

pub fn is_set(id: &str) -> bool {
    get(id).is_some()
}

/// Store a key; an empty key removes it.
pub fn set(id: &str, key: &str) -> Result<(), String> {
    let e = entry(id)?;
    if key.is_empty() {
        return match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(format!("Không xoá được khoá: {err}")),
        };
    }
    if key.len() > 400 || key.chars().any(char::is_whitespace) {
        return Err("Khoá API không hợp lệ (có khoảng trắng hoặc quá dài).".into());
    }
    e.set_password(key).map_err(|err| format!("Không lưu được khoá: {err}"))
}
