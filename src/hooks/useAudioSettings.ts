import { useCallback, useSyncExternalStore } from "react";
import {
  audioSettingsStore,
  type AudioSettings,
} from "../utils/audioSettings";

export interface UseAudioSettingsResult extends AudioSettings {
  setVolume: (volume: number) => void;
  setMuted: (muted: boolean) => void;
  toggleMuted: () => void;
}

/**
 * Hook global synchronisé pour le volume et le mute de la pré-écoute.
 * Partagé entre tous les lecteurs (`LocalAudioPlayer`) et `SettingsView`.
 */
export function useAudioSettings(): UseAudioSettingsResult {
  const settings = useSyncExternalStore(
    audioSettingsStore.subscribe,
    audioSettingsStore.getSnapshot,
    audioSettingsStore.getSnapshot,
  );

  const setVolume = useCallback((volume: number) => {
    audioSettingsStore.setVolume(volume);
  }, []);

  const setMuted = useCallback((muted: boolean) => {
    audioSettingsStore.setMuted(muted);
  }, []);

  const toggleMuted = useCallback(() => {
    audioSettingsStore.toggleMuted();
  }, []);

  return {
    volume: settings.volume,
    muted: settings.muted,
    setVolume,
    setMuted,
    toggleMuted,
  };
}
