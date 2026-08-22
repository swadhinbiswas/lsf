use std::path::Path;

/// Read the SELinux security context of a path via `security.selinux` xattr.
/// Returns "?" when unavailable (non-Linux, no SELinux, or error), like GNU ls.
#[cfg(target_os = "linux")]
pub fn getfilecon(path: &Path) -> String {
    use std::ffi::CString;

    let Ok(cpath) = CString::new(path.as_os_str().as_encoded_bytes()) else {
        return "?".to_string();
    };
    let cname = match CString::new("security.selinux") {
        Ok(c) => c,
        Err(_) => return "?".to_string(),
    };
    unsafe {
        let mut buf = [0u8; 256];
        let n = libc::lgetxattr(
            cpath.as_ptr(),
            cname.as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len() - 1,
        );
        if n <= 0 {
            return "?".to_string();
        }
        let n = (n as usize).min(buf.len());
        let s = String::from_utf8_lossy(&buf[..n]);
        let trimmed = s.trim_end_matches('\0').trim().to_string();
        if trimmed.is_empty() {
            "?".to_string()
        } else {
            trimmed
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn getfilecon(_path: &Path) -> String {
    "?".to_string()
}
