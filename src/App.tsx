import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as api from "./lib/api";
import type { AppStateDto, DisplayDto } from "./lib/api";
import {
  PRESETS,
  TEMP_MAX,
  TEMP_MIN,
  TEMP_STEP,
  formatRgbLabel,
  temperatureToRgb,
} from "./lib/temperature";
import type { RgbMultipliers } from "./lib/temperature";
import styles from "./App.module.css";

function statusText(state: AppStateDto): string {
  if (state.paused) {
    return "已暂停，所有显示器已恢复线性";
  }
  if (state.linear) {
    return "原色（线性）";
  }
  if (state.activeCount === 0) {
    return "未检测到活动显示器";
  }
  return `已应用到 ${state.appliedCount} 台显示器，${state.temperature}K`;
}

function failureText(state: AppStateDto): string {
  const parts = state.failures.map((failure) => {
    const code = failure.code === 0 ? "" : `（错误 ${failure.code}）`;
    return `${failure.label} 应用失败：${failure.stage}${code}`;
  });
  if (state.autostartError) {
    parts.push(`开机启动设置失败：${state.autostartError}`);
  }
  return parts.join("；");
}

function displayMeta(display: DisplayDto): string {
  const resolution = `${display.width}×${display.height}`;
  return display.enabled ? `${resolution} · ${display.temperature}K` : `${resolution} · 已关闭`;
}

export default function App() {
  const [state, setState] = useState<AppStateDto | null>(null);
  const [localTemp, setLocalTemp] = useState(TEMP_MIN);
  const [error, setError] = useState<string | null>(null);
  const dragging = useRef(false);
  const applyTimer = useRef<number | null>(null);
  const pendingTemp = useRef<number | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    api
      .getState()
      .then((next) => {
        if (disposed) {
          return;
        }
        setState(next);
        setLocalTemp(next.temperature);
      })
      .catch((reason) => {
        if (!disposed) {
          setError(String(reason));
        }
      });

    listen<AppStateDto>("state-changed", (event) => {
      if (disposed) {
        return;
      }
      setState(event.payload);
      if (!dragging.current) {
        setLocalTemp(event.payload.temperature);
      }
    }).then((dispose) => {
      if (disposed) {
        dispose();
      } else {
        unlisten = dispose;
      }
    });

    return () => {
      disposed = true;
      unlisten?.();
      if (applyTimer.current !== null) {
        window.clearTimeout(applyTimer.current);
      }
    };
  }, []);

  const cancelPendingApply = useCallback(() => {
    if (applyTimer.current !== null) {
      window.clearTimeout(applyTimer.current);
      applyTimer.current = null;
    }
    pendingTemp.current = null;
  }, []);

  const run = useCallback(
    async (action: () => Promise<AppStateDto>) => {
      // A queued slider write must not overwrite this explicit action.
      cancelPendingApply();
      try {
        const next = await action();
        setState(next);
        if (!dragging.current) {
          setLocalTemp(next.temperature);
        }
        setError(null);
      } catch (reason) {
        setError(String(reason));
      }
    },
    [cancelPendingApply],
  );

  const scheduleApply = useCallback((value: number) => {
    pendingTemp.current = value;
    if (applyTimer.current !== null) {
      return;
    }
    applyTimer.current = window.setTimeout(() => {
      applyTimer.current = null;
      const next = pendingTemp.current;
      pendingTemp.current = null;
      if (next === null) {
        return;
      }
      api
        .setTemperature(next)
        .then(setState)
        .catch((reason) => setError(String(reason)));
    }, 40);
  }, []);

  const releaseSlider = useCallback(() => {
    dragging.current = false;
  }, []);

  if (!state) {
    return (
      <div className={styles.app}>
        <div className={styles.loading}>{error ?? "正在读取显示器信息…"}</div>
      </div>
    );
  }

  // Paused and "restore defaults" both put the hardware on the identity ramp,
  // so the label should report 100% rather than the 6500 K approximation.
  const rgb: RgbMultipliers =
    state.paused || state.linear ? [1, 1, 1] : temperatureToRgb(localTemp);
  const failures = failureText(state);

  return (
    <div className={styles.app}>
      <header className={styles.header}>
        <span className={styles.brand}>WarmDisplay</span>
        <span className={styles.status} title={statusText(state)}>
          {statusText(state)}
        </span>
      </header>

      <section className={styles.temperature}>
        <div className={styles.tempRow}>
          <span className={styles.tempValue}>{localTemp}</span>
          <span className={styles.tempUnit}>K</span>
        </div>
        <input
          className={styles.slider}
          type="range"
          min={TEMP_MIN}
          max={TEMP_MAX}
          step={TEMP_STEP}
          value={localTemp}
          aria-label="色温"
          onPointerDown={() => {
            dragging.current = true;
          }}
          onChange={(event) => {
            // React maps range change to the continuous input event, so this
            // fires while dragging; the timer keeps IPC at ~25 calls/second.
            const value = Number(event.currentTarget.value);
            dragging.current = true;
            setLocalTemp(value);
            scheduleApply(value);
          }}
          onPointerUp={releaseSlider}
          onPointerCancel={releaseSlider}
          onKeyUp={releaseSlider}
          onBlur={releaseSlider}
        />
        <div className={styles.rgb}>{formatRgbLabel(rgb)}</div>
        <div className={styles.presets}>
          {PRESETS.map((preset) => (
            <button
              key={preset.kelvin}
              className={
                localTemp === preset.kelvin
                  ? `${styles.preset} ${styles.presetActive}`
                  : styles.preset
              }
              onClick={() => {
                dragging.current = false;
                setLocalTemp(preset.kelvin);
                void run(() => api.setTemperature(preset.kelvin));
              }}
            >
              {preset.kelvin}K {preset.label}
            </button>
          ))}
        </div>
      </section>

      <section className={styles.displays}>
        <div className={styles.sectionHeader}>
          <h2>显示器</h2>
          <button
            className={styles.linkButton}
            onClick={() => void run(api.applyToAll)}
          >
            应用到全部
          </button>
        </div>
        <ul className={styles.displayList}>
          {state.displays.map((display) => {
            const failed = state.failures.some(
              (failure) => failure.key === display.key,
            );
            return (
              <li key={display.key} className={styles.displayRow}>
                <label className={styles.displayMain}>
                  <input
                    type="checkbox"
                    checked={display.enabled}
                    onChange={() =>
                      void run(() =>
                        api.setDisplayEnabled(display.key, !display.enabled),
                      )
                    }
                  />
                  <span className={styles.displayText}>
                    <span className={styles.displayName} title={display.deviceName}>
                      {display.label}
                      {failed ? <span className={styles.warning}> ⚠</span> : null}
                    </span>
                    <span className={styles.displayMeta}>{displayMeta(display)}</span>
                  </span>
                </label>
              </li>
            );
          })}
          {state.displays.length === 0 ? (
            <li className={styles.empty}>没有可用的活动显示器</li>
          ) : null}
        </ul>
      </section>

      <footer className={styles.footer}>
        <div className={styles.toggles}>
          <label>
            <input
              type="checkbox"
              checked={state.autostart}
              onChange={() => void run(() => api.setAutostart(!state.autostart))}
            />
            开机启动
          </label>
          <label>
            <input
              type="checkbox"
              checked={state.preserveOnExit}
              onChange={() =>
                void run(() => api.setPreserveOnExit(!state.preserveOnExit))
              }
            />
            退出时保留
          </label>
        </div>
        <div className={styles.actions}>
          <button onClick={() => void run(api.restoreDefaults)}>恢复默认</button>
          <button
            className={styles.primary}
            onClick={() => void run(() => api.setPaused(!state.paused))}
          >
            {state.paused ? "恢复" : "暂停"}
          </button>
        </div>
      </footer>

      <div
        className={failures || error ? `${styles.statusbar} ${styles.statusbarError}` : styles.statusbar}
        role="status"
        aria-live="polite"
        title={failures || error || "就绪"}
      >
        {error ?? (failures || "就绪")}
      </div>
    </div>
  );
}
