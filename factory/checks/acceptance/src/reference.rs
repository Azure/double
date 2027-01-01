//! The grammar of an image reference's name, as the distribution project's reference grammar
//! defines it. The acceptance check reads its tools image with it, and `dotnet.rs` in xtask,
//! which the build-the-fake check includes too, reads the SDK image with it.

/// The registry host and port, and the tag, of `name` when it is an image name: an optional
/// registry host and port, path components of lowercase letters and digits joined by `.`, `_`,
/// `__`, or dashes, and an optional tag.
pub(crate) fn name(name: &str) -> Option<(Option<&str>, Option<&str>)> {
    let (path, tag) = match name.rsplit_once(':') {
        Some((path, tag)) if !tag.contains('/') => (path, Some(tag)),
        _ => (name, None),
    };
    let tagged = tag.is_none_or(|tag| {
        tag.len() <= 128
            && tag.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_alphanumeric() || b == b'_' || (i > 0 && matches!(b, b'.' | b'-'))
            })
            && !tag.is_empty()
    });
    let mut components: Vec<&str> = path.split('/').collect();
    let first = components[0];
    let registry = (components.len() > 1
        && (first.contains('.') || first.contains(':') || first == "localhost"))
        .then_some(first);
    if registry.is_some() {
        if !host(first) {
            return None;
        }
        components.remove(0);
    }
    (tagged && components.iter().all(|c| component(c))).then_some((registry, tag))
}

/// Whether `text` is a registry host name, with an optional port.
fn host(text: &str) -> bool {
    let (name, port) = match text.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (text, None),
    };
    let port = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    port && name.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Whether `text` is one path component of an image name: lowercase letters and digits, with
/// `.`, `_`, `__`, or one or more dashes only between them.
fn component(text: &str) -> bool {
    let alphanumeric = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let bytes = text.as_bytes();
    let mut index = 0;
    loop {
        let start = index;
        while bytes.get(index).is_some_and(alphanumeric) {
            index += 1;
        }
        if index == start {
            return false;
        }
        if index == bytes.len() {
            return true;
        }
        let separator = index;
        while bytes.get(index).is_some_and(|b| !alphanumeric(b)) {
            index += 1;
        }
        let separator = &text[separator..index];
        if !matches!(separator, "." | "_" | "__") && !separator.bytes().all(|b| b == b'-') {
            return false;
        }
    }
}

/// Whether `hex` is a full SHA-256 digest: 64 lowercase hexadecimal digits.
pub(crate) fn sha256(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
