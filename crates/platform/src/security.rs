//! Security descriptors restricting local named pipes to the current user SID.
use std::{ffi::c_void, io};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{HSTRING, PWSTR},
};

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct LocalAllocGuard(*mut c_void);

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0)));
            }
        }
    }
}

fn current_user_sddl() -> io::Result<String> {
    let mut token = HANDLE::default();
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| io::Error::other(e.to_string()))?;
    }
    let _token_guard = HandleGuard(token);

    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::other("无法获取当前用户令牌大小"));
    }
    let mut buffer = vec![0u8; needed as usize];
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
    }
    // SAFETY: `buffer` is sized per `GetTokenInformation` for `TOKEN_USER`.
    let token_user = unsafe { &*(buffer.as_ptr().cast::<TOKEN_USER>()) };
    let mut sid_ptr = PWSTR::null();
    unsafe {
        ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr)
            .map_err(|e| io::Error::other(e.to_string()))?;
    }
    let _sid_guard = LocalAllocGuard(sid_ptr.0.cast());
    let sid_str = unsafe { sid_ptr.to_string() }.map_err(|e| io::Error::other(e.to_string()))?;
    Ok(format!("D:P(A;;GA;;;{sid_str})"))
}

pub struct CurrentUserPipeSecurity {
    _sd_guard: LocalAllocGuard,
    attrs: SECURITY_ATTRIBUTES,
}

impl CurrentUserPipeSecurity {
    pub fn new() -> io::Result<Self> {
        let sddl = current_user_sddl()?;
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(sddl),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| io::Error::other(e.to_string()))?;
        }
        let sd_guard = LocalAllocGuard(sd.0);
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        Ok(Self {
            _sd_guard: sd_guard,
            attrs,
        })
    }

    pub fn as_raw_mut(&mut self) -> *mut c_void {
        (&raw mut self.attrs).cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_sddl_is_protected_and_owner_only() {
        let sddl = current_user_sddl().unwrap();
        assert!(
            sddl.starts_with("D:P(A;;GA;;;S-"),
            "unexpected sddl: {sddl}"
        );
        assert!(sddl.ends_with(')'));
        assert!(!sddl.contains("WD"));
        assert!(!sddl.contains("Everyone"));
        let mut sec = CurrentUserPipeSecurity::new().unwrap();
        assert!(!sec.as_raw_mut().is_null());
    }
}
