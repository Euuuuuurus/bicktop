//! Thin Win32 boundary for the three P3.5 power commands.
//!
//! Command selection and automation suppression live in `bicktop-core`. This
//! module only performs the requested operating-system call, and every
//! automated run must set `BICKTOP_POWER_DRYRUN=1` so no API is reached.

use bicktop_core::PowerCommand;
use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_POWEROFF, EWX_REBOOT, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
    SHTDN_REASON_MINOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::w;

struct TokenHandle(HANDLE);

impl Drop for TokenHandle {
    fn drop(&mut self) {
        // SAFETY: The handle came from OpenProcessToken and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub fn execute(command: PowerCommand) -> Result<(), String> {
    if crate::dryrun::enabled("BICKTOP_POWER_DRYRUN") {
        return crate::dryrun::append("power", command.action_name(), None);
    }
    if cfg!(test) || crate::dryrun::enabled("BICKTOP_DISABLE_POWER_ACTIONS") {
        return Ok(());
    }
    match command {
        PowerCommand::Sleep => sleep(),
        PowerCommand::Shutdown => shutdown_or_restart(PowerCommand::Shutdown),
        PowerCommand::Restart => shutdown_or_restart(PowerCommand::Restart),
    }
}

fn sleep() -> Result<(), String> {
    // SAFETY: SetSuspendState has no pointer parameters. The arguments request
    // suspend (not hibernate), no forced action, and normal wake events.
    let result = unsafe { SetSuspendState(0, 0, 0) };
    if result == 0 {
        Err(windows::core::Error::from_thread().to_string())
    } else {
        Ok(())
    }
}

fn shutdown_or_restart(command: PowerCommand) -> Result<(), String> {
    enable_shutdown_privilege()?;
    let flags = match command {
        PowerCommand::Shutdown => EWX_POWEROFF,
        PowerCommand::Restart => EWX_REBOOT,
        PowerCommand::Sleep => unreachable!("sleep is handled separately"),
    };
    let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    // SAFETY: ExitWindowsEx takes plain flags and a reason. No force or
    // force-if-hung bit is present, so applications may veto the transition.
    unsafe { ExitWindowsEx(flags, reason) }.map_err(|error| error.to_string())
}

fn enable_shutdown_privilege() -> Result<(), String> {
    let mut raw_token = HANDLE::default();
    // SAFETY: raw_token is a valid out pointer and GetCurrentProcess returns a
    // pseudo-handle that must not be closed.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut raw_token,
        )
    }
    .map_err(|error| error.to_string())?;
    let _token = TokenHandle(raw_token);

    let mut luid = LUID::default();
    // SAFETY: The privilege name is a static NUL-terminated UTF-16 string and
    // luid is a valid out pointer.
    unsafe { LookupPrivilegeValueW(None, w!("SeShutdownPrivilege"), &mut luid) }
        .map_err(|error| error.to_string())?;
    let privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: privileges is initialized for one LUID and remains live for the
    // duration of the call. Previous state is intentionally not requested.
    let result = unsafe {
        AdjustTokenPrivileges(
            raw_token,
            false,
            Some(&privileges),
            std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
            None,
            None,
        )
    };
    result.map_err(|error| error.to_string())?;
    // AdjustTokenPrivileges can return success while leaving the privilege
    // unassigned; Windows reports that case through GetLastError.
    // SAFETY: GetLastError has no parameters and is called on this thread.
    if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
        return Err("当前令牌未分配关机权限（SeShutdownPrivilege）".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_clean_dryrun() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|error| error.into_inner())
    }

    #[test]
    fn tests_are_statically_suppressed_even_without_environment_guards() {
        let _guard = with_clean_dryrun();
        let dryrun = std::env::var_os("BICKTOP_POWER_DRYRUN");
        let disable = std::env::var_os("BICKTOP_DISABLE_POWER_ACTIONS");
        let log = std::env::var_os("BICKTOP_DRYRUN_LOG");
        // SAFETY: This unit test serializes its own environment mutations and
        // restores every variable before returning.
        unsafe {
            std::env::remove_var("BICKTOP_POWER_DRYRUN");
            std::env::remove_var("BICKTOP_DISABLE_POWER_ACTIONS");
            std::env::remove_var("BICKTOP_DRYRUN_LOG");
        }
        for command in PowerCommand::ALL {
            assert!(execute(command).is_ok());
        }
        // SAFETY: Environment mutation is serialized by the test mutex.
        unsafe {
            if let Some(value) = dryrun {
                std::env::set_var("BICKTOP_POWER_DRYRUN", value);
            }
            if let Some(value) = disable {
                std::env::set_var("BICKTOP_DISABLE_POWER_ACTIONS", value);
            }
            if let Some(value) = log {
                std::env::set_var("BICKTOP_DRYRUN_LOG", value);
            }
        }
    }
}
