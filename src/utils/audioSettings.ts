export interface AudioSettings {
  /** Volume de pré-écoute compris entre 0 et 1 (défaut confortable : 0.65). */
  volume: number;
  /** True lorsque la pré-écoute est coupée. */
  muted: boolean;
}

export interface KeyValueStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const AUDIO_SETTINGS_STORAGE_KEY = "tagcrate_audio_settings";
export const DEFAULT_PRELISTEN_VOLUME = 0.65;
export const DEFAULT_AUDIO_SETTINGS: Readonly<AudioSettings> = Object.freeze({
  volume: DEFAULT_PRELISTEN_VOLUME,
  muted: false,
});

/**
 * Contraint un volume entre 0 et 1 (arrondi au centième pour éviter les dérives flottantes).
 * Retourne le volume par défaut (0.65) si la valeur n'est pas finie.
 */
export function clampAudioVolume(value: number): number {
  if (!Number.isFinite(value)) {
    return DEFAULT_PRELISTEN_VOLUME;
  }
  const clamped = Math.max(0, Math.min(1, value));
  return Math.round(clamped * 100) / 100;
}

/**
 * Applique un changement de volume :
 * - clamp strict dans [0, 1]
 * - si le volume passe au-dessus de 0 alors que `muted` est actif, réactive automatiquement le son (comportement macOS).
 */
export function applyAudioVolumeChange(
  current: AudioSettings,
  nextVolume: number,
): AudioSettings {
  const volume = clampAudioVolume(nextVolume);
  const muted = volume > 0 && current.muted ? false : current.muted;
  if (volume === current.volume && muted === current.muted) {
    return current;
  }
  return { volume, muted };
}

/**
 * Applique un changement d'état muet :
 * - en coupant le son, conserve `volume` pour restaurer le niveau exact au réveil
 * - en réactivant le son alors que `volume === 0`, restaure le niveau par défaut (0.65).
 */
export function applyAudioMutedChange(
  current: AudioSettings,
  nextMuted: boolean,
): AudioSettings {
  const muted = Boolean(nextMuted);
  const volume =
    !muted && current.volume <= 0 ? DEFAULT_PRELISTEN_VOLUME : current.volume;
  if (volume === current.volume && muted === current.muted) {
    return current;
  }
  return { volume, muted };
}

/** Retourne le niveau audio effectif (0 si coupé, sinon volume). */
export function getEffectiveAudioVolume(settings: AudioSettings): number {
  return settings.muted ? 0 : clampAudioVolume(settings.volume);
}

/** Retourne le niveau visuel pour l'icône (`mute` | `low` | `high`). */
export function getAudioVolumeIconLevel(
  settings: AudioSettings,
): "mute" | "low" | "high" {
  const effective = getEffectiveAudioVolume(settings);
  if (effective <= 0) return "mute";
  if (effective <= 0.5) return "low";
  return "high";
}

/** Formate le volume pour l'affichage discret tabulaire (`65 %` / `Coupé` ou `65%` / `Muted`). */
export function formatAudioVolumeLabel(
  settings: AudioSettings,
  mutedLabel = "Coupé",
  percentSeparator = " ",
): string {
  const effective = getEffectiveAudioVolume(settings);
  if (effective <= 0) return mutedLabel;
  return `${Math.round(effective * 100)}${percentSeparator}%`;
}

/** Lit et valide les préférences audio depuis un storage donné. */
export function loadAudioSettings(storage?: KeyValueStorage | null): AudioSettings {
  if (!storage) {
    return { ...DEFAULT_AUDIO_SETTINGS };
  }
  try {
    const raw = storage.getItem(AUDIO_SETTINGS_STORAGE_KEY);
    if (!raw) {
      return { ...DEFAULT_AUDIO_SETTINGS };
    }
    const parsed = JSON.parse(raw) as Partial<AudioSettings> | null;
    if (!parsed || typeof parsed !== "object") {
      return { ...DEFAULT_AUDIO_SETTINGS };
    }
    const volume =
      typeof parsed.volume === "number"
        ? clampAudioVolume(parsed.volume)
        : DEFAULT_PRELISTEN_VOLUME;
    const muted = typeof parsed.muted === "boolean" ? parsed.muted : false;
    return { volume, muted };
  } catch {
    return { ...DEFAULT_AUDIO_SETTINGS };
  }
}

/** Persiste les préférences audio dans un storage donné (tolère les erreurs de quota). */
export function saveAudioSettings(
  settings: AudioSettings,
  storage?: KeyValueStorage | null,
): void {
  if (!storage) return;
  try {
    const payload: AudioSettings = {
      volume: clampAudioVolume(settings.volume),
      muted: Boolean(settings.muted),
    };
    storage.setItem(AUDIO_SETTINGS_STORAGE_KEY, JSON.stringify(payload));
  } catch {
    // Ignore storage quota / private mode errors
  }
}

type AudioSettingsListener = () => void;

export interface AudioSettingsStore {
  getSnapshot: () => AudioSettings;
  subscribe: (listener: AudioSettingsListener) => () => void;
  setVolume: (volume: number) => void;
  setMuted: (muted: boolean) => void;
  toggleMuted: () => void;
  reloadFromStorage: () => void;
}

/**
 * Crée un store réactif synchronisant tous les lecteurs de pré-écoute
 * et la vue Paramètres en temps réel.
 */
export function createAudioSettingsStore(
  storage?: KeyValueStorage | null,
): AudioSettingsStore {
  let state: AudioSettings = loadAudioSettings(storage);
  const listeners = new Set<AudioSettingsListener>();

  const emit = () => {
    for (const listener of listeners) {
      listener();
    }
  };

  const commit = (next: AudioSettings) => {
    if (next === state) return;
    if (next.volume === state.volume && next.muted === state.muted) return;
    state = next;
    saveAudioSettings(state, storage);
    emit();
  };

  return {
    getSnapshot: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    setVolume: (nextVolume) => {
      commit(applyAudioVolumeChange(state, nextVolume));
    },
    setMuted: (nextMuted) => {
      commit(applyAudioMutedChange(state, nextMuted));
    },
    toggleMuted: () => {
      const isEffectivelyMuted = state.muted || state.volume <= 0;
      commit(applyAudioMutedChange(state, !isEffectivelyMuted));
    },
    reloadFromStorage: () => {
      const loaded = loadAudioSettings(storage);
      if (loaded.volume !== state.volume || loaded.muted !== state.muted) {
        state = loaded;
        emit();
      }
    },
  };
}

function getBrowserLocalStorage(): KeyValueStorage | null {
  try {
    if (typeof window !== "undefined" && window.localStorage) {
      return window.localStorage;
    }
  } catch {
    // Unavailable
  }
  return null;
}

export const audioSettingsStore: AudioSettingsStore = createAudioSettingsStore(
  getBrowserLocalStorage(),
);

if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
  window.addEventListener("storage", (event) => {
    if (event.key === AUDIO_SETTINGS_STORAGE_KEY) {
      audioSettingsStore.reloadFromStorage();
    }
  });
}
