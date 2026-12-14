//! Per-user autostart through a single value under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. HKLM is never touched.

use std::mem::zeroed;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "WarmDisplay";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide_lossy(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn open_run_key(access: u32) -> Result<windows_sys::Win32::System::Registry::HKEY, u32> {
    let subkey = wide(RUN_KEY);
    let mut key = unsafe { zeroed() };
    let result = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut key) };
    if result == ERROR_SUCCESS {
        Ok(key)
    } else {
        Err(result)
    }
}

fn read_run_value() -> Result<Option<String>, u32> {
    let key = match open_run_key(KEY_QUERY_VALUE) {
        Ok(key) => key,
        Err(ERROR_FILE_NOT_FOUND) => return Ok(None),
        Err(code) => return Err(code),
    };

    let name = wide(VALUE_NAME);
    let mut value_type = 0u32;
    let mut size = 0u32;
    let result = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut size,
        )
    };

    if result == ERROR_FILE_NOT_FOUND {
        unsafe { RegCloseKey(key) };
        return Ok(None);
    }
    if result != ERROR_SUCCESS {
        unsafe { RegCloseKey(key) };
        return Err(result);
    }

    let mut buffer = vec![0u8; size as usize];
    let mut actual_size = size;
    let result = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            buffer.as_mut_ptr(),
            &mut actual_size,
        )
    };
    unsafe { RegCloseKey(key) };
    if result != ERROR_SUCCESS {
        return Err(result);
    }
    buffer.truncate(actual_size as usize);

    if value_type != REG_SZ {
        return Ok(None);
    }
    Ok(Some(from_wide_lossy(&buffer)))
}

/// True when the Run value exists. Any read failure is reported so the caller
/// can keep the saved setting instead of silently clearing it.
pub fn is_enabled() -> Result<bool, String> {
    read_run_value()
        .map(|value| value.is_some())
        .map_err(|code| format!("cannot read HKCU Run value (Win32 error {code})"))
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        set_value()
    } else {
        delete_value()
    }
}

fn set_value() -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("cannot resolve the executable path: {error}"))?;
    let command = format!("\"{}\" --autostart", executable.display());
    let subkey = wide(RUN_KEY);
    let name = wide(VALUE_NAME);
    let value = wide(&command);

    let mut key = unsafe { zeroed() };
    let result = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        )
    };
    if result != ERROR_SUCCESS {
        return Err(format!("cannot open HKCU Run key (Win32 error {result})"));
    }

    let result = unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            value.as_ptr() as *const u8,
            (value.len() * std::mem::size_of::<u16>()) as u32,
        )
    };
    unsafe { RegCloseKey(key) };
    if result != ERROR_SUCCESS {
        return Err(format!(
            "cannot write HKCU Run value (Win32 error {result})"
        ));
    }

    // Confirm the value the system actually sees; this also catches a stale
    // value left by an older installation.
    match read_run_value() {
        Ok(Some(actual)) if actual == command => Ok(()),
        Ok(Some(actual)) => Err(format!("HKCU Run value readback mismatch: {actual}")),
        Ok(None) => Err("HKCU Run value disappeared after writing".to_string()),
        Err(code) => Err(format!("cannot verify HKCU Run value (Win32 error {code})")),
    }
}

fn delete_value() -> Result<(), String> {
    let key = match open_run_key(KEY_SET_VALUE) {
        Ok(key) => key,
        Err(ERROR_FILE_NOT_FOUND) => return Ok(()),
        Err(code) => {
            return Err(format!("cannot open HKCU Run key (Win32 error {code})"));
        }
    };

    let name = wide(VALUE_NAME);
    let result = unsafe { RegDeleteValueW(key, name.as_ptr()) };
    unsafe { RegCloseKey(key) };
    if result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!(
            "cannot delete HKCU Run value (Win32 error {result})"
        ))
    }
}
