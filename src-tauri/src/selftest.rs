//! `--selftest` and `--dump` implementations. Both run before Tauri starts.

use std::fs;
use std::time::Instant;

use crate::console::Console;
use crate::displays;
use crate::gamma::{self, GammaFailure, READBACK_TOLERANCE};
use crate::settings;

struct Output {
    console: Console,
    lines: Vec<String>,
}

impl Output {
    fn new() -> Self {
        Self {
            console: Console::attach(),
            lines: Vec::new(),
        }
    }

    fn line(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.console.line(&text);
        self.lines.push(text);
    }

    fn finish(mut self, filename: &str) {
        let path = settings::data_dir().join(filename);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::write(&path, format!("{}\r\n", self.lines.join("\r\n"))) {
            Ok(()) => self.line(format!("Output also written to {}", path.display())),
            Err(error) => self.line(format!("Could not write {}: {error}", path.display())),
        }
    }
}

fn percent(multiplier: f64) -> String {
    format!("{:.3}%", multiplier * 100.0)
}

fn samples(ramp: &[u16; 768], channel: usize, full: bool) -> Vec<u16> {
    let base = channel * 256;
    if full {
        (0..256).map(|i| ramp[base + i]).collect()
    } else {
        (0..=15)
            .map(|step| step * 16)
            .chain(std::iter::once(255))
            .map(|i| ramp[base + i])
            .collect()
    }
}

fn emit_ramp(out: &mut Output, title: &str, ramp: &[u16; 768], full: bool) {
    out.line(format!("    {title} (indices 0..255):"));
    for (channel, name) in ["R", "G", "B"].iter().enumerate() {
        let values = samples(ramp, channel, full)
            .into_iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        out.line(format!("      {name}: {values}"));
    }
}

fn sample_list(ramp: &[u16; 768], channel: usize) -> String {
    let base = channel * 256;
    let indices = [0usize, 64, 128, 192, 255];
    indices
        .iter()
        .map(|index| ramp[base + *index].to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn read_or_report(out: &mut Output, label: &str, device_name: &str) -> Option<[u16; 768]> {
    match gamma::read_ramp(device_name) {
        Ok(ramp) => Some(ramp),
        Err(error) => {
            out.line(format!("    before-ramp read failed for {label}: {error}"));
            None
        }
    }
}

pub fn run_selftest(keep_tinted: bool, full: bool) -> i32 {
    let mut out = Output::new();
    let mut failures = 0usize;

    out.line("WarmDisplay selftest");
    out.line("====================");

    let formula = gamma::temperature_to_multipliers(6000);
    let formula_ok = (formula[0] - 1.0).abs() < 1e-9
        && (formula[1] - 0.965_287).abs() < 1e-5
        && (formula[2] - 0.928_783).abs() < 1e-5;
    out.line(format!(
        "formula check @6000K: R {} G {} B {} -> {}",
        percent(formula[0]),
        percent(formula[1]),
        percent(formula[2]),
        if formula_ok { "PASS" } else { "FAIL" }
    ));
    if !formula_ok {
        failures += 1;
    }

    let active = displays::enumerate_active();
    out.line(format!("active displays: {}", active.len()));
    if active.is_empty() {
        out.line("No active displays were enumerated.");
        out.finish("selftest.txt");
        return 1;
    }

    let inactive = displays::enumerate_inactive();
    out.line(format!("skipped inactive devices: {}", inactive.len()));
    for skipped in &inactive {
        out.line(format!("  - {} ({})", skipped.device_name, skipped.label));
    }

    let target = gamma::build_ramp(6000);
    for (index, display) in active.iter().enumerate() {
        out.line("");
        out.line(format!(
            "[{}] {} | {}x{}",
            index + 1,
            display.label,
            display.width,
            display.height
        ));
        out.line(format!("    device: {}", display.device_name));
        out.line(format!("    key: {}", display.key));

        let before = read_or_report(&mut out, &display.label, &display.device_name);
        if let Some(ramp) = before {
            out.line(format!(
                "    before samples R [{}] G [{}] B [{}]; max delta from linear: {}",
                sample_list(&ramp, 0),
                sample_list(&ramp, 1),
                sample_list(&ramp, 2),
                gamma::max_delta_from_linear(&ramp)
            ));
            emit_ramp(&mut out, "before ramp", &ramp, full);
        } else {
            failures += 1;
        }

        let started = Instant::now();
        match gamma::apply_ramp(&display.device_name, &target) {
            Ok(readback) => {
                let elapsed = started.elapsed().as_millis();
                out.line(format!(
                    "    apply 6000K took {elapsed} ms; readback max delta R {} G {} B {} (tolerance {})",
                    readback.channel_max_deltas[0],
                    readback.channel_max_deltas[1],
                    readback.channel_max_deltas[2],
                    READBACK_TOLERANCE
                ));
                out.line(format!(
                    "    after samples R [{}] G [{}] B [{}]",
                    sample_list(&readback.ramp, 0),
                    sample_list(&readback.ramp, 1),
                    sample_list(&readback.ramp, 2)
                ));
                emit_ramp(&mut out, "after ramp", &readback.ramp, full);

                if readback.max_delta <= READBACK_TOLERANCE {
                    out.line("    warm apply: PASS");
                } else {
                    out.line(format!(
                        "    warm apply: FAIL (delta {} > {})",
                        readback.max_delta, READBACK_TOLERANCE
                    ));
                    failures += 1;
                }
            }
            Err(error) => {
                fail_gamma(&mut out, &display.label, &display.device_name, &error);
                failures += 1;
            }
        }

        let linear = gamma::linear_ramp();
        match gamma::apply_ramp(&display.device_name, &linear) {
            Ok(readback) => {
                let delta = gamma::compare_channels(&linear, &readback.ramp);
                let exact = delta == [0, 0, 0];
                out.line(format!(
                    "    linear restore: {} (max delta R {} G {} B {})",
                    if exact { "PASS" } else { "FAIL" },
                    delta[0],
                    delta[1],
                    delta[2]
                ));
                if !exact {
                    failures += 1;
                }
            }
            Err(error) => {
                fail_gamma(&mut out, &display.label, &display.device_name, &error);
                failures += 1;
            }
        }

        if keep_tinted {
            match gamma::apply_ramp(&display.device_name, &target) {
                Ok(readback) if readback.max_delta <= READBACK_TOLERANCE => {
                    out.line("    --keep: reapplied 6000K: PASS");
                }
                Ok(readback) => {
                    out.line(format!(
                        "    --keep: reapplied 6000K: FAIL (delta {})",
                        readback.max_delta
                    ));
                    failures += 1;
                }
                Err(error) => {
                    fail_gamma(&mut out, &display.label, &display.device_name, &error);
                    failures += 1;
                }
            }
        }
    }

    out.line("");
    out.line(format!(
        "summary: {} display(s), {} failure(s)",
        active.len(),
        failures
    ));
    out.line(format!(
        "final ramps: {}",
        if keep_tinted {
            "6000K left applied (--keep)"
        } else {
            "linear restored"
        }
    ));
    out.finish("selftest.txt");

    if failures == 0 {
        0
    } else {
        1
    }
}

fn fail_gamma(out: &mut Output, label: &str, device_name: &str, error: &GammaFailure) {
    out.line(format!("    {label} ({device_name}): {error}"));
}

pub fn run_dump(full: bool) -> i32 {
    let mut out = Output::new();
    let mut failures = 0usize;

    out.line("WarmDisplay ramp dump (read-only)");
    out.line("==================================");
    let active = displays::enumerate_active();
    out.line(format!("active displays: {}", active.len()));

    for (index, display) in active.iter().enumerate() {
        out.line("");
        out.line(format!(
            "[{}] {} | {}x{}",
            index + 1,
            display.label,
            display.width,
            display.height
        ));
        out.line(format!("    device: {}", display.device_name));
        match gamma::read_ramp(&display.device_name) {
            Ok(ramp) => {
                out.line(format!(
                    "    samples R [{}] G [{}] B [{}]; max delta from linear: {}",
                    sample_list(&ramp, 0),
                    sample_list(&ramp, 1),
                    sample_list(&ramp, 2),
                    gamma::max_delta_from_linear(&ramp)
                ));
                emit_ramp(&mut out, "current ramp", &ramp, full);
                if gamma::max_delta_from_linear(&ramp) == 0 {
                    out.line("    state: LINEAR");
                } else {
                    out.line("    state: NON-LINEAR");
                }
            }
            Err(error) => {
                fail_gamma(&mut out, &display.label, &display.device_name, &error);
                failures += 1;
            }
        }
    }

    out.finish("dump.txt");
    if failures == 0 {
        0
    } else {
        1
    }
}
