#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::ptr;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
#[cfg(windows)]
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
#[cfg(windows)]
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub const PIPE_SDDL_ENV: &str = "LISTEN_NAMEDPIPE_SDDL";

pub fn controller_pipe_sddl(user_sid: &str) -> String {
    format!("D:PAI(A;OICI;GWGR;;;SY)(A;OICI;GWGR;;;{user_sid})")
}

pub fn resolve_controller_pipe_sddl(user_sid: Option<&str>) -> Result<String, String> {
    let sid = user_sid
        .filter(|sid| !sid.trim().is_empty())
        .ok_or_else(|| "could not read the current user SID".to_string())?;
    Ok(controller_pipe_sddl(sid))
}

pub fn controller_pipe_sddl_is_active(value: Option<&str>, expected: &str) -> bool {
    value == Some(expected)
}

#[cfg(windows)]
pub fn restrict_controller_pipe() -> Result<(), String> {
    let sddl = resolve_controller_pipe_sddl(current_user_sid().as_deref())?;
    // SAFETY: called at the start of shell::run, before any thread can read the environment.
    unsafe { std::env::set_var(PIPE_SDDL_ENV, &sddl) };
    let active = std::env::var(PIPE_SDDL_ENV).ok();
    controller_pipe_sddl_is_active(active.as_deref(), &sddl)
        .then_some(())
        .ok_or_else(|| "could not set LISTEN_NAMEDPIPE_SDDL".to_string())
}

#[cfg(windows)]
fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed = 0u32;
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 || (needed as usize) > buffer.len() * std::mem::size_of::<usize>() {
            return None;
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return None;
        }
        let mut len = 0usize;
        while *text.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16(std::slice::from_raw_parts(text, len)).ok();
        LocalFree(text.cast::<c_void>());
        sid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_the_builtin_users_ace_with_only_system_and_the_current_user() {
        let sddl = controller_pipe_sddl("S-1-5-21-1-2-3-1001");
        assert_eq!(
            sddl,
            "D:PAI(A;OICI;GWGR;;;SY)(A;OICI;GWGR;;;S-1-5-21-1-2-3-1001)"
        );
        assert!(!sddl.contains(";;;BU)"));
        assert!(sddl.contains(";;;SY)"));
    }

    #[test]
    fn uses_the_environment_variable_mihomo_reads() {
        assert_eq!(PIPE_SDDL_ENV, "LISTEN_NAMEDPIPE_SDDL");
    }

    #[test]
    fn missing_user_sid_fails_closed() {
        let error = resolve_controller_pipe_sddl(None).unwrap_err();
        assert!(error.contains("SID"));
        assert!(resolve_controller_pipe_sddl(Some("   ")).is_err());
    }

    #[test]
    fn inherited_pipe_sddl_cannot_weaken_the_restriction() {
        let inherited = "D:PAI(A;OICI;GWGR;;;BU)(A;OICI;GWGR;;;WD)";
        let sddl = resolve_controller_pipe_sddl(Some("S-1-5-21-1-2-3-1001")).unwrap();
        assert_eq!(sddl, controller_pipe_sddl("S-1-5-21-1-2-3-1001"));
        assert!(!sddl.contains(";;;BU)"));
        assert!(!sddl.contains(";;;WD)"));
        assert!(!controller_pipe_sddl_is_active(Some(inherited), &sddl));
    }

    #[test]
    fn the_environment_value_must_match_the_expected_sddl() {
        let sddl = controller_pipe_sddl("S-1-5-21-1-2-3-1001");
        assert!(controller_pipe_sddl_is_active(Some(&sddl), &sddl));
        assert!(!controller_pipe_sddl_is_active(None, &sddl));
        assert!(!controller_pipe_sddl_is_active(
            Some("D:PAI(A;;GWGR;;;BU)"),
            &sddl
        ));
    }
}
