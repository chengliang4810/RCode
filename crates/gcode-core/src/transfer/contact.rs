use super::*;

impl Transfer {
    pub fn for_contact(data: &Path, assistant: String, generation: u64) -> Result<Self> {
        let mut transfer = Self::new(data, data)?;
        transfer.contact = Some((assistant, generation));
        Ok(transfer)
    }
}
fn decode(raw: &str) -> Result<String> {
    let encoded = format!("s={raw}");
    let mut fields = parse(encoded.as_bytes());
    let value = fields.next().ok_or_else(invalid)?.1.into_owned();
    if fields.next().is_some() || value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok(value)
}
fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn endpoint(uri: &str) -> Result<(String, &str)> {
    let (owner, id) = uri
        .split('?')
        .next()
        .and_then(|s| s.strip_prefix("/api/gcode/assistants/"))
        .and_then(|s| s.split_once("/contact/attachments/"))
        .ok_or_else(invalid)?;
    if owner.contains('/') || !valid_id(id) {
        return Err(invalid());
    }
    Ok((decode(owner)?, id))
}
pub fn contact_owner(uri: &str) -> Result<String> {
    Ok(endpoint(uri)?.0)
}
fn directory(data: &Path, assistant: &str, generation: u64) -> Result<PathBuf> {
    let key = Sha256::digest(assistant.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Ok(data
        .canonicalize()?
        .join("contact-attachments")
        .join(key)
        .join(generation.to_string()))
}
fn valid_mime(mime: &str) -> bool {
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    mime.split_once('/')
        .is_some_and(|(a, b)| token(a) && token(b))
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.encode_utf16().count() <= 512
        && !name.contains("..")
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}
pub fn contact_attachment(
    data: &Path,
    assistant: &str,
    attachment: &str,
    generation: u64,
) -> Result<(PathBuf, Value)> {
    if !valid_id(attachment) {
        return Err(invalid());
    }
    let dir = directory(data, assistant, generation)?;
    if dir.canonicalize()? != dir {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let metadata = dir.join(format!("id-{attachment}.json"));
    if metadata.symlink_metadata()?.len() > 8192 || metadata.is_symlink() {
        return Err(invalid());
    }
    let desc: Value = serde_json::from_slice(&fs::read(metadata)?)?;
    let sha = desc["sha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(invalid)?;
    let size = desc["size"]
        .as_u64()
        .filter(|v| (1..=25 * 1024 * 1024).contains(v))
        .ok_or_else(invalid)?;
    if desc["generation"] != generation
        || desc["attachmentID"] != attachment
        || !desc["mime"].as_str().is_some_and(valid_mime)
        || !desc["filename"].as_str().is_some_and(valid_name)
    {
        return Err(invalid());
    }
    let path = dir.join(format!("{sha}.bin"));
    if !path.symlink_metadata().is_ok_and(|m| m.is_file())
        || stream(File::open(&path)?, io::sink(), size)? != sha
    {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok((path, desc))
}

pub(crate) fn find_contact_attachment<'a>(
    roots: impl Iterator<Item = &'a Path>,
    assistant: &str,
    attachment: &str,
    generation: u64,
) -> Result<(PathBuf, Value)> {
    for root in roots {
        match contact_attachment(root, assistant, attachment, generation) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            result => return result,
        }
    }
    Err(ErrorKind::NotFound.into())
}

pub(super) fn upload(
    data: &Path,
    assistant: &str,
    generation: u64,
    uri: &str,
    headers: &Headers,
    input: impl Read,
    check_access: impl Fn() -> Result<()>,
) -> Result<Value> {
    let (owner, id) = endpoint(uri)?;
    let (_, query) = parts(uri);
    if owner != assistant
        || header(headers, "x-contact-generation")
            .or_else(|| query.get("generation").map(String::as_str))
            .and_then(|s| s.parse::<u64>().ok())
            != Some(generation)
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let sha = header(headers, "x-content-sha256")
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(invalid)?
        .to_ascii_lowercase();
    let mime = header(headers, "content-type")
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let name = decode(header(headers, "x-attachment-filename").unwrap_or("attachment"))?;
    if !valid_mime(&mime) || !valid_name(&name) {
        return Err(invalid());
    }
    let size = header(headers, "x-content-size")
        .or_else(|| header(headers, "content-length"))
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|v| (1..=25 * 1024 * 1024).contains(v))
        .ok_or_else(invalid)?;
    if header(headers, "content-length").is_some_and(|s| s.parse::<u64>() != Ok(size)) {
        return Err(invalid());
    }
    let dir = directory(data, assistant, generation)?;
    fs::create_dir_all(&dir)?;
    if dir.canonicalize()? != dir {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let desc = json!({"type":"file","attachmentID":id,"generation":generation,"filename":name,"mime":mime,"size":size,"sha256":sha});
    let metadata = dir.join(format!("id-{id}.json"));
    let mut pending = stage(&dir)?;
    if stream_attachment(input, &mut pending.file, size, &mime)? != sha {
        return Err(ErrorKind::InvalidData.into());
    }
    pending.file.sync_all()?;
    let path = dir.join(format!("{sha}.bin"));
    check_access()?;
    if let Err(e) = pending.publish(&path, &sha) {
        if e.kind() != ErrorKind::AlreadyExists
            || !path.symlink_metadata()?.is_file()
            || stream(File::open(&path)?, io::sink(), size)? != sha
        {
            return Err(e);
        }
    }
    let mut manifest = stage(&dir)?;
    let data_bytes = serde_json::to_vec(&desc)?;
    let digest = stream(
        data_bytes.as_slice(),
        &mut manifest.file,
        data_bytes.len() as u64,
    )?;
    manifest.file.sync_all()?;
    check_access()?;
    if let Err(e) = manifest.publish(&metadata, &digest) {
        if e.kind() != ErrorKind::AlreadyExists
            || contact_attachment(data, assistant, id, generation)?.1 != desc
        {
            return Err(e);
        }
    }
    Ok(desc)
}

pub(super) fn download(
    transfer: &Transfer,
    assistant: &str,
    generation: u64,
    method: &str,
    uri: &str,
    headers: &Headers,
) -> Result<Download> {
    let (owner, id) = endpoint(uri)?;
    if owner != assistant
        || parse(uri.split_once('?').map_or("", |(_, q)| q).as_bytes())
            .filter(|(key, _)| key == "generation")
            .any(|(_, value)| value.parse::<u64>() != Ok(generation))
        || header(headers, "x-contact-generation")
            .is_some_and(|v| v.parse::<u64>() != Ok(generation))
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let roots = std::iter::once(&transfer.data).chain(transfer.history.iter().rev());
    let (path, descriptor) =
        find_contact_attachment(roots.map(PathBuf::as_path), assistant, id, generation)?;
    let dir = path.parent().ok_or_else(invalid)?;
    let mut result = Transfer::new(dir, &transfer.data)?.download_file(
        method,
        &format!(
            "/api/fs/raw?path={}.bin",
            descriptor["sha256"].as_str().ok_or_else(invalid)?
        ),
        headers,
        Some(descriptor["sha256"].to_string()),
    )?;
    let mime = descriptor["mime"].as_str().ok_or_else(invalid)?;
    let disposition = if matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        "inline"
    } else {
        "attachment"
    };
    let encoded = byte_serialize(
        descriptor["filename"]
            .as_str()
            .ok_or_else(invalid)?
            .as_bytes(),
    )
    .collect::<String>()
    .replace('+', "%20");
    result.headers.insert("Content-Type".into(), mime.into());
    result.headers.insert(
        "Content-Disposition".into(),
        format!("{disposition}; filename*=UTF-8''{encoded}"),
    );
    Ok(result)
}
