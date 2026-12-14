import { invoke } from "@tauri-apps/api/core";

export type RgbDto = { r: number; g: number; b: number };

export type DisplayDto = {
  key: string;
  label: string;
  deviceName: string;
  width: number;
  height: number;
  enabled: boolean;
  temperature: number;
};

export type FailureDto = {
  key: string;
  label: string;
  stage: string;
  code: number;
  detail: string;
};

export type AppStateDto = {
  temperature: number;
  paused: boolean;
  linear: boolean;
  preserveOnExit: boolean;
  autostart: boolean;
  autostartError: string | null;
  displays: DisplayDto[];
  activeCount: number;
  appliedCount: number;
  failures: FailureDto[];
  rgb: RgbDto;
  lastApplyMs: number;
};

export function getState(): Promise<AppStateDto> {
  return invoke("get_state");
}

export function setTemperature(temperature: number): Promise<AppStateDto> {
  return invoke("set_temperature", { temperature });
}

export function setDisplayEnabled(
  key: string,
  enabled: boolean,
): Promise<AppStateDto> {
  return invoke("set_display_enabled", { key, enabled });
}

export function applyToAll(): Promise<AppStateDto> {
  return invoke("apply_to_all");
}

export function setPaused(paused: boolean): Promise<AppStateDto> {
  return invoke("set_paused", { paused });
}

export function restoreDefaults(): Promise<AppStateDto> {
  return invoke("restore_defaults");
}

export function setPreserveOnExit(preserve: boolean): Promise<AppStateDto> {
  return invoke("set_preserve_on_exit", { preserve });
}

export function setAutostart(enabled: boolean): Promise<AppStateDto> {
  return invoke("set_autostart", { enabled });
}
