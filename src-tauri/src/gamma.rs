//! Gamma ramp generation (Tanner Helland approximation) and the Win32 calls
//! that write a ramp to one display device.
//!
//! A ramp is 768 contiguous 16-bit values: 256 red, 256 green, 256 blue.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, HDC};
use windows_sys::Win32::UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp};

pub const TEMP_MIN: u16 = 2000;
pub const TEMP_MAX: u16 = 8000;
pub const TEMP_STEP: u16 = 100;
pub const TEMP_DEFAULT: u16 = 6000;
pub const LINEAR_REFERENCE_TEMP: u16 = 6500;

/// Readback differences of this size or less are treated as a successful
/// apply. Drivers commonly quantize the 16-bit ramp before storing it.
pub const READBACK_TOLERANCE: u16 = 2;

/// Clamp a temperature to the slider domain and snap it to the 100 K step.
pub fn clamp_temperature(kelvin: u16) -> u16 {
    let clamped = kelvin.clamp(TEMP_MIN, TEMP_MAX);
    let snapped = ((clamped + TEMP_STEP / 2) / TEMP_STEP) * TEMP_STEP;
    snapped.clamp(TEMP_MIN, TEMP_MAX)
}

/// Tanner Helland's approximation, normalized so the brightest channel is 1.0.
/// Returns multipliers for red, green, blue in that order.
pub fn temperature_to_multipliers(kelvin: u16) -> [f64; 3] {
    let t = kelvin as f64 / 100.0;

    let (mut r, mut g, mut b) = if t <= 66.0 {
        // Avoid ln(0) at the low end. The specified domain starts at 2000 K.
        let red = 255.0_f64;
        let green = 99.470_802_586_1 * t.ln() - 161.119_568_166_1;
        let blue = if t <= 19.0 {
            0.0
        } else {
            138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
        };
        (red, green, blue)
    } else {
        let red = 329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2);
        let green = 288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2);
        (red, green, 255.0_f64)
    };

    r = (r / 255.0).clamp(0.0, 1.0);
    g = (g / 255.0).clamp(0.0, 1.0);
    b = (b / 255.0).clamp(0.0, 1.0);

    let brightest = r.max(g).max(b);
    if brightest <= 0.0 {
        return [1.0, 1.0, 1.0];
    }
    [r / brightest, g / brightest, b / brightest]
}

/// Build the 768-entry lookup table for a temperature. Values are
/// `round(i * 256 * multiplier)` clamped to the 16-bit range.
pub fn build_ramp(kelvin: u16) -> [u16; 768] {
    let multipliers = temperature_to_multipliers(kelvin);
    let mut ramp = [0u16; 768];
    for channel in 0..3 {
        for i in 0..256 {
            let value = (i as f64 * 256.0 * multipliers[channel]).round();
            ramp[channel * 256 + i] = value.clamp(0.0, 65535.0) as u16;
        }
    }
    ramp
}

/// The identity ramp. Note that the correct maximum is 255 * 256 = 65280.
pub fn linear_ramp() -> [u16; 768] {
    let mut ramp = [0u16; 768];
    for channel in 0..3 {
        for i in 0..256 {
            ramp[channel * 256 + i] = (i as u16) * 256;
        }
    }
    ramp
}

#[derive(Debug, Clone)]
pub struct GammaFailure {
    pub stage: &'static str,
    pub code: u32,
    pub message: String,
}

impl GammaFailure {
    fn new(stage: &'static str, code: u32, message: impl Into<String>) -> Self {
        Self {
            stage,
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for GammaFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} failed (Win32 error {}): {}",
            self.stage, self.code, self.message
        )
    }
}

#[derive(Debug, Clone)]
pub struct Readback {
    pub ramp: [u16; 768],
    pub max_delta: u16,
    pub channel_max_deltas: [u16; 3],
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_display_dc(device_name: &str) -> Result<HDC, GammaFailure> {
    let driver = wide("DISPLAY");
    let device = wide(device_name);
    let hdc = unsafe {
        CreateDCW(
            driver.as_ptr(),
            device.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if hdc.is_null() {
        return Err(GammaFailure::new(
            "CreateDC",
            unsafe { GetLastError() },
            format!("cannot open a DC for {device_name}"),
        ));
    }
    Ok(hdc)
}

/// Set `ramp` on the display and read it back. The returned `Readback` is the
/// ramp the driver reports after the write; callers decide what difference is
/// acceptable.
pub fn apply_ramp(device_name: &str, ramp: &[u16; 768]) -> Result<Readback, GammaFailure> {
    let hdc = open_display_dc(device_name)?;

    let set_ok = unsafe { SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const c_void) };
    if set_ok == 0 {
        let code = unsafe { GetLastError() };
        unsafe { DeleteDC(hdc) };
        return Err(GammaFailure::new(
            "SetDeviceGammaRamp",
            code,
            format!("display rejected the ramp for {device_name}"),
        ));
    }

    let mut actual = [0u16; 768];
    let get_ok = unsafe { GetDeviceGammaRamp(hdc, actual.as_mut_ptr() as *mut c_void) };
    let read_error = unsafe { GetLastError() };
    unsafe { DeleteDC(hdc) };

    if get_ok == 0 {
        return Err(GammaFailure::new(
            "GetDeviceGammaRamp",
            read_error,
            format!("display did not return a ramp for {device_name}"),
        ));
    }

    let channel_max_deltas = compare_channels(ramp, &actual);
    let max_delta = channel_max_deltas[0]
        .max(channel_max_deltas[1])
        .max(channel_max_deltas[2]);
    Ok(Readback {
        ramp: actual,
        max_delta,
        channel_max_deltas,
    })
}

/// Read the current ramp without changing it. Used by `--dump` and `--selftest`.
pub fn read_ramp(device_name: &str) -> Result<[u16; 768], GammaFailure> {
    let hdc = open_display_dc(device_name)?;
    let mut actual = [0u16; 768];
    let ok = unsafe { GetDeviceGammaRamp(hdc, actual.as_mut_ptr() as *mut c_void) };
    let code = unsafe { GetLastError() };
    unsafe { DeleteDC(hdc) };
    if ok == 0 {
        return Err(GammaFailure::new(
            "GetDeviceGammaRamp",
            code,
            format!("display did not return a ramp for {device_name}"),
        ));
    }
    Ok(actual)
}

pub fn compare_channels(expected: &[u16; 768], actual: &[u16; 768]) -> [u16; 3] {
    let mut deltas = [0u16; 3];
    for (channel, delta) in deltas.iter_mut().enumerate() {
        let mut max_delta = 0u16;
        for i in 0..256 {
            let index = channel * 256 + i;
            let value = expected[index].abs_diff(actual[index]);
            if value > max_delta {
                max_delta = value;
            }
        }
        *delta = max_delta;
    }
    deltas
}

pub fn max_delta_from_linear(ramp: &[u16; 768]) -> u16 {
    compare_channels(&linear_ramp(), ramp)
        .into_iter()
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_multipliers(kelvin: u16, expected: [f64; 3]) {
        let actual = temperature_to_multipliers(kelvin);
        for (a, e) in actual.iter().zip(expected.iter()) {
            assert!(
                (a - e).abs() < 0.000_001,
                "{kelvin} K: expected {:?}, got {:?}",
                expected,
                actual
            );
        }
    }

    #[test]
    fn matches_reference_multipliers() {
        assert_multipliers(2000, [1.0, 0.536_739, 0.054_526]);
        assert_multipliers(2700, [1.0, 0.653_804, 0.342_767]);
        assert_multipliers(4000, [1.0, 0.807_122, 0.651_299]);
        assert_multipliers(5500, [1.0, 0.931_345, 0.871_551]);
        assert_multipliers(6000, [1.0, 0.965_287, 0.928_783]);
        assert_multipliers(6500, [1.0, 0.996_510, 0.980_557]);
        assert_multipliers(8000, [0.867_508, 0.901_134, 1.0]);
    }

    #[test]
    fn linear_ramp_uses_256_step() {
        let ramp = linear_ramp();
        assert_eq!(ramp[0], 0);
        assert_eq!(ramp[1], 256);
        assert_eq!(ramp[255], 65280);
        assert_eq!(ramp[256], 0);
        assert_eq!(ramp[767], 65280);
    }

    #[test]
    fn six_thousand_kelvin_ramp_is_bounded_and_monotonic() {
        let ramp = build_ramp(6000);
        for channel in 0..3 {
            for i in 1..256 {
                assert!(ramp[channel * 256 + i] >= ramp[channel * 256 + i - 1]);
            }
        }
        assert_eq!(ramp[0], 0);
        assert_eq!(ramp[255], 65280);
        // Blue is the dimmest channel at 6000 K.
        assert!(ramp[2 * 256 + 255] < ramp[255]);
    }

    #[test]
    fn temperature_is_clamped_to_slider_domain() {
        assert_eq!(clamp_temperature(100), TEMP_MIN);
        assert_eq!(clamp_temperature(9000), TEMP_MAX);
        assert_eq!(clamp_temperature(6049), 6000);
        assert_eq!(clamp_temperature(6050), 6100);
    }

    #[test]
    fn ramps_never_exceed_the_linear_maximum() {
        // Multipliers are normalized to 1.0, so no channel may brighten past
        // the identity ramp's 255 * 256 = 65280.
        for kelvin in [TEMP_MIN, 2700, 6000, TEMP_MAX] {
            let ramp = build_ramp(kelvin);
            for value in ramp {
                assert!(value <= 65280, "{kelvin} K produced {value}");
            }
        }
    }
}
