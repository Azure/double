//! Reads and sets who can open a file or directory on Windows.
//!
//! Azure Double keeps its installation root, a key that can sign certificates for local names,
//! only where no other user can read or change it. On Unix the standard library reports a file's
//! owner and mode. On Windows the counterpart is the file's owner and its discretionary access
//! control list (DACL), and the standard library has no API that reads either one or that creates
//! a file with an access list of its own. This crate is that API, and it is the only crate in
//! Azure Double that has unsafe code.
//!
//! It decides nothing about which users may have access: it opens a path without following a
//! symbolic link or junction, reports the owner and access list of an open file, and creates a
//! file or directory whose access list grants full control to the users the caller names and
//! inherits nothing from its parent. Each call into Win32 is one unsafe operation with the
//! contract it relies on next to it.
#![cfg(windows)]

use std::ffi::c_void;
use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions};
use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::{
    ERROR_SUCCESS, FALSE, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetTokenInformation,
    INHERIT_ONLY_ACE, INHERITED_ACE, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `AceType` of an access-allowed entry, from
/// <https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-ace_header>.
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
/// `AceType` of an access-denied entry, from the same page.
const ACCESS_DENIED_ACE_TYPE: u8 = 1;

/// A security identifier in its string form, such as `S-1-5-18`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sid(String);

impl Sid {
    /// The user the current process runs as.
    ///
    /// # Errors
    ///
    /// Returns the error Windows reports when the process's token can't be read.
    pub fn current_user() -> io::Result<Self> {
        // SAFETY: GetCurrentProcess has no preconditions and returns a pseudo-handle that needs
        // no closing.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getcurrentprocess
        let process = unsafe { GetCurrentProcess() };
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: OpenProcessToken takes a process handle and writes the token handle to a
        // pointer to a local.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openprocesstoken
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) } == FALSE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken succeeded, so `token` is an open handle that nothing else owns
        // and that must be closed with CloseHandle, which OwnedHandle does.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openprocesstoken
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut length = 0_u32;
        // SAFETY: with no buffer and a length of 0, GetTokenInformation only writes the length it
        // needs to `length`. It fails with ERROR_INSUFFICIENT_BUFFER, which the next call covers.
        // https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-gettokeninformation
        let _ = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                ptr::null_mut(),
                0,
                &raw mut length,
            )
        };
        // A u64 buffer is aligned for TOKEN_USER, which holds a pointer.
        let words = usize::try_from(length)
            .map_err(io::Error::other)?
            .div_ceil(size_of::<u64>());
        let mut buffer = vec![0_u64; words];
        // SAFETY: `buffer` holds at least `length` writable bytes, aligned for TOKEN_USER.
        // https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-gettokeninformation
        let written = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                length,
                &raw mut length,
            )
        };
        if written == FALSE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: GetTokenInformation wrote a TOKEN_USER at the start of `buffer`.
        // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-token_user
        let user = unsafe { buffer.as_ptr().cast::<TOKEN_USER>().read() };
        // The SID it points to is in `buffer`, which lives until the end of this function.
        sid_string(user.User.Sid)
    }

    /// The `SYSTEM` account, `S-1-5-18`, which Windows services run as.
    #[must_use]
    pub fn local_system() -> Self {
        Self("S-1-5-18".to_owned())
    }

    /// The local Administrators group, `S-1-5-32-544`.
    #[must_use]
    pub fn administrators() -> Self {
        Self("S-1-5-32-544".to_owned())
    }

    /// The `OWNER RIGHTS` identity, `S-1-3-4`, which stands for whoever owns the file.
    #[must_use]
    pub fn owner_rights() -> Self {
        Self("S-1-3-4".to_owned())
    }

    /// The string form, such as `S-1-5-18`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an access-list entry does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AceKind {
    /// It grants its access mask to its trustee.
    Allowed,
    /// It denies its access mask to its trustee.
    Denied,
    /// Any other entry type, such as an object or callback entry, by its `AceType`.
    Other(u8),
}

/// One entry in a file's access list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ace {
    /// What the entry does.
    pub kind: AceKind,
    /// The entry came from the parent directory rather than being set on the file itself.
    pub inherited: bool,
    /// The entry applies only to files and directories created inside this one, not to it.
    pub inherit_only: bool,
    /// The access rights it grants or denies, or 0 for an [`AceKind::Other`] entry.
    pub mask: u32,
    /// The user or group it applies to, or `None` for an [`AceKind::Other`] entry.
    pub trustee: Option<Sid>,
}

/// A file's owner and access list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Security {
    /// The file's owner, who can always change its access list.
    pub owner: Sid,
    /// The access list's entries in order, or `None` for a missing access list, which grants
    /// everyone full control.
    pub dacl: Option<Vec<Ace>>,
}

/// Opens `path` for reading without following a symbolic link or junction.
///
/// When `path` is one, the handle is to the link itself, whose attributes include
/// `FILE_ATTRIBUTE_REPARSE_POINT`. Opens a directory as well as a file. Other processes can't
/// delete or rename `path` while the handle is open.
///
/// # Errors
///
/// Returns the error Windows reports when `path` can't be opened.
pub fn open_no_follow(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        // Without FILE_SHARE_DELETE, nobody can delete or rename the path while it is open.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Reads the owner and access list of the open file or directory `file`.
///
/// # Errors
///
/// Returns the error Windows reports when either can't be read.
pub fn security_of(file: &File) -> io::Result<Security> {
    let mut owner: PSID = ptr::null_mut();
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor = LocalMemory(ptr::null_mut());
    // SAFETY: GetSecurityInfo takes an open handle, which `file` keeps open for the call, and
    // pointers to locals. It allocates the descriptor, which LocalMemory frees with LocalFree,
    // and points `owner` and `dacl` into it, or sets `dacl` to null for a missing access list.
    // https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-getsecurityinfo
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &raw mut owner,
            ptr::null_mut(),
            &raw mut dacl,
            ptr::null_mut(),
            &raw mut descriptor.0,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status.cast_signed()));
    }
    if owner.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the security descriptor names no owner",
        ));
    }
    let owner = sid_string(owner)?;
    let dacl = if dacl.is_null() {
        None
    } else {
        Some(entries(dacl)?)
    };
    drop(descriptor);
    Ok(Security { owner, dacl })
}

/// Creates the directory `path` with an access list that inherits nothing from its parent.
///
/// The directory is owned by `owner`, and its access list grants full control to each of
/// `full_control` and passes those entries on to everything created inside it.
///
/// # Errors
///
/// Returns the error Windows reports, which has the kind [`io::ErrorKind::AlreadyExists`] when
/// `path` exists.
pub fn create_directory(path: &Path, owner: &Sid, full_control: &[&Sid]) -> io::Result<()> {
    let descriptor = private_descriptor(owner, full_control, "OICI")?;
    let attributes = security_attributes(&descriptor);
    let path = wide_path(path)?;
    // SAFETY: CreateDirectoryW reads a NUL-terminated path and a SECURITY_ATTRIBUTES whose
    // descriptor `descriptor` keeps allocated for the call.
    // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createdirectoryw
    if unsafe { CreateDirectoryW(path.as_ptr(), &raw const attributes) } == FALSE {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Creates the file `path` for writing with an access list that inherits nothing from its parent.
///
/// The file is owned by `owner`, and its access list grants full control to each of
/// `full_control`. Fails rather than open a file, symbolic link, or junction already at `path`.
///
/// # Errors
///
/// Returns the error Windows reports, which has the kind [`io::ErrorKind::AlreadyExists`] when
/// `path` exists.
pub fn create_file(path: &Path, owner: &Sid, full_control: &[&Sid]) -> io::Result<File> {
    let descriptor = private_descriptor(owner, full_control, "")?;
    let attributes = security_attributes(&descriptor);
    let path = wide_path(path)?;
    // SAFETY: CreateFileW reads a NUL-terminated path and a SECURITY_ATTRIBUTES whose descriptor
    // `descriptor` keeps allocated for the call. CREATE_NEW fails when anything is at the path.
    // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_WRITE,
            0,
            &raw const attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateFileW succeeded, so `handle` is an open file handle that nothing else owns
    // and that must be closed with CloseHandle, which File does.
    // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

/// Memory that Windows allocated with `LocalAlloc`, freed when dropped.
struct LocalMemory(*mut c_void);

impl Drop for LocalMemory {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from a Win32 function that allocates with LocalAlloc and
            // says to free with LocalFree, and nothing else frees it.
            // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-localfree
            unsafe { LocalFree(self.0) };
        }
    }
}

/// A self-relative security descriptor owned by `owner` whose protected access list grants full
/// control to each of `full_control`, with the SDDL inheritance flags `inheritance`.
fn private_descriptor(
    owner: &Sid,
    full_control: &[&Sid],
    inheritance: &str,
) -> io::Result<LocalMemory> {
    let mut entries = String::new();
    for sid in full_control {
        write!(entries, "(A;{inheritance};FA;;;{sid})").map_err(io::Error::other)?;
    }
    let sddl: Vec<u16> = format!("O:{owner}D:P{entries}")
        .encode_utf16()
        .chain(iter::once(0))
        .collect();
    let mut descriptor = LocalMemory(ptr::null_mut());
    // SAFETY: the function reads a NUL-terminated SDDL string and writes a descriptor it
    // allocates with LocalAlloc, which LocalMemory frees.
    // https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertstringsecuritydescriptortosecuritydescriptorw
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor.0,
            ptr::null_mut(),
        )
    };
    if converted == FALSE {
        return Err(io::Error::last_os_error());
    }
    Ok(descriptor)
}

fn security_attributes(descriptor: &LocalMemory) -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
            .expect("SECURITY_ATTRIBUTES is a few bytes"),
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: FALSE,
    }
}

/// `path` as a NUL-terminated UTF-16 string.
fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a path can't contain a NUL character",
        ));
    }
    Ok(wide.into_iter().chain(iter::once(0)).collect())
}

/// The entries of the access list `acl`, which points into a security descriptor that outlives
/// this call.
fn entries(acl: *const ACL) -> io::Result<Vec<Ace>> {
    // SAFETY: `acl` points to an ACL header, which begins every access list.
    // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-acl
    let count = unsafe { acl.read_unaligned() }.AceCount;
    let mut entries = Vec::with_capacity(usize::from(count));
    for index in 0..u32::from(count) {
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: GetAce reads the access list and writes a pointer into it for an index below
        // its entry count.
        // https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-getace
        if unsafe { GetAce(acl, index, &raw mut ace) } == FALSE {
            return Err(io::Error::last_os_error());
        }
        let ace = ace.cast::<u8>().cast_const();
        // SAFETY: every access-list entry begins with an ACE_HEADER.
        // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-ace_header
        let header = unsafe { ace.cast::<ACE_HEADER>().read_unaligned() };
        let flags = u32::from(header.AceFlags);
        let kind = match header.AceType {
            ACCESS_ALLOWED_ACE_TYPE => AceKind::Allowed,
            ACCESS_DENIED_ACE_TYPE => AceKind::Denied,
            other => AceKind::Other(other),
        };
        let (mask, trustee) = if matches!(kind, AceKind::Other(_)) {
            (0, None)
        } else {
            // Allowed and denied entries share one layout: the header, the mask, then the SID.
            // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-access_allowed_ace
            let mask_at = ace.wrapping_add(std::mem::offset_of!(ACCESS_ALLOWED_ACE, Mask));
            // SAFETY: an allowed or denied entry holds a u32 mask after its header.
            // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-access_allowed_ace
            let mask = unsafe { mask_at.cast::<u32>().read_unaligned() };
            let sid_at = ace.wrapping_add(std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart));
            (mask, Some(sid_string(sid_at.cast_mut().cast())?))
        };
        entries.push(Ace {
            kind,
            inherited: flags & INHERITED_ACE != 0,
            inherit_only: flags & INHERIT_ONLY_ACE != 0,
            mask,
            trustee,
        });
    }
    Ok(entries)
}

/// The string form of the SID at `sid`, which must point to a valid SID.
fn sid_string(sid: PSID) -> io::Result<Sid> {
    let mut text = LocalMemory(ptr::null_mut());
    // SAFETY: ConvertSidToStringSidW reads the SID at `sid`, which the caller keeps valid, and
    // writes a NUL-terminated string it allocates with LocalAlloc, which LocalMemory frees.
    // https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertsidtostringsidw
    if unsafe { ConvertSidToStringSidW(sid, (&raw mut text.0).cast()) } == FALSE {
        return Err(io::Error::last_os_error());
    }
    let start = text.0.cast::<u16>().cast_const();
    let mut length = 0;
    // SAFETY: the string is NUL-terminated, so every unit up to and including the NUL is
    // readable.
    // https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertsidtostringsidw
    while unsafe { start.wrapping_add(length).read() } != 0 {
        length += 1;
    }
    // SAFETY: the `length` units before the NUL are initialized and stay allocated until `text`
    // is dropped, after the copy below.
    // https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertsidtostringsidw
    let units = unsafe { slice::from_raw_parts(start, length) };
    let string = String::from_utf16(units)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    drop(text);
    Ok(Sid(string))
}
