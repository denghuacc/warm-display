//! Enumerate active monitor devices and build stable settings keys.
//!
//! `EnumDisplayMonitors` only returns monitors that are currently part of the
//! desktop, which naturally excludes inactive GameViewer-style virtual
//! displays. The key uses the monitor interface ID (falling back to the
//! monitor name and then `\\.\DISPLAYn`) plus the current resolution, so a
//! DISPLAY-number reshuffle does not mismatch saved settings.

use std::collections::HashSet;
use std::mem::zeroed;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_MIRRORING_DRIVER, HDC, HMONITOR, MONITORINFO,
    MONITORINFOEXW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    /// Stable settings key: monitor identity + current resolution.
    pub key: String,
    /// `\\.\DISPLAYn`, passed to `CreateDCW`.
    pub device_name: String,
    /// Human-readable monitor name and short device name.
    pub label: String,
    /// Monitor interface path, or the monitor name, or the device name.
    pub stable_id: String,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InactiveDisplay {
    pub device_name: String,
    pub label: String,
}

pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end]).trim().to_string()
}

fn short_device_name(device_name: &str) -> &str {
    device_name.strip_prefix(r"\\.\").unwrap_or(device_name)
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let monitors = &mut *(lparam as *mut Vec<HMONITOR>);
    monitors.push(monitor);
    TRUE
}

fn monitor_info(monitor: HMONITOR) -> Option<(String, i32, i32)> {
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            monitor,
            &mut info as *mut MONITORINFOEXW as *mut MONITORINFO,
        )
    };
    if ok == 0 {
        return None;
    }
    let width = info.monitorInfo.rcMonitor.right - info.monitorInfo.rcMonitor.left;
    let height = info.monitorInfo.rcMonitor.bottom - info.monitorInfo.rcMonitor.top;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some((from_wide(&info.szDevice), width, height))
}

fn adapter_device_string(device_name: &str) -> String {
    let mut index = 0u32;
    loop {
        let mut adapter: DISPLAY_DEVICEW = unsafe { zeroed() };
        adapter.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), index, &mut adapter, 0) };
        if ok == 0 {
            return String::new();
        }
        if from_wide(&adapter.DeviceName).eq_ignore_ascii_case(device_name) {
            return from_wide(&adapter.DeviceString);
        }
        index += 1;
    }
}

fn monitor_identity(device_name: &str) -> (String, String) {
    // Ask for the monitor attached to this display device. DeviceString is the
    // EDID name ("AOC 24B30H"); DeviceID is the monitor interface path.
    let mut monitor: DISPLAY_DEVICEW = unsafe { zeroed() };
    monitor.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
    let name_wide = wide(device_name);
    let ok = unsafe {
        EnumDisplayDevicesW(
            name_wide.as_ptr(),
            0,
            &mut monitor,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    };

    let (name, device_id) = if ok != 0 {
        (
            from_wide(&monitor.DeviceString),
            from_wide(&monitor.DeviceID),
        )
    } else {
        (String::new(), String::new())
    };

    let adapter_name = adapter_device_string(device_name);
    let stable_id = if !device_id.is_empty() {
        device_id
    } else if !name.is_empty() {
        name.clone()
    } else {
        device_name.to_string()
    };
    let label_name = if name.is_empty() { adapter_name } else { name };

    (label_name, stable_id)
}

/// Active monitors only, in a deterministic order.
pub fn enumerate_active() -> Vec<DisplayInfo> {
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let ok = unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect_monitor),
            &mut monitors as *mut Vec<HMONITOR> as LPARAM,
        )
    };
    if ok == 0 {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut displays = Vec::new();
    for monitor in monitors {
        let Some((device_name, width, height)) = monitor_info(monitor) else {
            continue;
        };
        if device_name.is_empty() || !seen.insert(device_name.clone()) {
            continue;
        }

        let (label_name, stable_id) = monitor_identity(&device_name);
        let label = if label_name.is_empty() {
            short_device_name(&device_name).to_string()
        } else {
            format!("{label_name} · {}", short_device_name(&device_name))
        };
        let key = format!("{stable_id}|{width}x{height}");

        displays.push(DisplayInfo {
            key,
            device_name,
            label,
            stable_id,
            width,
            height,
        });
    }

    displays.sort_by(|a, b| a.device_name.cmp(&b.device_name));
    displays
}

/// Display devices that are not active. Used only to make `--selftest` output
/// explicit about skipped virtual displays.
pub fn enumerate_inactive() -> Vec<InactiveDisplay> {
    let active: HashSet<String> = enumerate_active()
        .into_iter()
        .map(|display| display.device_name)
        .collect();
    let mut skipped = Vec::new();
    let mut adapter_index = 0u32;
    let mut seen = HashSet::new();

    loop {
        let mut adapter: DISPLAY_DEVICEW = unsafe { zeroed() };
        adapter.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), adapter_index, &mut adapter, 0) };
        if ok == 0 {
            break;
        }
        adapter_index += 1;

        if adapter.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }

        let mut monitor_index = 0u32;
        loop {
            let mut monitor: DISPLAY_DEVICEW = unsafe { zeroed() };
            monitor.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            let ok = unsafe {
                EnumDisplayDevicesW(adapter.DeviceName.as_ptr(), monitor_index, &mut monitor, 0)
            };
            if ok == 0 {
                break;
            }
            monitor_index += 1;

            let device_name = from_wide(&monitor.DeviceName);
            if device_name.is_empty()
                || monitor.StateFlags & DISPLAY_DEVICE_ACTIVE != 0
                || active.contains(&device_name)
                || !seen.insert(device_name.clone())
            {
                continue;
            }

            let name = from_wide(&monitor.DeviceString);
            let adapter_name = from_wide(&adapter.DeviceString);
            let label = match (name.is_empty(), adapter_name.is_empty()) {
                (false, false) => format!("{name} · {adapter_name}"),
                (false, true) => name,
                (true, false) => adapter_name,
                (true, true) => short_device_name(&device_name).to_string(),
            };
            skipped.push(InactiveDisplay { device_name, label });
        }
    }

    skipped.sort_by(|a, b| a.device_name.cmp(&b.device_name));
    skipped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_roundtrip() {
        let text = "AOC 24B30H";
        assert_eq!(from_wide(&wide(text)), text);
    }

    #[test]
    fn short_device_name_strips_prefix() {
        assert_eq!(short_device_name(r"\\.\DISPLAY1"), "DISPLAY1");
        assert_eq!(short_device_name("DISPLAY1"), "DISPLAY1");
    }
}
