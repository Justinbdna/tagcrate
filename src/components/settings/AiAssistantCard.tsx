import { useEffect, useState } from "react";
import {
  AlertCircle,
  Check,
  Eye,
  EyeOff,
  HelpCircle,
  KeyRound,
  Loader2,
  PlugZap,
  Sparkles,
  Trash2,
} from "lucide-react";
import {
  aiDeleteApiKey,
  aiGetConfig,
  aiHasApiKey,
  aiSaveConfig,
  aiSetApiKey,
  aiTestConnection,
  isTauriEnvironment,
} from "../../services/tauriBridge";
import type {
  AiConfig,
  AiConnectionTestResult,
  AiProvider,
} from "../../types/track";

interface AiAssistantCardProps {
  storageBackend: string;
}

const PROVIDER_OPTIONS: ReadonlyArray<{
  id: AiProvider;
  label: string;
  defaultUrl: string;
  defaultModel: string;
  modelPlaceholder: string;
  hint: string;
  tooltip: string;
}> = [
  {
    id: "lm_studio",
    label: "LM Studio (Local)",
    defaultUrl: "http://127.0.0.1:1234/v1",
    defaultModel: "",
    modelPlaceholder: "Auto-détecté ou ID du modèle chargé…",
    hint: "100 % local et privé, sans clé API (serveur local LM Studio sur 127.0.0.1:1234).",
    tooltip:
      "Modèles exécutés localement sur votre machine (gratuit, 100 % privé, sans clé API).",
  },
  {
    id: "openai",
    label: "OpenAI",
    defaultUrl: "https://api.openai.com/v1",
    defaultModel: "gpt-4o-mini",
    modelPlaceholder: "ex. gpt-4o-mini",
    hint: "Utilise votre propre clé API OpenAI stockée dans le coffre-fort natif.",
    tooltip:
      "Accès direct aux modèles officiels OpenAI (GPT-4o mini, etc.) via votre clé API.",
  },
  {
    id: "openrouter",
    label: "OpenRouter",
    defaultUrl: "https://openrouter.ai/api/v1",
    defaultModel: "openai/gpt-4o-mini",
    modelPlaceholder: "ex. openai/gpt-4o-mini",
    hint: "Accès multi-modèles via votre clé OpenRouter stockée dans le coffre-fort natif.",
    tooltip:
      "Passerelle multi-modèles : 1 seule clé API pour utiliser Claude, Gemini, Llama, DeepSeek, GPT…",
  },
  {
    id: "custom_openai",
    label: "Compatible OpenAI",
    defaultUrl: "http://127.0.0.1:1234/v1",
    defaultModel: "",
    modelPlaceholder: "Identifiant du modèle…",
    hint: "Tout endpoint compatible OpenAI (/v1/models et /v1/chat/completions).",
    tooltip:
      "Tout autre serveur compatible avec l'API OpenAI (Ollama, Groq, Mistral API, serveur perso).",
  },
];

const CONTEXT_MAX_TOOLTIP =
  "Nombre maximal de pistes envoyées à l'IA en une fois. Plus c'est élevé, plus l'IA voit votre bibliothèque, mais plus c'est lent (100–250 conseillé en local).";

const CONTEXT_LIMIT_OPTIONS = [100, 250, 500] as const;

const DEFAULT_CONFIG: AiConfig = {
  provider: "lm_studio",
  baseUrl: "http://127.0.0.1:1234/v1",
  model: "",
  maxTracksContext: 250,
};

const frenchPlural = new Intl.PluralRules("fr-FR");

function formatModelCount(count: number): string {
  return `${count} ${frenchPlural.select(count) === "one" ? "modèle" : "modèles"}`;
}

function getProviderMeta(provider: AiProvider) {
  return (
    PROVIDER_OPTIONS.find((opt) => opt.id === provider) ?? PROVIDER_OPTIONS[0]
  );
}

export function AiAssistantCard({ storageBackend }: AiAssistantCardProps) {
  const [config, setConfig] = useState<AiConfig>(DEFAULT_CONFIG);
  const [hasApiKey, setHasApiKey] = useState(false);
  const [apiKeyDraft, setApiKeyDraft] = useState("");
  const [showApiKey, setShowApiKey] = useState(false);
  const [isLoading, setIsLoading] = useState(false);
  const [isSavingConfig, setIsSavingConfig] = useState(false);
  const [isSavingKey, setIsSavingKey] = useState(false);
  const [isTesting, setIsTesting] = useState(false);
  const [testResult, setTestResult] = useState<AiConnectionTestResult | null>(
    null,
  );
  const [detectedModels, setDetectedModels] = useState<string[]>([]);
  const [feedback, setFeedback] = useState<{
    kind: "success" | "error";
    text: string;
  } | null>(null);

  const isDesktop = isTauriEnvironment();
  const providerMeta = getProviderMeta(config.provider);
  const needsApiKey = config.provider !== "lm_studio";

  useEffect(() => {
    if (!isDesktop) return;
    let active = true;
    setIsLoading(true);

    aiGetConfig()
      .then(async (loaded) => {
        if (!active) return;
        const loadedMeta = getProviderMeta(loaded.provider);
        const hydrated =
          !loaded.model.trim() && loadedMeta.defaultModel
            ? { ...loaded, model: loadedMeta.defaultModel }
            : loaded;
        setConfig(hydrated);
        if (loaded.provider !== "lm_studio") {
          const exists = await aiHasApiKey(loaded.provider).catch(() => false);
          if (active) setHasApiKey(exists);
        } else {
          setHasApiKey(false);
        }
      })
      .catch(() => {
        // Keep default local config
      })
      .finally(() => {
        if (active) setIsLoading(false);
      });

    return () => {
      active = false;
    };
  }, [isDesktop]);

  const persistConfig = async (
    nextConfig: AiConfig,
    options?: { silent?: boolean },
  ): Promise<AiConfig | null> => {
    if (!isDesktop) {
      if (!options?.silent) {
        setFeedback({
          kind: "error",
          text: "La configuration de l'Assistant IA nécessite l'application desktop Tauri.",
        });
      }
      return null;
    }

    setIsSavingConfig(true);
    try {
      const saved = await aiSaveConfig(nextConfig);
      setConfig(saved);
      if (!options?.silent) {
        setFeedback({
          kind: "success",
          text: "Configuration de l'Assistant IA enregistrée.",
        });
      }
      return saved;
    } catch (err) {
      setFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Impossible d'enregistrer la configuration IA.",
      });
      return null;
    } finally {
      setIsSavingConfig(false);
    }
  };

  const handleSelectProvider = async (nextProvider: AiProvider) => {
    const nextMeta = getProviderMeta(nextProvider);
    const prevMeta = getProviderMeta(config.provider);
    const shouldReplaceUrl =
      !config.baseUrl.trim() || config.baseUrl.trim() === prevMeta.defaultUrl;
    const nextModel =
      nextProvider === config.provider
        ? config.model.trim() || nextMeta.defaultModel
        : nextMeta.defaultModel;
    const nextConfig: AiConfig = {
      ...config,
      provider: nextProvider,
      baseUrl: shouldReplaceUrl ? nextMeta.defaultUrl : config.baseUrl,
      model: nextModel,
    };

    setConfig(nextConfig);
    setApiKeyDraft("");
    setShowApiKey(false);
    setTestResult(null);
    setDetectedModels([]);
    setFeedback(null);

    if (isDesktop) {
      if (nextProvider !== "lm_studio") {
        const exists = await aiHasApiKey(nextProvider).catch(() => false);
        setHasApiKey(exists);
      } else {
        setHasApiKey(false);
      }
      await persistConfig(nextConfig, { silent: true });
    }
  };

  const handleSaveApiKey = async () => {
    if (!isDesktop || !needsApiKey || isSavingKey) return;
    const cleaned = apiKeyDraft.trim();
    if (!cleaned) return;
    setFeedback(null);
    setIsSavingKey(true);
    try {
      const stored = await aiSetApiKey(config.provider, cleaned);
      setHasApiKey(stored);
      setApiKeyDraft("");
      setShowApiKey(false);
      setFeedback({
        kind: "success",
        text: `Clé ${providerMeta.label} enregistrée dans ${storageBackend}.`,
      });
    } catch (err) {
      setFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Impossible d'enregistrer la clé API.",
      });
    } finally {
      setIsSavingKey(false);
    }
  };

  const handleDeleteApiKey = async () => {
    if (!isDesktop || !needsApiKey || isSavingKey) return;
    setFeedback(null);
    setIsSavingKey(true);
    try {
      const stored = await aiDeleteApiKey(config.provider);
      setHasApiKey(stored);
      setApiKeyDraft("");
      setTestResult(null);
      setFeedback({
        kind: "success",
        text: `Clé ${providerMeta.label} supprimée du coffre-fort système.`,
      });
    } catch (err) {
      setFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Impossible de supprimer la clé API.",
      });
    } finally {
      setIsSavingKey(false);
    }
  };

  const handleTestConnection = async () => {
    if (!isDesktop || isTesting) return;
    setFeedback(null);
    setIsTesting(true);
    try {
      const saved = await persistConfig(config, { silent: true });
      const targetConfig = saved ?? config;
      const result = await aiTestConnection(targetConfig);
      setTestResult(result);
      setDetectedModels(result.models);

      if (result.ok && result.models.length > 0 && !targetConfig.model.trim()) {
        const autoSelected: AiConfig = {
          ...targetConfig,
          model: result.models[0],
        };
        await persistConfig(autoSelected, { silent: true });
      }
    } catch (err) {
      setTestResult({
        ok: false,
        latencyMs: 0,
        models: [],
        message:
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Échec du test de connexion IA.",
      });
    } finally {
      setIsTesting(false);
    }
  };

  const statusBadgeText = testResult
    ? testResult.ok
      ? `Connecté · ${formatModelCount(testResult.models.length)}`
      : "Non joignable"
    : config.provider === "lm_studio"
      ? "Local (LM Studio)"
      : hasApiKey
        ? "Clé enregistrée"
        : "Clé requise";

  const statusBadgeClass = testResult
    ? testResult.ok
      ? "badge-success"
      : "badge-danger"
    : config.provider === "lm_studio"
      ? "badge-info"
      : hasApiKey
        ? "badge-success"
        : "badge-warning";

  return (
    <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2 text-[14px] font-semibold tracking-[-0.02em] text-primary">
            <Sparkles
              className="text-semantic-info h-4 w-4 shrink-0"
              strokeWidth={2}
            />
            <h3>Assistant IA (Local &amp; API)</h3>
          </div>
          <p className="mt-0.5 text-[11.5px] leading-snug text-secondary">
            Utilise votre IA directement dans TagCrate pour trier vos titres et
            créer des playlists.
          </p>
        </div>

        <span
          className={`numeric-tabular inline-flex items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${statusBadgeClass}`}
        >
          <span
            aria-hidden="true"
            className={`h-1.5 w-1.5 rounded-full ${
              testResult
                ? testResult.ok
                  ? "bg-emerald-400"
                  : "bg-rose-400"
                : config.provider === "lm_studio"
                  ? "bg-sky-400"
                  : hasApiKey
                    ? "bg-emerald-400"
                    : "bg-amber-400"
            }`}
          />
          <span>{statusBadgeText}</span>
        </span>
      </div>

      {/* Provider Selector */}
      <div className="mt-3 flex flex-col gap-1.5">
        <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
          Fournisseur
        </span>
        <div
          role="group"
          aria-label="Fournisseur Assistant IA"
          className="grid grid-cols-2 gap-1 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] p-1 sm:grid-cols-4"
        >
          {PROVIDER_OPTIONS.map((option, idx) => {
            const isSelected = config.provider === option.id;
            const tooltipId = `ai-provider-tooltip-${option.id}`;
            const tooltipAlignClass =
              idx === 0
                ? "left-0"
                : idx === PROVIDER_OPTIONS.length - 1
                  ? "right-0"
                  : "left-1/2 -translate-x-1/2";
            return (
              <div key={option.id} className="group relative flex">
                <button
                  type="button"
                  disabled={isLoading}
                  aria-describedby={tooltipId}
                  onClick={() => void handleSelectProvider(option.id)}
                  className={`w-full cursor-pointer whitespace-nowrap rounded-[8px] px-2.5 py-1.5 text-[12px] font-medium transition-all active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 ${
                    isSelected
                      ? "liquid-glass-active text-primary"
                      : "text-secondary hover:text-primary"
                  }`}
                >
                  {option.label}
                </button>
                <span
                  id={tooltipId}
                  role="tooltip"
                  className={`modal-surface-solid pointer-events-none absolute bottom-full z-40 mb-2 w-60 rounded-[12px] px-3 py-2 text-left text-[11px] font-normal leading-snug text-primary opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100 ${tooltipAlignClass}`}
                >
                  {option.tooltip}
                </span>
              </div>
            );
          })}
        </div>
        <p className="text-[11.5px] leading-relaxed text-secondary">
          {providerMeta.hint}
        </p>
      </div>

      {/* URL & Model Fields */}
      <div className="mt-3 grid gap-3 border-t border-[var(--content-divider)] pt-3 md:grid-cols-2">
        <div className="flex flex-col gap-1.5">
          <label
            htmlFor="ai-base-url-input"
            className="text-[11px] font-semibold uppercase tracking-wider text-muted"
          >
            URL du serveur
          </label>
          <input
            id="ai-base-url-input"
            type="url"
            value={config.baseUrl}
            onChange={(e) => {
              setConfig((prev) => ({ ...prev, baseUrl: e.target.value }));
              setTestResult(null);
            }}
            onBlur={() => void persistConfig(config, { silent: true })}
            placeholder={providerMeta.defaultUrl}
            autoComplete="off"
            spellCheck={false}
            className="w-full rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 font-mono text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
          />
        </div>

        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="ai-model-input"
              className="text-[11px] font-semibold uppercase tracking-wider text-muted"
            >
              Modèle
            </label>
            {detectedModels.length > 0 && (
              <span className="numeric-tabular text-[10.5px] font-medium text-secondary">
                {formatModelCount(detectedModels.length)} disponibles
              </span>
            )}
          </div>
          {detectedModels.length > 0 ? (
            <div className="flex items-center gap-1.5">
              <select
                id="ai-model-input"
                value={
                  detectedModels.includes(config.model) ? config.model : ""
                }
                onChange={(e) => {
                  const next = { ...config, model: e.target.value };
                  setConfig(next);
                  void persistConfig(next, { silent: true });
                }}
                className="min-w-0 flex-1 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 font-mono text-[12px] text-primary focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
              >
                <option value="">
                  {config.provider === "lm_studio"
                    ? "Auto-détection (premier modèle chargé)"
                    : "Sélectionner un modèle…"}
                </option>
                {detectedModels.map((modelId) => (
                  <option key={modelId} value={modelId}>
                    {modelId}
                  </option>
                ))}
              </select>
            </div>
          ) : (
            <input
              id="ai-model-input"
              type="text"
              value={config.model}
              onChange={(e) =>
                setConfig((prev) => ({ ...prev, model: e.target.value }))
              }
              onBlur={() => void persistConfig(config, { silent: true })}
              placeholder={providerMeta.modelPlaceholder}
              autoComplete="off"
              spellCheck={false}
              className="w-full rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 font-mono text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
            />
          )}
        </div>
      </div>

      {/* BYOK Secure API Key Block (hidden for LM Studio local) */}
      {needsApiKey && (
        <div className="mt-3 space-y-2 border-t border-[var(--content-divider)] pt-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label
              htmlFor="ai-api-key-input"
              className="flex items-center gap-1.5 text-[12px] font-semibold text-primary"
            >
              <KeyRound className="text-semantic-info h-3.5 w-3.5 shrink-0" />
              <span>Clé API {providerMeta.label}</span>
            </label>
            <span
              className={`inline-flex items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${
                hasApiKey
                  ? "badge-success"
                  : "border-[var(--content-border)] bg-[var(--content-bg)] text-muted"
              }`}
            >
              {hasApiKey ? "Clé enregistrée" : "Aucune clé"}
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <div className="relative min-w-[220px] flex-1">
              <input
                id="ai-api-key-input"
                type={showApiKey ? "text" : "password"}
                value={apiKeyDraft}
                onChange={(e) => setApiKeyDraft(e.target.value)}
                placeholder={
                  hasApiKey
                    ? "Saisir une nouvelle clé pour remplacer celle du coffre-fort…"
                    : "Coller votre clé API (stockée dans keyring)…"
                }
                autoComplete="off"
                spellCheck={false}
                className="w-full rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] py-2 pl-3 pr-9 font-mono text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
              />
              <button
                type="button"
                onClick={() => setShowApiKey((prev) => !prev)}
                aria-label={
                  showApiKey ? "Masquer la clé API" : "Afficher la clé API"
                }
                className="absolute right-2.5 top-1/2 -translate-y-1/2 cursor-pointer text-muted transition-colors hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                {showApiKey ? (
                  <EyeOff className="h-3.5 w-3.5" />
                ) : (
                  <Eye className="h-3.5 w-3.5" />
                )}
              </button>
            </div>

            <button
              type="button"
              disabled={!isDesktop || isSavingKey || !apiKeyDraft.trim()}
              onClick={() => void handleSaveApiKey()}
              className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
            >
              {isSavingKey ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
              )}
              <span>{hasApiKey ? "Remplacer" : "Enregistrer"}</span>
            </button>

            {hasApiKey && (
              <button
                type="button"
                disabled={!isDesktop || isSavingKey}
                onClick={() => void handleDeleteApiKey()}
                className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-2 text-[12px] font-medium text-secondary transition-colors hover:text-rose-400 active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>Supprimer</span>
              </button>
            )}
          </div>

          <p className="text-[11px] leading-relaxed text-muted">
            Stockée exclusivement dans{" "}
            <strong className="font-medium text-secondary">
              {storageBackend}
            </strong>{" "}
            (jamais écrite dans <code className="text-secondary">ai_config.json</code>{" "}
            ni dans le navigateur).
          </p>
        </div>
      )}

      {/* Actions Row: Context cap + Test Connection + Save */}
      <div className="mt-3 flex flex-wrap items-center justify-between gap-2.5 border-t border-[var(--content-divider)] pt-3">
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={!isDesktop || isTesting}
            onClick={() => void handleTestConnection()}
            className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
          >
            {isTesting ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <PlugZap className="h-3.5 w-3.5" strokeWidth={2} />
            )}
            <span>
              {isTesting ? "Test en cours…" : "Tester la connexion"}
            </span>
          </button>

          <button
            type="button"
            disabled={!isDesktop || isSavingConfig}
            onClick={() => void persistConfig(config)}
            className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[12px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
          >
            {isSavingConfig ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Check className="h-3.5 w-3.5 text-sky-400" strokeWidth={2.1} />
            )}
            <span>Enregistrer</span>
          </button>
        </div>

        <div className="group relative flex items-center gap-2">
          <span
            tabIndex={0}
            aria-describedby="ai-context-max-tooltip"
            className="inline-flex cursor-help items-center gap-1 rounded-[6px] text-[11px] font-medium text-muted transition-colors hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
          >
            <span>Contexte max</span>
            <HelpCircle className="h-3.5 w-3.5 shrink-0 opacity-75" />
          </span>
          <div
            role="group"
            aria-label="Nombre maximal de pistes envoyées à l'IA"
            aria-describedby="ai-context-max-tooltip"
            className="flex items-center gap-0.5 rounded-[10px] border border-[var(--content-border)] bg-[var(--content-bg)] p-0.5"
          >
            {CONTEXT_LIMIT_OPTIONS.map((limit) => {
              const active = config.maxTracksContext === limit;
              return (
                <button
                  key={limit}
                  type="button"
                  onClick={() => {
                    const next = { ...config, maxTracksContext: limit };
                    setConfig(next);
                    void persistConfig(next, { silent: true });
                  }}
                  className={`numeric-tabular cursor-pointer whitespace-nowrap rounded-[7px] px-2 py-1 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 ${
                    active
                      ? "liquid-glass-active text-primary"
                      : "text-secondary hover:text-primary"
                  }`}
                >
                  {limit}
                </button>
              );
            })}
          </div>
          <span
            id="ai-context-max-tooltip"
            role="tooltip"
            className="modal-surface-solid pointer-events-none absolute bottom-full right-0 z-40 mb-2 w-72 rounded-[12px] px-3 py-2 text-left text-[11px] font-normal leading-snug text-primary opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100"
          >
            {CONTEXT_MAX_TOOLTIP}
          </span>
        </div>
      </div>

      {/* Connection Test Feedback */}
      {testResult && (
        <div
          className={`mt-3 flex items-start gap-2 rounded-[12px] border px-3 py-2 text-[12px] leading-snug ${
            testResult.ok ? "badge-success" : "badge-danger"
          }`}
        >
          {testResult.ok ? (
            <Check className="mt-0.5 h-3.5 w-3.5 shrink-0" strokeWidth={2.2} />
          ) : (
            <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
          )}
          <div className="min-w-0 flex-1">
            <p className="numeric-tabular">{testResult.message}</p>
          </div>
        </div>
      )}

      {/* Save / Key Feedback */}
      {feedback && (
        <div
          className={`mt-2.5 flex items-center gap-2 rounded-[12px] border px-3 py-2 text-[12px] ${
            feedback.kind === "success" ? "badge-success" : "badge-danger"
          }`}
        >
          {feedback.kind === "success" ? (
            <Check className="h-3.5 w-3.5 shrink-0" strokeWidth={2.2} />
          ) : (
            <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          )}
          <span>{feedback.text}</span>
        </div>
      )}

      <p className="mt-3 text-[11px] leading-relaxed text-muted">
        TagCrate guide le modèle sur votre index bibliothèque vérifié (IDs
        stricts) et demande toujours votre validation avant de créer une
        playlist.
      </p>
    </div>
  );
}
