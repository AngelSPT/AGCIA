//! Bounded file reads on the background executor. Paths never appear in errors.
use super::{fail, Value};
use agm_core::tree::Root;
use serde_json::json;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};
const LIMIT: usize = 64 * 1024;
fn valid_component(s: &str) -> bool {
    if s.is_empty()
        || matches!(s, "." | "..")
        || s.ends_with(['.', ' '])
        || s.chars()
            .any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
    {
        return false;
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}
fn relative(path: &str) -> bool {
    path.is_empty() || (path.len() <= 4096 && path.split('/').all(valid_component))
}
fn native(root: Root) -> Result<PathBuf, &'static str> {
    match root {
        Root::Local { path } => Ok(path.into()),
        Root::Wsl { distro, path } => {
            if !path.starts_with('/') || !valid_component(&distro) {
                return Err("files_unavailable");
            }
            #[cfg(windows)]
            {
                Ok(PathBuf::from(format!(
                    "\\\\wsl.localhost\\{distro}{}",
                    path.replace('/', "\\")
                )))
            }
            #[cfg(not(windows))]
            {
                Ok(path.into())
            }
        }
    }
}
fn plain(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return false;
        } // reparse point, including junctions
    }
    !meta.file_type().is_symlink() && (meta.is_dir() || meta.is_file())
}
fn checked(root: &Path, path: &str) -> Result<PathBuf, &'static str> {
    if !relative(path) {
        return Err("invalid_path");
    }
    let mut target = root.to_owned();
    for p in path.split('/').filter(|p| !p.is_empty()) {
        target.push(p);
        let m = fs::symlink_metadata(&target).map_err(|_| "not_found")?;
        if !plain(&m) {
            return Err("unsafe_path");
        }
    }
    let canonical = target.canonicalize().map_err(|_| "not_found")?;
    if !canonical.starts_with(root) {
        return Err("unsafe_path");
    }
    Ok(canonical)
}
// Resolve the opened object, closing the check/open race before any content is read.
#[cfg(target_os = "linux")]
fn opened_path(file: &File) -> Result<PathBuf, &'static str> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(|_| "unsafe_path")
}
#[cfg(windows)]
fn opened_path(file: &File) -> Result<PathBuf, &'static str> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{GetFinalPathNameByHandleW, GETFINALPATHNAMEBYHANDLE_FLAGS},
    };
    let mut buffer = vec![0u16; 32768];
    // SAFETY: el archivo vive durante la consulta y se pasa un búfer UTF-16 válido.
    let n = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle()),
            &mut buffer,
            GETFINALPATHNAMEBYHANDLE_FLAGS(0),
        )
    } as usize;
    if n == 0 || n >= buffer.len() {
        return Err("unsafe_path");
    }
    Ok(std::ffi::OsString::from_wide(&buffer[..n]).into())
}
#[cfg(not(any(windows, target_os = "linux")))]
fn opened_path(_: &File) -> Result<PathBuf, &'static str> {
    Err("files_unavailable")
}

pub(super) fn dispatch(root: Root, request: Value) -> Value {
    match run(root, &request) {
        Ok(v) => v,
        Err(e) => fail(e),
    }
}
fn run(root: Root, request: &Value) -> Result<Value, &'static str> {
    let root = native(root)?
        .canonicalize()
        .map_err(|_| "files_unavailable")?;
    let path = request
        .get("path")
        .and_then(Value::as_str)
        .ok_or("invalid_path")?;
    let target = checked(&root, path)?;
    let meta = fs::symlink_metadata(&target).map_err(|_| "not_found")?;
    if !plain(&meta) {
        return Err("unsafe_path");
    }
    if request["op"] == "files.read" {
        if !meta.is_file() {
            return Err("not_a_file");
        }
        let mut opts = fs::OpenOptions::new();
        opts.read(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(0x20000 | 0x800);
        } // O_NOFOLLOW | O_NONBLOCK
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
                .share_mode(FILE_SHARE_READ.0);
        } // FILE_FLAG_OPEN_REPARSE_POINT
        let file = opts.open(&target).map_err(|_| "unreadable")?;
        if !file.metadata().is_ok_and(|m| plain(&m) && m.is_file())
            || !opened_path(&file)?.starts_with(&root)
        {
            return Err("unsafe_path");
        }
        let mut bytes = Vec::new();
        file.take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "unreadable")?;
        if bytes.len() > LIMIT {
            return Err("file_too_large");
        }
        let text = String::from_utf8(bytes).map_err(|_| "not_text")?;
        if text
            .chars()
            .any(|c| c == '\0' || (c.is_control() && !matches!(c, '\n' | '\r' | '\t')))
        {
            return Err("not_text");
        }
        return Ok(json!({"ok":true,"text":text}));
    }
    if !meta.is_dir() {
        return Err("not_a_directory");
    }
    let cursor = match request.get("cursor") {
        None => 0,
        Some(v) => v.as_u64().filter(|v| *v <= 10000).ok_or("invalid_cursor")? as usize,
    };
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep the directory pinned while enumerating; reject reparse targets.
        options
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x20000 | 0x10000); // O_NOFOLLOW | O_DIRECTORY
    }
    let directory = options.open(&target).map_err(|_| "unreadable")?;
    if !directory.metadata().is_ok_and(|m| plain(&m) && m.is_dir())
        || !opened_path(&directory)?.starts_with(&root)
    {
        return Err("unsafe_path");
    }
    #[cfg(target_os = "linux")]
    let enumerate = {
        use std::os::fd::AsRawFd;
        PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
    };
    #[cfg(not(target_os = "linux"))]
    let enumerate = target;
    let mut entries = Vec::new();
    for (index, entry) in fs::read_dir(&enumerate)
        .map_err(|_| "unreadable")?
        .enumerate()
    {
        if index >= 10000 {
            return Err("directory_too_large");
        }
        let entry = entry.map_err(|_| "unreadable")?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "unsupported_name")?;
        if !valid_component(&name) {
            continue;
        }
        let m = fs::symlink_metadata(entry.path()).map_err(|_| "unreadable")?;
        if !plain(&m) {
            continue;
        }
        entries.push((name, if m.is_dir() { "directory" } else { "file" }));
        if entries.len() > 10000 {
            return Err("directory_too_large");
        }
    }
    entries.sort_unstable();
    if cursor > entries.len() {
        return Err("invalid_cursor");
    }
    let end = (cursor + 128).min(entries.len());
    let page: Vec<_> = entries[cursor..end]
        .iter()
        .map(|(name, kind)| json!({"name":name,"kind":kind}))
        .collect();
    Ok(json!({"ok":true,"entries":page,"cursor":if end<entries.len(){Some(end)}else{None}}))
}
#[cfg(test)]
mod tests {
    use super::{dispatch, fs, json, relative, Root, LIMIT};
    #[test]
    fn rejects_escapes_and_windows_devices() {
        for path in [
            "../x", "/x", "a/../b", "a\\b", "C:x", "x:stream", "NUL", "com1.txt", "lpt¹", "a.",
            "a ", "a//b", "\0",
        ] {
            assert!(!relative(path), "{path:?}");
        }
        for path in ["", "src", "src/main.rs", "código/好.txt"] {
            assert!(relative(path));
        }
    }
    #[test]
    fn directories_are_paged_and_links_are_omitted() {
        let root = std::env::temp_dir().join(format!("agm-workspace-{}", super::super::fresh()));
        fs::create_dir(&root).unwrap();
        for n in 0..130 {
            fs::write(root.join(format!("file-{n:03}")), []).unwrap();
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/", root.join("escape")).unwrap();
        }
        let list = |cursor: u64| {
            dispatch(
                Root::Local {
                    path: root.to_string_lossy().into_owned(),
                },
                json!({"op":"files.list","path":"","cursor":cursor}),
            )
        };
        let first = list(0);
        assert_eq!(first["entries"].as_array().unwrap().len(), 128);
        assert_eq!(first["entries"][0]["name"], "file-000");
        assert_eq!(first["cursor"], 128);
        let second = list(128);
        assert_eq!(second["entries"].as_array().unwrap().len(), 2);
        assert!(second["cursor"].is_null());
        assert_eq!(list(131)["error"], "invalid_cursor");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn confinement_and_text_limits() {
        let root = std::env::temp_dir().join(format!("agm-workspace-{}", super::super::fresh()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("ok"), "hello\n").unwrap();
        fs::write(root.join("large"), vec![b'x'; LIMIT + 1]).unwrap();
        fs::write(root.join("binary"), [0, 1, 2]).unwrap();
        let read = |path: &str| {
            dispatch(
                Root::Local {
                    path: root.to_string_lossy().into_owned(),
                },
                json!({"op":"files.read","path":path}),
            )
        };
        assert_eq!(read("ok")["text"], "hello\n");
        assert_eq!(read("large")["error"], "file_too_large");
        assert_eq!(read("binary")["error"], "not_text");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("ok", root.join("link")).unwrap();
            assert_eq!(read("link")["error"], "unsafe_path");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
