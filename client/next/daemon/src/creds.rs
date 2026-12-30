//! The session keys in Windows Credential Manager, one entry for each party (its server).

use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

use crate::util::w;

fn target(api_base: &str) -> Vec<u16> {
    w(&format!("Clipshare Next:{api_base}"))
}

pub fn load(api_base: &str) -> Option<String> {
    read(target(api_base))
}

/// Sign-in of the older client (`adopt.rs`).
pub fn load_from(app: &str, api_base: &str) -> Option<String> {
    read(w(&format!("{app}:{api_base}")))
}

fn read(t: Vec<u16>) -> Option<String> {
    // SAFETY: `CredReadW` succeeded, so `cred` is a valid credential and its blob has `CredentialBlobSize` bytes. It is
    // copied and then freed once.
    unsafe {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 || cred.is_null() || (*cred).CredentialBlob.is_null() {
            return None;
        }
        let c = &*cred;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let token = String::from_utf8(bytes.to_vec()).ok();
        CredFree(cred as *const _);
        token.filter(|t| !t.is_empty())
    }
}

pub fn store(api_base: &str, token: &str) -> bool {
    let mut t = target(api_base);
    let mut user = w("clipshare-client");
    let mut blob = token.as_bytes().to_vec();
    // SAFETY: zeros are a valid CREDENTIALW. The texts end with zero, and they and `blob` live through the call, which
    // copies them.
    unsafe {
        let mut cred: CREDENTIALW = std::mem::zeroed();
        cred.Type = CRED_TYPE_GENERIC;
        cred.TargetName = t.as_mut_ptr();
        cred.UserName = user.as_mut_ptr();
        cred.CredentialBlobSize = blob.len() as u32;
        cred.CredentialBlob = blob.as_mut_ptr();
        cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
        CredWriteW(&cred, 0) != 0
    }
}

pub fn delete(api_base: &str) {
    let t = target(api_base);
    // SAFETY: the text ends with zero and lives through the call.
    unsafe {
        CredDeleteW(t.as_ptr(), CRED_TYPE_GENERIC, 0);
    }
}
