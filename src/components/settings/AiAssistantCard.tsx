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
import { useI18n, useOnLanguageChange } from "../../hooks/useI18n";
import { localizeBackendMessage } from "../../i18n";
import type { TranslationKey } from "../../i18n";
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
  labelKey?: TranslationKey;
  staticLabel?: string;
  defaultUrl: string;
  defaultModel: string;
  modelPlaceholderKey: TranslationKey;
  hintKey: TranslationKey;
  tooltipKey: TranslationKey;
}> = [
  {
    id: "lm_studio",
    labelKey: "aiCard.provider.lmStudio",
    defaultUrl: "http://127.0.0.1:1234/v1",
    defaultModel: "",
    modelPlaceholderKey: "aiCard.provider.lmStudioModelPlaceholder",
    hintKey: "aiCard.provider.lmStudioHint",
    tooltipKey: "aiCard.provider.lmStudioTooltip",
  },
  {
    id: "openai",
    staticLabel: "OpenAI",
    defaultUrl: "https://api.openai.com/v1",
    defaultModel: "gpt-4o-mini",
    modelPlaceholderKey: "aiCard.provider.openaiModelPlaceholder",
    hintKey: "aiCard.provider.openaiHint",
    tooltipKey: "aiCard.provider.openaiTooltip",
  },
  {
    id: "openrouter",
    staticLabel: "OpenRouter",
    defaultUrl: "https://openrouter.ai/api/v1",
    defaultModel: "openai/gpt-4o-mini",
    modelPlaceholderKey: "aiCard.provider.openrouterModelPlaceholder",
    hintKey: "aiCard.provider.openrouterHint",
    tooltipKey: "aiCard.provider.openrouterTooltip",
  },
  {
    id: "custom_openai",
    labelKey: "aiCard.provider.customOpenai",
    defaultUrl: "http://127.0.0.1:1234/v1",
    defaultModel: "",
    modelPlaceholderKey: "aiCard.provider.customModelPlaceholder",
    hintKey: "aiCard.provider.customHint",
    tooltipKey: "aiCard.provider.customTooltip",
  },
];

const CONTEXT_LIMIT_OPTIONS = [100, 250, 500] as const;

const DEFAULT_CONFIG: AiConfig = {
  provider: "lm_studio",
  baseUrl: "http://127.0.0.1:1234/v1",
  model: "",
  maxTracksContext: 250,
};

function getProviderMeta(provider: AiProvider) {
  return (
    PROVIDER_OPTIONS.find((opt) => opt.id === provider) ?? PROVIDER_OPTIONS[0]
  );
}

export function AiAssistantCard({ storageBackend }: AiAssistantCardProps) {
  const { t, tp, language } = useI18n();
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
  useOnLanguageChange(() => setFeedback(null));
  const providerMeta = getProviderMeta(config.provider);
  const providerLabel = providerMeta.labelKey
    ? t(providerMeta.labelKey)
    : (providerMeta.staticLabel ?? "");
  const needsApiKey = config.provider !== "lm_studio";
  const formatModelCount = (count: number) =>
    tp("aiCard.modelCount.one", "aiCard.modelCount.other", count);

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
          text: t("aiCard.desktopOnly"),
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
          text: t("aiCard.configSaved"),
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
              : t("aiCard.configSaveError"),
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
        text: t("aiCard.keySaved", {
          provider: providerLabel,
          backend: storageBackend,
        }),
      });
    } catch (err) {
      setFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : t("aiCard.keySaveError"),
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
        text: t("aiCard.keyDeleted", { provider: providerLabel }),
      });
    } catch (err) {
      setFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : t("aiCard.keyDeleteError"),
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
              : t("aiCard.testFailed"),
      });
    } finally {
      setIsTesting(false);
    }
  };

  const statusBadgeText = testResult
    ? testResult.ok
      ? t("aiCard.statusConnected", {
          models: formatModelCount(testResult.models.length),
        })
      : t("aiCard.statusUnreachable")
    : config.provider === "lm_studio"
      ? t("aiCard.statusLocal")
      : hasApiKey
        ? t("aiCard.statusKeySaved")
        : t("aiCard.statusKeyRequired");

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
            <h3>{t("aiCard.title")}</h3>
          </div>
          <p className="mt-0.5 text-[11.5px] leading-snug text-secondary">
            {t("aiCard.subtitle")}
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
          {t("aiCard.providerLabel")}
        </span>
        <div
          role="group"
          aria-label={t("aiCard.providerAria")}
          className="grid grid-cols-2 gap-1 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] p-1 sm:grid-cols-4"
        >
          {PROVIDER_OPTIONS.map((option, idx) => {
            const isSelected = config.provider === option.id;
            const optionLabel = option.labelKey
              ? t(option.labelKey)
              : (option.staticLabel ?? "");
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
                  {optionLabel}
                </button>
                <span
                  id={tooltipId}
                  role="tooltip"
                  className={`modal-surface-solid pointer-events-none absolute bottom-full z-40 mb-2 w-60 rounded-[12px] px-3 py-2 text-left text-[11px] font-normal leading-snug text-primary opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100 ${tooltipAlignClass}`}
                >
                  {t(option.tooltipKey)}
                </span>
              </div>
            );
          })}
        </div>
        <p className="text-[11.5px] leading-relaxed text-secondary">
          {t(providerMeta.hintKey)}
        </p>
      </div>

      {/* URL & Model Fields */}
      <div className="mt-3 grid gap-3 border-t border-[var(--content-divider)] pt-3 md:grid-cols-2">
        <div className="flex flex-col gap-1.5">
          <label
            htmlFor="ai-base-url-input"
            className="text-[11px] font-semibold uppercase tracking-wider text-muted"
          >
            {t("aiCard.serverUrlLabel")}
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
              {t("aiCard.modelLabel")}
            </label>
            {detectedModels.length > 0 && (
              <span className="numeric-tabular text-[10.5px] font-medium text-secondary">
                {t("aiCard.modelsAvailable", {
                  models: formatModelCount(detectedModels.length),
                })}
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
                    ? t("aiCard.autoDetectModel")
                    : t("aiCard.selectModel")}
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
              placeholder={t(providerMeta.modelPlaceholderKey)}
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
              <span>{t("aiCard.apiKeyLabel", { provider: providerLabel })}</span>
            </label>
            <span
              className={`inline-flex items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${
                hasApiKey
                  ? "badge-success"
                  : "border-[var(--content-border)] bg-[var(--content-bg)] text-muted"
              }`}
            >
              {hasApiKey ? t("aiCard.statusKeySaved") : t("aiCard.noKey")}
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
                    ? t("aiCard.apiKeyReplacePlaceholder")
                    : t("aiCard.apiKeyNewPlaceholder")
                }
                autoComplete="off"
                spellCheck={false}
                className="w-full rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] py-2 pl-3 pr-9 font-mono text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
              />
              <button
                type="button"
                onClick={() => setShowApiKey((prev) => !prev)}
                aria-label={
                  showApiKey
                    ? t("aiCard.hideKeyAria")
                    : t("aiCard.showKeyAria")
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
              <span>{hasApiKey ? t("common.replace") : t("common.save")}</span>
            </button>

            {hasApiKey && (
              <button
                type="button"
                disabled={!isDesktop || isSavingKey}
                onClick={() => void handleDeleteApiKey()}
                className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-2 text-[12px] font-medium text-secondary transition-colors hover:text-rose-400 active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>{t("common.delete")}</span>
              </button>
            )}
          </div>

          <p className="text-[11px] leading-relaxed text-muted">
            {t("aiCard.storageNoteBefore")}
            <strong className="font-medium text-secondary">
              {storageBackend}
            </strong>
            {t("aiCard.storageNoteMid")}
            <code className="text-secondary">ai_config.json</code>
            {t("aiCard.storageNoteAfter")}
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
              {isTesting ? t("aiCard.testing") : t("aiCard.testConnection")}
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
            <span>{t("common.save")}</span>
          </button>
        </div>

        <div className="group relative flex items-center gap-2">
          <span
            tabIndex={0}
            aria-describedby="ai-context-max-tooltip"
            className="inline-flex cursor-help items-center gap-1 rounded-[6px] text-[11px] font-medium text-muted transition-colors hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
          >
            <span>{t("aiCard.contextMaxLabel")}</span>
            <HelpCircle className="h-3.5 w-3.5 shrink-0 opacity-75" />
          </span>
          <div
            role="group"
            aria-label={t("aiCard.contextMaxAria")}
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
            {t("aiCard.contextMaxTooltip")}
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
            <p className="numeric-tabular">
              {testResult.ok && testResult.models.length > 0
                ? tp(
                    "aiCard.connectedBanner.one",
                    "aiCard.connectedBanner.other",
                    testResult.models.length,
                    { ms: testResult.latencyMs },
                  )
                : localizeBackendMessage(testResult.message, language)}
            </p>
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
        {t("aiCard.footerNote")}
      </p>
    </div>
  );
}
