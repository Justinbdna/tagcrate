import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  AUDIO_SETTINGS_STORAGE_KEY,
  DEFAULT_PRELISTEN_VOLUME,
  applyAudioMutedChange,
  applyAudioVolumeChange,
  clampAudioVolume,
  createAudioSettingsStore,
  formatAudioVolumeLabel,
  getAudioVolumeIconLevel,
  getEffectiveAudioVolume,
  loadAudioSettings,
  saveAudioSettings,
  type KeyValueStorage,
} from "../src/utils/audioSettings.ts";

class MemoryStorage implements KeyValueStorage {
  private map = new Map<string, string>();
  getItem(key: string): string | null {
    return this.map.has(key) ? (this.map.get(key) ?? null) : null;
  }
  setItem(key: string, value: string): void {
    this.map.set(key, value);
  }
}

describe("audioSettings", () => {
  it("clamps volume strictly into [0, 1] and defaults invalid values to 0.65", () => {
    assert.equal(DEFAULT_PRELISTEN_VOLUME, 0.65);
    assert.equal(clampAudioVolume(-0.4), 0);
    assert.equal(clampAudioVolume(0), 0);
    assert.equal(clampAudioVolume(0.654), 0.65);
    assert.equal(clampAudioVolume(1), 1);
    assert.equal(clampAudioVolume(1.8), 1);
    assert.equal(clampAudioVolume(Number.NaN), 0.65);
    assert.equal(clampAudioVolume(Number.POSITIVE_INFINITY), 0.65);
  });

  it("auto-unmutes when raising volume above 0 while muted (macOS behavior)", () => {
    const mutedState = { volume: 0.4, muted: true };
    const raised = applyAudioVolumeChange(mutedState, 0.72);
    assert.deepEqual(raised, { volume: 0.72, muted: false });

    const keptZero = applyAudioVolumeChange(mutedState, 0);
    assert.deepEqual(keptZero, { volume: 0, muted: true });
  });

  it("preserves volume on mute and restores default 0.65 when unmuting from 0", () => {
    const initial = { volume: 0.8, muted: false };
    const muted = applyAudioMutedChange(initial, true);
    assert.deepEqual(muted, { volume: 0.8, muted: true });

    const unmuted = applyAudioMutedChange(muted, false);
    assert.deepEqual(unmuted, { volume: 0.8, muted: false });

    const zeroMuted = { volume: 0, muted: true };
    const restored = applyAudioMutedChange(zeroMuted, false);
    assert.deepEqual(restored, { volume: 0.65, muted: false });
  });

  it("persists and reloads valid settings and handles corrupted storage gracefully", () => {
    const storage = new MemoryStorage();
    assert.deepEqual(loadAudioSettings(storage), { volume: 0.65, muted: false });

    saveAudioSettings({ volume: 0.42, muted: true }, storage);
    assert.deepEqual(loadAudioSettings(storage), { volume: 0.42, muted: true });

    storage.setItem(AUDIO_SETTINGS_STORAGE_KEY, "{not-valid-json");
    assert.deepEqual(loadAudioSettings(storage), { volume: 0.65, muted: false });

    storage.setItem(
      AUDIO_SETTINGS_STORAGE_KEY,
      JSON.stringify({ volume: 4.2, muted: "yes" }),
    );
    assert.deepEqual(loadAudioSettings(storage), { volume: 1, muted: false });
  });

  it("notifies subscribed listeners in real time and persists via store", () => {
    const storage = new MemoryStorage();
    const store = createAudioSettingsStore(storage);
    const snapshots: Array<{ volume: number; muted: boolean }> = [];

    const unsubscribe = store.subscribe(() => {
      snapshots.push(store.getSnapshot());
    });

    assert.deepEqual(store.getSnapshot(), { volume: 0.65, muted: false });

    store.toggleMuted();
    assert.deepEqual(store.getSnapshot(), { volume: 0.65, muted: true });

    store.setVolume(0.35);
    assert.deepEqual(store.getSnapshot(), { volume: 0.35, muted: false });

    store.setVolume(0);
    assert.deepEqual(store.getSnapshot(), { volume: 0, muted: false });

    // Toggling mute when volume is 0 restores audible default 0.65
    store.toggleMuted();
    assert.deepEqual(store.getSnapshot(), { volume: 0.65, muted: false });

    unsubscribe();
    assert.equal(snapshots.length, 4);
    assert.deepEqual(loadAudioSettings(storage), { volume: 0.65, muted: false });
  });

  it("computes effective volume, icon level and tabular label", () => {
    assert.equal(getEffectiveAudioVolume({ volume: 0.65, muted: false }), 0.65);
    assert.equal(getEffectiveAudioVolume({ volume: 0.65, muted: true }), 0);

    assert.equal(getAudioVolumeIconLevel({ volume: 0.65, muted: true }), "mute");
    assert.equal(getAudioVolumeIconLevel({ volume: 0, muted: false }), "mute");
    assert.equal(getAudioVolumeIconLevel({ volume: 0.3, muted: false }), "low");
    assert.equal(getAudioVolumeIconLevel({ volume: 0.5, muted: false }), "low");
    assert.equal(getAudioVolumeIconLevel({ volume: 0.65, muted: false }), "high");

    assert.equal(formatAudioVolumeLabel({ volume: 0.65, muted: false }), "65 %");
    assert.equal(formatAudioVolumeLabel({ volume: 0.65, muted: true }), "Coupé");
    assert.equal(formatAudioVolumeLabel({ volume: 0, muted: false }), "Coupé");
  });
});
